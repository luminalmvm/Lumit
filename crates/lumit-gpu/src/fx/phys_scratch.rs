use std::sync::{Arc, Mutex, PoisonError, Weak};

use lumit_budget::{Reservation, Tier};

use crate::GpuContext;

const LOOSEST: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ScratchSize {
    pub(super) moved: u64,
    pub(super) counts: u64,
    pub(super) kids: u64,
    pub(super) kid_keys: u64,
    pub(super) kid_head: u64,
    pub(super) sizes: u64,
}

impl ScratchSize {
    pub(super) fn bytes(&self) -> u64 {
        self.each().iter().sum()
    }

    fn each(&self) -> [u64; 6] {
        [
            self.moved,
            self.counts,
            self.kids,
            self.kid_keys,
            self.kid_head,
            self.sizes,
        ]
    }

    fn holds(&self, other: &Self) -> bool {
        let fits = self.each().iter().zip(other.each()).all(|(a, b)| *a >= b);
        fits && self.bytes() <= other.bytes().saturating_mul(LOOSEST)
    }
}

pub(super) struct Scratch {
    pub(super) moved: wgpu::Buffer,
    pub(super) counts: wgpu::Buffer,
    pub(super) kids: wgpu::Buffer,
    pub(super) kid_keys: wgpu::Buffer,
    pub(super) kid_head: wgpu::Buffer,
    pub(super) sizes: wgpu::Buffer,
    user: Mutex<(usize, u32)>,
    size: ScratchSize,
    _held: Reservation,
}

impl Scratch {
    fn new(ctx: &GpuContext, size: ScratchSize) -> Option<Self> {
        use wgpu::BufferUsages as U;
        let held = ctx.ledger().reserve(Tier::Vram, size.bytes()).ok()?;
        let buffer = |label, size, more| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: U::STORAGE | more,
                mapped_at_creation: false,
            })
        };
        Some(Self {
            moved: buffer("fx-phys-moved", size.moved, U::empty()),
            counts: buffer("fx-phys-counts", size.counts, U::empty()),
            kids: buffer("fx-phys-kids", size.kids, U::empty()),
            kid_keys: buffer("fx-phys-kid-keys", size.kid_keys, U::empty()),
            kid_head: buffer("fx-phys-kid-head", size.kid_head, U::empty()),
            sizes: buffer("fx-phys-sizes", size.sizes, U::INDIRECT),
            user: Mutex::new((0, 0)),
            size,
            _held: held,
        })
    }

    pub(super) fn lease(self: &Arc<Self>, handle: usize) -> Option<Lease> {
        let mut user = self.user.lock().unwrap_or_else(PoisonError::into_inner);
        let (by, uses) = *user;
        if uses > 0 && by != handle {
            return None;
        }
        *user = (handle, uses + 1);
        Some(Lease(Arc::clone(self)))
    }
}

pub(super) struct Lease(pub(super) Arc<Scratch>);

impl Drop for Lease {
    fn drop(&mut self) {
        let mut user = self.0.user.lock().unwrap_or_else(PoisonError::into_inner);
        user.1 = user.1.saturating_sub(1);
    }
}

#[derive(Default)]
pub struct ScratchPool {
    made: Mutex<Vec<Weak<Scratch>>>,
}

impl ScratchPool {
    pub(super) fn take(&self, ctx: &GpuContext, size: ScratchSize) -> Option<Arc<Scratch>> {
        self.pick(ctx, size, |s| Some(Arc::clone(s)))
    }

    pub(super) fn lease(&self, ctx: &GpuContext, size: ScratchSize) -> Option<Lease> {
        let handle = ctx.handle();
        self.pick(ctx, size, |s| s.lease(handle))
    }

    fn pick<T>(
        &self,
        ctx: &GpuContext,
        size: ScratchSize,
        of: impl Fn(&Arc<Scratch>) -> Option<T>,
    ) -> Option<T> {
        let mut made = self.made.lock().ok()?;
        made.retain(|s| s.strong_count() > 0);
        let mut fits: Vec<_> = made
            .iter()
            .filter_map(Weak::upgrade)
            .filter(|s| s.size.holds(&size))
            .collect();
        fits.sort_by_key(|s| s.size.bytes());
        let found = fits.iter().find_map(&of);
        if found.is_some() {
            return found;
        }
        let scratch = Arc::new(Scratch::new(ctx, size)?);
        made.push(Arc::downgrade(&scratch));
        of(&scratch)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_context_never_takes_room_another_has_yet_to_submit() {
        let Some(ctx) = crate::test_support::lease() else {
            return;
        };
        let other = ctx.clone_handle();
        let pool = ScratchPool::default();
        let size = ScratchSize {
            moved: 1024,
            counts: 256,
            kids: 256,
            kid_keys: 256,
            kid_head: 32,
            sizes: 256,
        };
        ctx.begin_frame();
        let mine = pool.lease(&ctx, size).unwrap();
        let again = pool.lease(&ctx, size).unwrap();
        assert!(Arc::ptr_eq(&mine.0, &again.0), "a context shares its own");
        drop(again);
        drop(ctx.encoder("scratch"));
        let first = Arc::clone(&mine.0);
        ctx.once_submitted(move || drop(mine));
        let theirs = pool.lease(&other, size).unwrap();
        assert!(!Arc::ptr_eq(&first, &theirs.0), "still to be submitted");
        drop(theirs);
        ctx.flush();
        let theirs = pool.lease(&other, size).unwrap();
        assert!(Arc::ptr_eq(&first, &theirs.0), "free once submitted");
        ctx.end_frame();
    }
}

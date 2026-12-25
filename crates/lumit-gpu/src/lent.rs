use std::sync::Arc;

use lumit_budget::{Reservation, Tier};
use wgpu::util::DeviceExt;
use wgpu::BufferUsages as U;

use super::GpuContext;

const ROOM: u64 = 1 << 20;
const MOST: usize = 64 << 10;
const ALIGN: usize = 256;

#[derive(Default)]
pub(crate) struct Lending {
    room: Option<(wgpu::Buffer, Reservation)>,
    bytes: Vec<u8>,
    sent: usize,
    out: Arc<()>,
    pub(crate) after: Vec<Box<dyn FnOnce() + Send>>,
}

pub struct Lent {
    buffer: wgpu::Buffer,
    at: u64,
    bytes: u64,
    _out: Option<Arc<()>>,
}

impl Lent {
    #[must_use]
    pub fn part(&self, offset: u64, size: Option<wgpu::BufferSize>) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: self.at + offset,
            size,
        })
    }

    #[must_use]
    pub fn whole(&self) -> wgpu::BindingResource<'_> {
        self.part(0, wgpu::BufferSize::new(self.bytes))
    }
}

impl GpuContext {
    #[must_use]
    pub fn lend(&self, label: &str, contents: &[u8]) -> Lent {
        self.lend_room(contents).unwrap_or_else(|| Lent {
            buffer: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: U::UNIFORM | U::STORAGE | U::COPY_SRC,
                }),
            at: 0,
            bytes: contents.len() as u64,
            _out: None,
        })
    }

    fn lend_room(&self, contents: &[u8]) -> Option<Lent> {
        if !self.in_frame() || contents.is_empty() || contents.len() > MOST {
            return None;
        }
        let mut lending = self.lending.try_borrow_mut().ok()?;
        let at = lending.bytes.len().next_multiple_of(ALIGN);
        let end = (at + contents.len()).next_multiple_of(4);
        if end as u64 > ROOM {
            return None;
        }
        if lending.room.is_none() {
            let held = self.ledger.try_reserve(Tier::Vram, ROOM)?;
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("lent"),
                size: ROOM,
                usage: U::UNIFORM | U::STORAGE | U::COPY_SRC | U::COPY_DST,
                mapped_at_creation: false,
            });
            lending.room = Some((buffer, held));
        }
        let buffer = lending.room.as_ref().map(|(b, _)| b.clone())?;
        lending.bytes.resize(at, 0);
        lending.bytes.extend_from_slice(contents);
        lending.bytes.resize(end, 0);
        Some(Lent {
            buffer,
            at: at as u64,
            bytes: contents.len() as u64,
            _out: Some(Arc::clone(&lending.out)),
        })
    }

    pub(crate) fn send_lent(&self) {
        let Ok(mut lending) = self.lending.try_borrow_mut() else {
            return;
        };
        let from = lending.sent;
        let unsent = lending.bytes.get(from..).filter(|b| !b.is_empty());
        if let (Some((buffer, _)), Some(unsent)) = (&lending.room, unsent) {
            self.queue.write_buffer(buffer, from as u64, unsent);
        }
        lending.sent = lending.bytes.len();
    }

    pub(crate) fn return_lent(&self) {
        if !self.frame.try_borrow().is_ok_and(|f| f.is_none()) {
            return;
        }
        let Ok(mut lending) = self.lending.try_borrow_mut() else {
            return;
        };
        if Arc::strong_count(&lending.out) == 1 {
            lending.bytes.clear();
            lending.sent = 0;
        }
        let after = std::mem::take(&mut lending.after);
        drop(lending);
        for then in after {
            then();
        }
    }

    pub(crate) fn once_submitted(&self, then: impl FnOnce() + Send + 'static) {
        if self.frame.try_borrow().is_ok_and(|f| f.is_none()) {
            then();
        } else if let Ok(mut lending) = self.lending.try_borrow_mut() {
            lending.after.push(Box::new(then));
        }
    }

    pub(crate) fn handle(&self) -> usize {
        self.lending
            .try_borrow()
            .map_or(0, |lending| Arc::as_ptr(&lending.out) as usize)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn lent_room_is_kept_while_a_part_is_out_and_used_again_after() {
        let Some(ctx) = crate::test_support::lease() else {
            return;
        };
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lent-read"),
            size: 64,
            usage: U::COPY_DST | U::MAP_READ,
            mapped_at_creation: false,
        });
        let copy = |from: &Lent, to: u64| {
            let mut enc = ctx.encoder("lent-read");
            enc.copy_buffer_to_buffer(&from.buffer, from.at, &out, to, 16);
        };
        ctx.begin_frame();
        let first = ctx.lend("lent", &[1; 16]);
        copy(&first, 0);
        ctx.flush();
        let second = ctx.lend("lent", &[2; 16]);
        assert_eq!(first.buffer, second.buffer);
        assert!(second.at >= first.at + 16, "the first part is still out");
        copy(&second, 16);
        copy(&first, 32);
        let place = first.at;
        drop((first, second));
        ctx.flush();
        let third = ctx.lend("lent", &[3; 16]);
        assert_eq!(third.at, place, "room is used again");
        copy(&third, 48);
        let big = ctx.lend("lent", &vec![4; MOST + 4]);
        assert!(big.buffer != third.buffer && big.at == 0);
        ctx.end_frame();
        let read: Vec<u8> = crate::device::read_buffer(&ctx, "lent", &out).unwrap();
        let wanted: Vec<u8> = [1u8, 2, 1, 3].iter().flat_map(|b| [*b; 16]).collect();
        assert_eq!(read, wanted);
    }
}

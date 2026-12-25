use std::ops::Range;
use std::sync::{Arc, Mutex};

use range_alloc::RangeAllocator;

use crate::GpuContext;

const SLAB: u64 = 256 << 20;
const ALIGN: u64 = 256;

struct Slab {
    buffer: wgpu::Buffer,
    free: Mutex<RangeAllocator<u64>>,
}

pub struct Kept {
    slab: Arc<Slab>,
    range: Range<u64>,
    len: u64,
}

impl Kept {
    #[must_use]
    pub fn buffer(&self) -> &wgpu::Buffer {
        &self.slab.buffer
    }

    #[must_use]
    pub fn at(&self) -> u64 {
        self.range.start
    }

    #[must_use]
    pub fn size(&self) -> u64 {
        self.len
    }

    #[must_use]
    pub fn slice(&self) -> (&wgpu::Buffer, u64, u64) {
        (self.buffer(), self.at(), self.len)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Ok(mut free) = self.slab.free.lock() {
            free.free_range(self.range.clone());
        }
    }
}

#[derive(Default)]
pub struct KeptPool {
    slabs: Mutex<Vec<Arc<Slab>>>,
}

impl KeptPool {
    pub fn take(&self, ctx: &GpuContext, len: u64, most: u64) -> Option<Kept> {
        let size = len.max(1).div_ceil(ALIGN) * ALIGN;
        let side = size.max(SLAB);
        {
            let mut slabs = self.slabs.lock().ok()?;
            let mut spare = false;
            slabs.retain(|s| Arc::strong_count(s) > 1 || !std::mem::replace(&mut spare, true));
            if let Some(kept) = slabs.iter().find_map(|s| carve(s, size, len)) {
                return Some(kept);
            }
            let held: u64 = slabs.iter().map(|s| s.buffer.size()).sum();
            if held + side > most {
                return None;
            }
        }
        let buffer = ctx.made(|| {
            Some(ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("fx-kept"),
                size: side,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }))
        })?;
        let slab = Arc::new(Slab {
            buffer,
            free: Mutex::new(RangeAllocator::new(0..side)),
        });
        let kept = carve(&slab, size, len);
        self.slabs.lock().ok()?.push(slab);
        kept
    }

    pub fn clear(&self) {
        if let Ok(mut slabs) = self.slabs.lock() {
            slabs.retain(|s| Arc::strong_count(s) > 1);
        }
    }
}

fn carve(slab: &Arc<Slab>, size: u64, len: u64) -> Option<Kept> {
    let range = slab.free.lock().ok()?.allocate_range(size).ok()?;
    Some(Kept {
        slab: Arc::clone(slab),
        range,
        len,
    })
}

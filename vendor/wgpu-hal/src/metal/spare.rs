use std::time::{Duration, Instant};

const KEEP: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Shape {
    size: wgt::Extent3d,
    mips: u32,
    samples: u32,
    dimension: wgt::TextureDimension,
    format: wgt::TextureFormat,
    usage: crate::TextureUses,
}

impl Shape {
    pub(super) fn of(desc: &crate::TextureDescriptor) -> Self {
        Self {
            size: desc.size,
            mips: desc.mip_level_count,
            samples: desc.sample_count,
            dimension: desc.dimension,
            format: desc.format,
            usage: desc.usage,
        }
    }
}

struct Kept {
    raw: metal::Texture,
    shape: Shape,
    bytes: u64,
    since: Instant,
}

/// Textures the card has finished with, for the next of the same shape.
///
/// macOS zeroes the memory of every new texture, which at 1080p costs more
/// than most passes that write to one. wgpu clears a texture before anything
/// can read what it held.
pub(super) struct Spare {
    kept: Vec<Kept>,
    bytes: u64,
    most: u64,
}

impl Spare {
    pub(super) fn new(device: &metal::Device) -> Self {
        Self {
            kept: Vec::new(),
            bytes: 0,
            most: device.recommended_max_working_set_size() / 16,
        }
    }

    pub(super) fn take(&mut self, shape: &Shape) -> Option<metal::Texture> {
        let i = self.kept.iter().rposition(|k| k.shape == *shape)?;
        let kept = self.kept.remove(i);
        self.bytes -= kept.bytes;
        Some(kept.raw)
    }

    pub(super) fn put(&mut self, raw: metal::Texture, shape: Shape) {
        let bytes = raw.allocated_size();
        if bytes > self.most {
            return;
        }
        self.bytes += bytes;
        self.kept.push(Kept {
            raw,
            shape,
            bytes,
            since: Instant::now(),
        });
        let mut over = self.bytes.saturating_sub(self.most);
        let gone = self
            .kept
            .iter()
            .take_while(|k| {
                let more = over > 0;
                over = over.saturating_sub(k.bytes);
                more
            })
            .count();
        self.let_go(gone);
    }

    pub(super) fn expire(&mut self) {
        let old = self.kept.iter().take_while(|k| k.since.elapsed() > KEEP);
        self.let_go(old.count());
    }

    pub(super) fn clear(&mut self) {
        self.let_go(self.kept.len());
    }

    fn let_go(&mut self, oldest: usize) {
        self.bytes -= self.kept.drain(..oldest).map(|k| k.bytes).sum::<u64>();
    }
}

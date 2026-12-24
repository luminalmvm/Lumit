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

const SMALLEST: u64 = 256;
const ROOMS: usize = 9;
const MOST_IN_A_ROOM: u64 = 4 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    step: usize,
    shared: bool,
}

impl Room {
    pub(super) fn of(size: u64, shared: bool) -> Option<Self> {
        let size = size.checked_next_power_of_two()?.max(SMALLEST);
        let step = (size / SMALLEST).trailing_zeros() as usize;
        (step < ROOMS).then_some(Self { step, shared })
    }

    pub(super) fn bytes(self) -> u64 {
        SMALLEST << self.step
    }
}

/// Small buffers the card has finished with. Making one is a call into the
/// kernel, and a frame can want a thousand.
#[derive(Default)]
pub(super) struct Small([[Vec<(metal::Buffer, Instant)>; ROOMS]; 2]);

impl Small {
    pub(super) fn take(&mut self, room: Room) -> Option<metal::Buffer> {
        self.0[usize::from(room.shared)][room.step].pop().map(|(raw, _)| raw)
    }

    pub(super) fn put(&mut self, raw: metal::Buffer, room: Room) {
        let kept = &mut self.0[usize::from(room.shared)][room.step];
        if (kept.len() as u64) < MOST_IN_A_ROOM / room.bytes() {
            kept.push((raw, Instant::now()));
        }
    }

    pub(super) fn expire(&mut self) {
        for kept in self.0.as_flattened_mut() {
            let old = kept.iter().take_while(|k| k.1.elapsed() > KEEP).count();
            kept.drain(..old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Room;

    #[test]
    fn a_buffer_gets_a_room_it_fits_in() {
        for size in [1, 4, 255, 256, 257, 4096, 4097, 65535, 65536] {
            let room = Room::of(size, true).map_or(0, Room::bytes);
            assert!(room >= size && (room == 256 || room < size * 2), "{size}");
        }
        assert_eq!(Room::of(65537, true), None);
        assert_eq!(Room::of(u64::MAX, true), None);
    }
}

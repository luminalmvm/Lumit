use ash::vk;
use std::time::{Duration, Instant};

const SMALLEST: u64 = 16 << 20;
const MOST: u64 = 512 << 20;
const KEEP: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct KeptMemory {
    types: u32,
    live: rustc_hash::FxHashMap<vk::DeviceMemory, (u64, u32)>,
    spare: Vec<(vk::DeviceMemory, u64, u32, Instant)>,
}

impl KeptMemory {
    pub(super) fn new(types: u32) -> Self {
        Self {
            types,
            ..Self::default()
        }
    }

    pub(super) fn take(
        &mut self,
        size: u64,
        memory_type: u32,
        gone: &mut Vec<vk::DeviceMemory>,
    ) -> Option<vk::DeviceMemory> {
        self.expire(Instant::now(), gone);
        let i = self
            .spare
            .iter()
            .position(|&(_, s, t, _)| s == size && t == memory_type)?;
        let (memory, ..) = self.spare.swap_remove(i);
        self.live.insert(memory, (size, memory_type));
        Some(memory)
    }

    pub(super) fn made(&mut self, memory: vk::DeviceMemory, size: u64, memory_type: u32) {
        if cfg!(windows) && size >= SMALLEST && self.types & (1 << memory_type) != 0 {
            self.live.insert(memory, (size, memory_type));
        }
    }

    pub(super) fn give_back(&mut self, memory: vk::DeviceMemory, gone: &mut Vec<vk::DeviceMemory>) {
        let now = Instant::now();
        self.expire(now, gone);
        let Some((size, memory_type)) = self.live.remove(&memory) else {
            gone.push(memory);
            return;
        };
        self.spare.push((memory, size, memory_type, now));
        while self.spare.iter().map(|&(_, s, ..)| s).sum::<u64>() > MOST {
            gone.push(self.spare.remove(0).0);
        }
    }

    pub(super) fn drain(&mut self) -> Vec<vk::DeviceMemory> {
        self.spare.drain(..).map(|(memory, ..)| memory).collect()
    }

    pub(super) fn expire(&mut self, now: Instant, gone: &mut Vec<vk::DeviceMemory>) {
        self.spare.retain(|&(memory, _, _, at)| {
            let keep = now.duration_since(at) < KEEP;
            if !keep {
                gone.push(memory);
            }
            keep
        });
    }
}

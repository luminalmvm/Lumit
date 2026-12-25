use ash::vk;
use std::time::{Duration, Instant};

const SMALLEST: u64 = 16 << 20;
const SMALLEST_MAPPED: u64 = 8 << 20;
const MOST_ON_CARD: std::ops::RangeInclusive<u64> = (512 << 20)..=(1 << 30);
const MOST_MAPPED: u64 = 256 << 20;
const KEEP: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct KeptMemory {
    types: u32,
    mapped_types: u32,
    most: u64,
    live: rustc_hash::FxHashMap<vk::DeviceMemory, (u64, u32, bool)>,
    spare: Vec<(vk::DeviceMemory, u64, u32, Instant)>,
}

impl KeptMemory {
    pub(super) fn new(types: u32, mapped_types: u32, card: u64) -> Self {
        Self {
            types,
            mapped_types,
            most: (card / 16).clamp(*MOST_ON_CARD.start(), *MOST_ON_CARD.end()),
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
        self.live.insert(memory, (size, memory_type, false));
        Some(memory)
    }

    pub(super) fn set_mapped(&mut self, memory: vk::DeviceMemory, on: bool) {
        if let Some((.., mapped)) = self.live.get_mut(&memory) {
            *mapped = on;
        }
    }

    pub(super) fn is_mapped(&self, memory: vk::DeviceMemory) -> bool {
        self.live.get(&memory).is_some_and(|&(.., mapped)| mapped)
    }

    fn is_mapped_type(&self, memory_type: u32) -> bool {
        self.mapped_types & (1 << memory_type) != 0
    }

    pub(super) fn made(&mut self, memory: vk::DeviceMemory, size: u64, memory_type: u32) {
        let smallest = if self.is_mapped_type(memory_type) {
            SMALLEST_MAPPED
        } else {
            SMALLEST
        };
        if cfg!(windows) && size >= smallest && self.types & (1 << memory_type) != 0 {
            self.live.insert(memory, (size, memory_type, false));
        }
    }

    pub(super) fn give_back(&mut self, memory: vk::DeviceMemory, gone: &mut Vec<vk::DeviceMemory>) {
        let now = Instant::now();
        self.expire(now, gone);
        let Some((size, memory_type, _)) = self.live.remove(&memory) else {
            gone.push(memory);
            return;
        };
        self.spare.push((memory, size, memory_type, now));
        let mapped = self.is_mapped_type(memory_type);
        let most = if mapped { MOST_MAPPED } else { self.most };
        let alike = |of: &Self, at: usize| of.is_mapped_type(of.spare[at].2) == mapped;
        let mut held: u64 = (0..self.spare.len())
            .filter(|&at| alike(self, at))
            .map(|at| self.spare[at].1)
            .sum();
        while held > most {
            let Some(oldest) = (0..self.spare.len()).find(|&at| alike(self, at)) else {
                break;
            };
            let (memory, size, ..) = self.spare.remove(oldest);
            held -= size;
            gone.push(memory);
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

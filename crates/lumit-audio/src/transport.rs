use crate::ClockHandle;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

const CAPACITY: usize = 4096;
const SECOND: u64 = 1_000_000_000;

#[derive(Default)]
struct Slot {
    serial: AtomicU64,
    heard: AtomicU64,
    first: AtomicU64,
    count: AtomicU32,
    slow: AtomicU32,
}

#[derive(Clone, Copy)]
struct Block {
    heard: u64,
    first: u64,
    count: u32,
    slow: u32,
}

pub(super) struct History {
    next: AtomicU64,
    slots: Box<[Slot]>,
}

impl History {
    pub(super) fn new() -> Self {
        Self {
            next: AtomicU64::new(1),
            slots: (0..CAPACITY).map(|_| Slot::default()).collect(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn push(
        &self,
        now: u64,
        began: usize,
        end: usize,
        rate: u32,
        shared: &crate::Shared,
        frames: usize,
    ) {
        let count = end.saturating_sub(began);
        if count == 0 || count > frames || rate == 0 {
            return;
        }
        let latency = u64::from(shared.latency_frames()) * SECOND / u64::from(rate);
        self.write(Block {
            heard: now.saturating_add(latency),
            first: began as u64,
            count: count as u32,
            slow: shared.slow.load(Ordering::Relaxed).max(1),
        });
    }

    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn write(&self, block: Block) {
        let seq = self.next.load(Ordering::Relaxed);
        let slot = &self.slots[seq as usize % CAPACITY];
        slot.serial.store(0, Ordering::SeqCst);
        slot.heard.store(block.heard, Ordering::Release);
        slot.first.store(block.first, Ordering::Release);
        slot.count.store(block.count, Ordering::Release);
        slot.slow.store(block.slow, Ordering::Release);
        slot.serial.store(seq, Ordering::Release);
        self.next.store(seq.wrapping_add(1), Ordering::Release);
    }

    fn read(&self, seq: u64) -> Option<Block> {
        let slot = &self.slots[seq as usize % CAPACITY];
        if slot.serial.load(Ordering::Acquire) != seq {
            return None;
        }
        let block = Block {
            heard: slot.heard.load(Ordering::Acquire),
            first: slot.first.load(Ordering::Acquire),
            count: slot.count.load(Ordering::Acquire),
            slow: slot.slow.load(Ordering::Acquire),
        };
        (slot.serial.load(Ordering::Acquire) == seq).then_some(block)
    }

    fn range(&self) -> std::ops::Range<u64> {
        let end = self.next.load(Ordering::Acquire);
        end.saturating_sub(CAPACITY as u64).max(1)..end
    }

    fn at(&self, time: u64, rate: u32) -> Option<u64> {
        let span = self.range();
        let mut lo = span.start;
        let mut hi = span.end;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if self.read(mid)?.heard <= time {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        if lo == span.start {
            return None;
        }
        let block = self.read(lo - 1)?;
        let offset = time
            .saturating_sub(block.heard)
            .saturating_mul(u64::from(rate))
            / SECOND
            / u64::from(block.slow.max(1));
        (offset <= u64::from(block.count)).then(|| block.first.saturating_add(offset))
    }
}

#[derive(Clone, Copy)]
pub struct Playhead {
    pub frame: u64,
    pub rate: u32,
    pub heard_ns: u64,
}

pub fn now() -> u64 {
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(web_time::Instant::now);
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

impl ClockHandle {
    pub fn first_output_since(&self, armed: u64) -> Option<Playhead> {
        let timeline = &self.shared.timeline;
        let block = timeline
            .range()
            .filter_map(|seq| timeline.read(seq))
            .find(|block| block.heard >= armed && block.slow == 1)?;
        Some(Playhead {
            frame: block.first,
            rate: self.device_rate,
            heard_ns: block.heard,
        })
    }

    pub fn event_sample(&self, at: u64, age: u64, offset_ms: i32) -> Option<u64> {
        let time = at
            .checked_sub(age)?
            .saturating_add_signed(-i64::from(offset_ms) * 1_000_000);
        self.shared.timeline.at(time, self.device_rate)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn capture_time(now: u64, age: Option<Duration>) -> u64 {
    let delay = age
        .and_then(|ago| u64::try_from(ago.as_nanos()).ok())
        .unwrap_or_default();
    now.saturating_sub(delay)
}

#[test]
fn gestures_stay_with_the_heard_block_across_delayed_reads_pauses_and_seeks() {
    let history = History::new();
    let rate = 48000;
    let block = Block {
        heard: SECOND,
        first: 48000,
        count: 480,
        slow: 1,
    };
    history.write(block);
    history.write(Block {
        heard: SECOND + 10_000_000,
        first: 48480,
        ..block
    });
    history.write(Block {
        heard: 2 * SECOND,
        first: 9600,
        slow: 2,
        ..block
    });
    assert_eq!(history.at(SECOND - 1, rate), None);
    assert_eq!(history.at(SECOND + 8_000_000, rate), Some(48384));
    assert_eq!(history.at(SECOND + 13_000_000, rate), Some(48624));
    assert_eq!(history.at(SECOND + 45_000_000, rate), None);
    assert_eq!(history.at(2 * SECOND + 8_000_000, rate), Some(9792));
    for n in 0..=CAPACITY as u64 {
        history.write(Block {
            heard: 3 * SECOND + n * 10_000_000,
            first: n * 480,
            ..block
        });
    }
    assert_eq!(history.at(SECOND + 1, rate), None);
    assert_eq!(history.at(3 * SECOND + 15_000_000, rate), Some(720));
}

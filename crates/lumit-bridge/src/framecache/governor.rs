use std::sync::atomic::{AtomicU64, Ordering};

struct Mirror {
    used: AtomicU64,
    budget: AtomicU64,
    peak: AtomicU64,
    denials: AtomicU64,

    pressure: AtomicU64,
}

impl Mirror {
    const fn new() -> Self {
        Self {
            used: AtomicU64::new(0),
            budget: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            denials: AtomicU64::new(0),
            pressure: AtomicU64::new(0),
        }
    }

    fn store(&self, t: lumit_budget::TierSnapshot) {
        self.used.store(t.used, Ordering::Relaxed);
        self.budget.store(t.budget, Ordering::Relaxed);
        self.peak.store(t.peak, Ordering::Relaxed);
        self.denials.store(t.denials, Ordering::Relaxed);
        self.pressure.store(rank(t.pressure), Ordering::Relaxed);
    }

    fn load(&self) -> TierNumbers {
        (
            self.used.load(Ordering::Relaxed),
            self.budget.load(Ordering::Relaxed),
            self.peak.load(Ordering::Relaxed),
            self.denials.load(Ordering::Relaxed),
            self.pressure.load(Ordering::Relaxed),
        )
    }
}

fn rank(p: lumit_budget::Pressure) -> u64 {
    match p {
        lumit_budget::Pressure::Easy => 0,
        lumit_budget::Pressure::Tight => 1,
        lumit_budget::Pressure::Severe => 2,
        lumit_budget::Pressure::Full => 3,
    }
}

pub(crate) type TierNumbers = (u64, u64, u64, u64, u64);

static VRAM: Mirror = Mirror::new();
static RAM: Mirror = Mirror::new();

static OVERDRAWN: AtomicU64 = AtomicU64::new(0);

pub(crate) fn publish(snapshot: lumit_budget::Snapshot, overdrawn: u64) {
    VRAM.store(snapshot.vram);
    RAM.store(snapshot.ram);
    OVERDRAWN.store(overdrawn, Ordering::Relaxed);
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn publish_machine() {
    lumit_budget::set_machine(
        crate::api::system::video_memory_bytes(),
        crate::api::system::system_memory_bytes(),
    );
}

pub(crate) fn stats() -> (TierNumbers, TierNumbers, u64) {
    (VRAM.load(), RAM.load(), OVERDRAWN.load(Ordering::Relaxed))
}

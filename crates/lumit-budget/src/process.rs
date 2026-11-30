use std::sync::atomic::{AtomicU64, Ordering};

use crate::Tier;

static USED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static OUTSIDE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static CEILING: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

fn at(tier: Tier) -> usize {
    match tier {
        Tier::Vram => 0,
        Tier::Ram => 1,
    }
}

pub fn set_process_budgets(vram: u64, ram: u64) {
    CEILING[0].store(vram, Ordering::Relaxed);
    CEILING[1].store(ram, Ordering::Relaxed);
}

#[must_use]
pub fn process_budgets() -> Option<(u64, u64)> {
    let (vram, ram) = (
        CEILING[0].load(Ordering::Relaxed),
        CEILING[1].load(Ordering::Relaxed),
    );
    (vram > 0 && ram > 0).then_some((vram, ram))
}

pub(crate) fn used(tier: Tier) -> u64 {
    USED[at(tier)].load(Ordering::Relaxed)
}

pub(crate) fn add(tier: Tier, bytes: u64) {
    USED[at(tier)].fetch_add(bytes, Ordering::Relaxed);
}

pub(crate) fn try_add(tier: Tier, bytes: u64, budget: u64) -> Result<u64, u64> {
    USED[at(tier)].fetch_update(Ordering::AcqRel, Ordering::Acquire, |held| {
        held.checked_add(bytes).filter(|next| *next <= budget)
    })
}

pub(crate) fn sub(tier: Tier, bytes: u64) {
    let _ = USED[at(tier)].fetch_update(Ordering::Relaxed, Ordering::Relaxed, |held| {
        Some(held.saturating_sub(bytes))
    });
}

pub(crate) fn outside(tier: Tier) -> u64 {
    OUTSIDE[at(tier)].load(Ordering::Relaxed)
}

pub(crate) fn set_outside(tier: Tier, bytes: u64) {
    OUTSIDE[at(tier)].store(bytes, Ordering::Relaxed);
}

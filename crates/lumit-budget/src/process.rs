use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use crate::Tier;

static USED: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static OUTSIDE: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static KEPT_BACK: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static CEILING: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static DRAWING: AtomicU64 = AtomicU64::new(0);
static EXPORTS: AtomicU64 = AtomicU64::new(0);
static WANT: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static WANTER: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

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

pub(crate) fn kept_back(tier: Tier) -> u64 {
    KEPT_BACK[at(tier)].load(Ordering::Relaxed)
}

pub(crate) fn keep_back(tier: Tier, bytes: u64) {
    KEPT_BACK[at(tier)].store(bytes, Ordering::Relaxed);
}

#[must_use]
pub fn exporting() -> bool {
    EXPORTS.load(Ordering::Acquire) > 0
}

pub(crate) fn export(more: bool) {
    if more {
        EXPORTS.fetch_add(1, Ordering::AcqRel);
    } else {
        let _ = EXPORTS.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            Some(n.saturating_sub(1))
        });
    }
}

pub(crate) fn drawing() -> u64 {
    DRAWING.load(Ordering::Acquire)
}

pub(crate) fn draw(more: bool) {
    if more {
        DRAWING.fetch_add(1, Ordering::AcqRel);
    } else {
        let _ = DRAWING.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
            Some(n.saturating_sub(1))
        });
    }
}

pub(crate) fn want(tier: Tier, who: usize, bytes: u64) {
    let i = at(tier);
    if WANTER[i]
        .compare_exchange(0, who, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
        || WANTER[i].load(Ordering::Acquire) == who
    {
        WANT[i].store(bytes, Ordering::Release);
    }
}

pub(crate) fn unwant(tier: Tier, who: usize) {
    let i = at(tier);
    if WANTER[i].load(Ordering::Acquire) == who {
        WANT[i].store(0, Ordering::Release);
        let _ = WANTER[i].compare_exchange(who, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}

pub(crate) fn wanted_by_others(tier: Tier, who: usize) -> u64 {
    let i = at(tier);
    match WANTER[i].load(Ordering::Acquire) {
        0 => 0,
        w if w == who => 0,
        _ => WANT[i].load(Ordering::Acquire),
    }
}

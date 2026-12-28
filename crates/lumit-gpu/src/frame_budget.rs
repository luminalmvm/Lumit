//! A frame that can never fit the memory budget, told apart from one that
//! merely has to wait for a cache to give memory back.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A frame whose own need is more than the whole budget, so no amount of
/// giving back would make room for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverBudget {
    pub tier: lumit_budget::Tier,
    /// Bytes the frame needs at its peak.
    pub wanted: u64,
    /// Bytes Lumit may use on that tier.
    pub budget: u64,
}

impl std::fmt::Display for OverBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "this frame needs {} of {} and Lumit may use {}",
            readable(self.wanted),
            self.tier.name(),
            readable(self.budget)
        )
    }
}

/// Bytes in megabytes, or gigabytes from one up.
fn readable(bytes: u64) -> String {
    const GB: f64 = (1u64 << 30) as f64;
    if bytes >= 1 << 30 {
        format!("{:.1} GB", bytes as f64 / GB)
    } else {
        format!("{} MB", bytes >> 20)
    }
}

/// Shared by every handle on a device, as the ledger is.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    refuse: AtomicBool,
    over: AtomicU64,
    undrawable: AtomicU64,
    last: std::sync::Mutex<Option<OverBudget>>,
    asked: AtomicU64,
    start: AtomicU64,
    peak: AtomicU64,
    excess: AtomicU64,
    yields: AtomicU64,
    yielded_at: AtomicU64,
    wanted: AtomicU64,
    unmade: std::sync::Mutex<Option<String>>,
    starved: std::sync::Arc<AtomicU64>,
    errors: std::sync::Arc<AtomicU64>,
}

impl Gate {
    #[cfg(any(
        test,
        all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
    ))]
    pub(crate) fn for_renderer(&self) -> Self {
        Self {
            starved: self.starved.clone(),
            errors: self.errors.clone(),
            ..Self::default()
        }
    }

    pub(crate) fn note_error(&self, error: &str) {
        self.errors.fetch_add(1, Ordering::Relaxed);
        if error.contains(crate::device::NO_ROOM) {
            self.starved.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl crate::GpuContext {
    fn additional_peak(&self, estimate: u64) -> u64 {
        let fresh = estimate.saturating_sub(self.frame_credit.get());
        if fresh == 0 {
            return 0;
        }
        fresh.saturating_sub(self.scratch.available())
    }

    pub(super) fn reserve_frame_peak(
        &self,
        estimate: u64,
    ) -> Result<(), lumit_budget::BudgetError> {
        let tier = lumit_budget::Tier::Vram;
        let additional = self.additional_peak(estimate);
        if additional > 0 {
            self.hold_vram(self.ledger.reserve(tier, additional)?);
            self.frame_credit.set(self.frame_credit.get() + additional);
        }
        if !self.subcomposite {
            self.note_frame_asked(estimate);
        }
        Ok(())
    }

    pub(super) fn reserve_fresh(
        &self,
        bytes: u64,
    ) -> Result<lumit_budget::Reservation, lumit_budget::BudgetError> {
        let tier = lumit_budget::Tier::Vram;
        if self.ledger.free(tier) < bytes {
            self.scratch.clear();
        }
        self.ledger.reserve(tier, bytes)
    }

    pub(super) fn take_frame_credit(&self, bytes: u64) -> Option<lumit_budget::Reservation> {
        let unused = self.frame_credit.get();
        if bytes > unused {
            self.hold_vram(self.reserve_fresh(bytes - unused).ok()?);
        }
        let held = self.frame_charge.borrow_mut().as_mut()?.split_off(bytes)?;
        self.frame_credit.set(unused.saturating_sub(bytes));
        Some(held)
    }

    pub(super) fn pass_frame_credit(&self, child: &Self) {
        let unused = self.frame_credit.get();
        if unused == 0 {
            return;
        }
        if let Some(credit) = self.take_frame_credit(unused) {
            child.frame_credit.set(unused);
            child.hold_vram(credit);
        }
    }

    pub fn hand_off_vram(&self, bytes: u64) {
        let over = self.overdrawn.get();
        let settled = over.min(bytes);
        self.overdrawn.set(over - settled);
        let Some(rest) = bytes.checked_sub(settled).filter(|b| *b > 0) else {
            return;
        };
        if let Some(held) = self.frame_charge.borrow_mut().as_mut() {
            let keeping = held
                .bytes()
                .saturating_sub(rest)
                .max(self.frame_credit.get());
            held.shrink_to(keeping);
        }
    }

    /// Skip, rather than draw, a frame that can never fit the budget. The
    /// Viewer's renderer does; an export draws it anyway, and only slows.
    pub fn refuse_frames_over_budget(&self, on: bool) {
        self.over_budget.refuse.store(on, Ordering::Relaxed);
    }

    /// Whether frames that can never fit are skipped.
    #[must_use]
    pub fn refuses_frames_over_budget(&self) -> bool {
        self.over_budget.refuse.load(Ordering::Relaxed)
    }

    /// Called when the ledger has turned a frame of `estimate` bytes away
    /// after the cheap rungs of the ladder. Notes it if the frame needs more
    /// than the whole budget, and answers whether to skip it.
    pub fn skip_over_budget(&self, estimate: u64) -> bool {
        let tier = lumit_budget::Tier::Vram;
        let budget = self.ledger.budget(tier);
        if estimate <= budget {
            return false;
        }
        if let Ok(mut last) = self.over_budget.last.lock() {
            *last = Some(OverBudget {
                tier,
                wanted: estimate,
                budget,
            });
        }
        self.over_budget.over.fetch_add(1, Ordering::Relaxed);
        self.refuses_frames_over_budget()
    }

    pub fn refuse_frame(&self, wanted: u64, most: u64) {
        if let Ok(mut last) = self.over_budget.last.lock() {
            *last = Some(OverBudget {
                tier: lumit_budget::Tier::Vram,
                wanted,
                budget: most,
            });
        }
        self.over_budget.undrawable.fetch_add(1, Ordering::Relaxed);
        self.over_budget.over.fetch_add(1, Ordering::Relaxed);
    }

    pub fn refuse_unmade(&self, why: String) {
        if let Ok(mut unmade) = self.over_budget.unmade.lock() {
            *unmade = Some(why);
        }
        self.over_budget.undrawable.fetch_add(1, Ordering::Relaxed);
    }

    #[must_use]
    pub fn unmade(&self) -> Option<String> {
        self.over_budget.unmade.lock().ok().and_then(|u| u.clone())
    }

    pub fn leave_out(&self, wanted: u64, most: u64) {
        if !self.refuses_frames_over_budget() {
            self.refuse_frame(wanted, most);
        }
    }

    #[must_use]
    pub fn starved(&self) -> u64 {
        self.over_budget.starved.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn errors(&self) -> u64 {
        self.over_budget.errors.load(Ordering::Relaxed)
    }

    #[cfg(any(test, feature = "test-fixtures"))]
    pub fn starve(&self) {
        self.over_budget.note_error(crate::device::NO_ROOM);
    }

    #[must_use]
    pub fn frames_undrawable(&self) -> u64 {
        self.over_budget.undrawable.load(Ordering::Relaxed)
    }

    /// How many frames so far could never fit. Read it either side of a
    /// render to tell whether that one was one of them.
    #[must_use]
    pub fn frames_over_budget(&self) -> u64 {
        self.over_budget.over.load(Ordering::Relaxed)
    }

    /// The last frame that could never fit.
    #[must_use]
    pub fn over_budget(&self) -> Option<OverBudget> {
        self.over_budget.last.lock().ok().and_then(|last| *last)
    }
}

impl crate::GpuContext {
    pub(crate) fn note_frame_asked(&self, estimate: u64) {
        self.over_budget.asked.store(estimate, Ordering::Relaxed);
    }

    pub(crate) fn note_frame_start(&self) {
        let allocated = self.allocator_bytes().map_or(0, |(allocated, _)| allocated);
        self.over_budget.start.store(allocated, Ordering::Relaxed);
        self.over_budget.peak.store(allocated, Ordering::Relaxed);
    }

    pub(crate) fn note_card(&self, allocated: u64) {
        self.over_budget
            .peak
            .fetch_max(allocated, Ordering::Relaxed);
    }

    pub(crate) fn note_frame_end(&self) {
        let Some((allocated, _)) = self.allocator_bytes() else {
            return;
        };
        let gate = &self.over_budget;
        let peak = gate
            .peak
            .fetch_max(allocated, Ordering::Relaxed)
            .max(allocated);
        let swing = peak.saturating_sub(gate.start.load(Ordering::Relaxed));
        let asked = gate.asked.swap(0, Ordering::Relaxed);
        let transient = peak.saturating_sub(allocated);
        gate.excess.store(
            swing.saturating_sub(asked).min(transient),
            Ordering::Relaxed,
        );
    }

    #[must_use]
    pub fn frame_excess(&self) -> u64 {
        self.over_budget.excess.load(Ordering::Relaxed)
    }
}

#[derive(Debug)]
pub struct Yielded;

const TURN_WAIT: std::time::Duration = std::time::Duration::from_secs(2);
const GIVE_BACK: std::time::Duration = std::time::Duration::from_millis(300);
const YIELD_ONCE_MS: u64 = 1_000;

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<web_time::Instant> = std::sync::OnceLock::new();
    let start = START.get_or_init(web_time::Instant::now);
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX / 2) + YIELD_ONCE_MS
}

impl crate::GpuContext {
    pub fn wait_for_frame_room(&self, estimate: u64, stop: impl Fn() -> bool) -> bool {
        self.wait_for_room(self.additional_peak(estimate), stop, || {
            self.try_begin_frame(estimate).is_ok()
        })
    }

    pub fn reserve_waiting(
        &self,
        bytes: u64,
        stop: Option<fn() -> bool>,
        may_yield: bool,
    ) -> Result<Option<lumit_budget::Reservation>, Yielded> {
        let tier = lumit_budget::Tier::Vram;
        let mut held = self.ledger.try_reserve(tier, bytes);
        let gives_way = may_yield && self.gives_way(bytes);
        if held.is_none() && !self.yields_to_export() {
            self.wait_for_room(
                bytes,
                || stop.is_some_and(|stop| stop()),
                || {
                    held = self.ledger.try_reserve(tier, bytes);
                    held.is_some()
                },
            );
        }
        if held.is_none() && gives_way {
            self.request_room(bytes);
            return Err(Yielded);
        }
        Ok(held)
    }

    #[must_use]
    pub fn gives_way(&self, bytes: u64) -> bool {
        let tier = lumit_budget::Tier::Vram;
        let floor = self
            .ledger
            .outside(tier)
            .saturating_add(self.ledger.others(tier));
        let last = self.over_budget.yielded_at.load(Ordering::Relaxed);
        self.refuses_frames_over_budget()
            && bytes <= self.ledger.budget(tier).saturating_sub(floor)
            && last.saturating_add(YIELD_ONCE_MS) < now_ms()
    }

    pub fn give_way(&self, estimate: u64) {
        self.request_room(self.additional_peak(estimate));
    }

    fn request_room(&self, bytes: u64) {
        let short = bytes.saturating_sub(self.ledger.free(lumit_budget::Tier::Vram));
        self.over_budget
            .yielded_at
            .store(now_ms(), Ordering::Relaxed);
        self.over_budget.wanted.fetch_max(short, Ordering::Relaxed);
        self.note_yield();
    }

    #[must_use]
    pub fn given_way(&self) -> u64 {
        self.over_budget.wanted.swap(0, Ordering::Relaxed)
    }

    #[must_use]
    pub fn yields_to_export(&self) -> bool {
        self.refuses_frames_over_budget() && lumit_budget::process::exporting()
    }

    pub fn note_yield(&self) {
        self.over_budget.yields.fetch_add(1, Ordering::Relaxed);
    }

    #[must_use]
    pub fn frames_yielded(&self) -> u64 {
        self.over_budget.yields.load(Ordering::Relaxed)
    }

    fn wait_for_room(
        &self,
        estimate: u64,
        stop: impl Fn() -> bool,
        mut take: impl FnMut() -> bool,
    ) -> bool {
        let tier = lumit_budget::Tier::Vram;
        if cfg!(target_arch = "wasm32") || estimate > self.ledger.budget(tier) {
            return false;
        }
        let patient = !self.refuses_frames_over_budget();
        let began = web_time::Instant::now();
        let (mut moved, mut held) = (began, u64::MAX);
        let mut room = false;
        while !room && !stop() && began.elapsed() < TURN_WAIT {
            let (others, drawing) = (self.ledger.others(tier), self.ledger.others_drawing());
            if drawing || others < held {
                moved = web_time::Instant::now();
            }
            held = others;
            let could = patient
                && moved.elapsed() < GIVE_BACK
                && self.ledger.free(tier).saturating_add(others) >= estimate;
            if !drawing && !could {
                break;
            }
            self.ledger.want(tier, estimate);
            std::thread::sleep(std::time::Duration::from_millis(1));
            room = self.ledger.free(tier) >= estimate && take();
        }
        self.ledger.unwant(tier);
        room
    }
}

#[test]
fn an_export_shares_card_errors_but_never_skips_a_frame_for_the_viewer() {
    let device = Gate::default();
    let viewer = device.for_renderer();
    viewer.refuse.store(true, Ordering::Relaxed);
    let export = viewer.for_renderer();
    device.note_error(crate::device::NO_ROOM);
    assert!(!export.refuse.load(Ordering::Relaxed));
    assert_eq!(viewer.starved.load(Ordering::Relaxed), 1);
    assert_eq!(export.starved.load(Ordering::Relaxed), 1);
}

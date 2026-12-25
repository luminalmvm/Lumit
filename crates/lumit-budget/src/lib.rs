//! The resource governor's ledger: what the renderer is holding, and whether it
//! may hold more (docs/13-PERFORMANCE-RULES.md §3).
//!
//! # In plain terms
//!
//! Every frame-sized thing the renderer makes — a decoded picture, an effect's
//! intermediate, a shutter sample, a mask, a flow field — is tens or hundreds of
//! megabytes, and until now each was allocated on its own judgement. Individually
//! every one of them is reasonable. Together they are however many the project
//! happens to ask for, and a project is a file: a comp at 8K with forty effects
//! and a thirty-two-sample shutter is a thing somebody can build by accident on
//! a Tuesday, and it is also a thing somebody can build on purpose.
//!
//! So there is one ledger, and everything frame-sized goes through it. Asking is
//! `reserve`, which answers yes with a [`Reservation`] or no with a reason. The
//! reservation is the memory: holding it is what makes the memory yours, dropping
//! it is what gives it back, and there is no way to give it back twice or to
//! forget. That is the whole mechanism.
//!
//! # The two things it is not
//!
//! **It is not an allocator.** It counts; it does not hand out bytes. A caller
//! reserves and then allocates, and the ledger's honesty depends on the two
//! agreeing — which is why `reserve_raster` exists, so the number reserved is
//! computed by the same checked multiplication the allocation uses rather than
//! by a second one that might round differently.
//!
//! **It is not a promise that the memory exists.** A budget is a policy — 70% of
//! the card, 60% of physical RAM — and the machine may still be short. What the
//! ledger guarantees is that *Lumit* stops asking at its own ceiling rather than
//! discovering the machine's, which is the difference between a calm refusal and
//! a driver reset.
//!
//! # Why refusal is not the only answer
//!
//! A denied reservation is not usually a failure to report. It is the trigger
//! for the degradation ladder (docs/13 §4): drop the preview tier, tile the
//! frame, fall back to a CPU path. [`Ledger::pressure`] is what a caller reads to
//! decide, and it is deliberately readable without reserving anything, so a
//! kernel can trim its own work before it asks.
//!
//! # Thread role
//!
//! `Send + Sync` and lock-free: the meters are atomics and `reserve` is a
//! compare-and-swap, so two workers racing for the last hundred megabytes get one
//! grant and one refusal rather than two grants (docs/14 §1.2). Nothing here
//! blocks, so it may be called from the GPU-submit thread, a decode thread or a
//! pool worker without the lock-ordering question arising at all.

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use lumit_ingress::checked_raster_bytes;

pub mod process;

/// Which pool a reservation is against.
///
/// Two, because they run out separately and for different reasons: video memory
/// is a fixed lump on the card that another application competes for, and system
/// memory is shared with everything else the machine is doing. A frame that
/// would fit in one and not the other has to be refused on the one that is
/// short.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tier {
    Vram,
    Ram,
}

impl Tier {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Tier::Vram => "video memory",
            Tier::Ram => "memory",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BudgetError {
    /// The tier is full. `wanted` is what was asked for, `free` what was left.
    ///
    /// Both numbers are in the sentence on purpose: "out of memory" is not
    /// actionable and "this frame needs 1.2 GB of video memory and 400 MB is
    /// free" tells somebody to lower the preview resolution.
    #[error("this needs {wanted} bytes of {} and {free} is free", tier.name())]
    Denied { tier: Tier, wanted: u64, free: u64 },

    /// The sizes handed in did not multiply — a raster whose width times height
    /// times depth does not fit in a `u64`, which is a number out of a file
    /// rather than a picture.
    #[error("the sizes do not make sense together")]
    Overflow,
}

impl From<lumit_ingress::IngressError> for BudgetError {
    fn from(_: lumit_ingress::IngressError) -> Self {
        // Everything `checked_raster_bytes` can say is "these do not multiply";
        // the byte and item ceilings are the reader's business, not the
        // ledger's.
        BudgetError::Overflow
    }
}

/// What the ledger falls back to on a machine that **will not say** what it
/// has — a platform with no implementation, a build without the graphics
/// features that carry the query, or a Linux renderer that has not opened an
/// adapter yet.
///
/// Deliberately conservative: the fallback's job is to be wrong in the
/// direction that costs a little speed rather than the direction that loses
/// the device. Two gigabytes of video memory is a 4K comp with a deep stack
/// and room to spare, and is inside the smallest card anybody runs this on.
/// Four gigabytes of system memory against the 16 GB reference machine is a
/// quarter of it, beside a frame cache that has its own budget on top.
///
/// A machine that *does* answer never uses these: see [`budgets_for`].
pub const DEFAULT_VRAM_BUDGET: u64 = 2 << 30;
pub const DEFAULT_RAM_BUDGET: u64 = 4 << 30;

/// The share of a reported pool the governor will spend, per docs/13 §3.
///
/// Used by whoever *can* ask the platform, so the percentage lives in one place
/// rather than at each call site that learns a figure. A pool of 0 — "not known
/// here" — yields 0, which [`budgets_for`] reads as "fall back" rather than as
/// a budget of nothing.
#[must_use]
pub fn vram_budget_for(reported_bytes: u64) -> u64 {
    reported_bytes.saturating_mul(70) / 100
}

#[must_use]
pub fn preview_cache_limit(capacity: u64, free: u64, held: u64) -> u64 {
    let reserve = capacity / 8;
    let quantum = 64 << 20;
    free.saturating_add(held).saturating_sub(reserve) / quantum * quantum
}

#[must_use]
pub fn ram_budget_for(physical_bytes: u64) -> u64 {
    physical_bytes.saturating_mul(60) / 100
}

/// The share of system memory the governor will spend on the **card** when the
/// card *is* system memory (docs/13 §3): every Apple Silicon Mac, and any
/// integrated adapter.
///
/// Lower than either single-pool share, and it has to be: on unified memory the
/// two tiers are one pool, so 70% and 60% of the same machine is 130% of it.
#[must_use]
pub fn shared_vram_budget_for(physical_bytes: u64) -> u64 {
    physical_bytes.saturating_mul(40) / 100
}

pub const UNIFIED_CARD_FLOOR: u64 = 1 << 30;

/// The pair of budgets a machine's own figures give, with the fallbacks applied
/// where it would not answer (docs/13 §3).
///
/// # In plain terms
///
/// Every reading the degradation ladder makes is a fraction of these two
/// numbers, so getting them from the machine rather than from a constant is
/// what makes the whole governor mean anything: a 24 GB card told it had 2 GB
/// would declare itself full with 22 GB free and step down for no reason, and a
/// 4 GB card told the same would hand out twice what it has and lose the
/// device. One is merely slow; the other is the crash this is all here to
/// prevent.
///
/// `reported_vram` and `physical_ram` are what the platform said, each **0**
/// where it would not say — which is the honest answer a query gives rather
/// than a guess, and the one case the fallbacks above exist for. Asking the
/// platform is the caller's job, not this crate's: the queries need a graphics
/// adapter or a system call, and a crate whose whole content is arithmetic
/// stays that way.
///
/// `unified` means the card draws from system memory — every Apple Silicon Mac,
/// any integrated adapter — where the two tiers are one pool, and spending 70%
/// of it as well as 60% of it would be spending the same memory twice.
#[must_use]
pub fn budgets_for(reported_vram: u64, physical_ram: u64, unified: bool) -> (u64, u64) {
    let ram = ram_budget_for(physical_ram);
    let card = vram_budget_for(reported_vram);
    // On unified memory the card's share comes out of the memory share rather
    // than on top of it, so the two together are what the machine can spare.
    // The card's own figure is not used there: Windows reports a token
    // carve-out for an integrated card, and Metal's working set is larger
    // than the share anyway. The floor keeps 1080p drawable on a small
    // machine, and never takes more than half the share.
    let (vram, ram) = match (unified, shared_vram_budget_for(physical_ram)) {
        (true, 0) | (false, _) => (card, ram),
        (true, share) => {
            let card = share.max(UNIFIED_CARD_FLOOR.min(ram / 2));
            (card, ram.saturating_sub(card))
        }
    };
    (
        if vram == 0 { DEFAULT_VRAM_BUDGET } else { vram },
        if ram == 0 { DEFAULT_RAM_BUDGET } else { ram },
    )
}

static MACHINE_VRAM: AtomicU64 = AtomicU64::new(0);
static MACHINE_RAM: AtomicU64 = AtomicU64::new(0);

/// Record what the machine reports, for every renderer opened from here on.
///
/// A graphics context cannot ask what the machine has, so a renderer that is
/// not the Viewer's (an export's own) opened on the fallbacks above: a 16 GB
/// card held to 2 GB, which turned work away every frame of a deep stack. The
/// layer that can ask says so here once, and [`machine`] hands it on. Either
/// figure is 0 where it was not known.
pub fn set_machine(reported_vram: u64, physical_ram: u64) {
    MACHINE_VRAM.store(reported_vram, Ordering::Relaxed);
    MACHINE_RAM.store(physical_ram, Ordering::Relaxed);
}

/// What [`set_machine`] last recorded, as `(reported_vram, physical_ram)`.
#[must_use]
pub fn machine() -> (u64, u64) {
    (
        MACHINE_VRAM.load(Ordering::Relaxed),
        MACHINE_RAM.load(Ordering::Relaxed),
    )
}

#[derive(Debug)]
struct Meter {
    budget: AtomicU64,
    used: AtomicU64,
    peak: AtomicU64,
    denials: AtomicU64,
    outside: AtomicU64,
    tier: Tier,
}

const SHARED: u64 = 1 << 63;

impl Meter {
    fn new(budget: u64, tier: Tier) -> Self {
        Meter {
            budget: AtomicU64::new(budget),
            used: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            denials: AtomicU64::new(0),
            outside: AtomicU64::new(0),
            tier,
        }
    }

    fn shared(&self) -> bool {
        self.used.load(Ordering::Relaxed) & SHARED != 0
    }

    fn bytes(&self) -> u64 {
        self.used.load(Ordering::Relaxed) & !SHARED
    }

    fn id(&self) -> usize {
        std::ptr::from_ref(self).addr()
    }

    fn outside_now(&self) -> u64 {
        if self.shared() {
            process::outside(self.tier)
                .saturating_add(process::wanted_by_others(self.tier, self.id()))
        } else {
            self.outside.load(Ordering::Relaxed)
        }
    }

    fn others(&self, own: u64) -> u64 {
        if self.shared() {
            process::used(self.tier).saturating_sub(own)
        } else {
            0
        }
    }

    /// Take `bytes` if they fit, atomically.
    ///
    /// A compare-and-swap loop rather than a fetch-add and a check afterwards:
    /// two workers racing for the last hundred megabytes must produce one grant
    /// and one refusal, and a fetch-add would let both through and then have
    /// both discover it, by which point both have allocated.
    fn take(&self, bytes: u64) -> Result<(), (u64, u64)> {
        let budget = self
            .budget
            .load(Ordering::Relaxed)
            .saturating_sub(self.outside_now());
        let mut word = self.used.load(Ordering::Relaxed);
        loop {
            let used = word & !SHARED;
            let held = used.saturating_add(self.others(used));
            let fits = used.checked_add(bytes).filter(|next| *next < SHARED);
            let fits = fits.filter(|_| held.saturating_add(bytes) <= budget);
            let Some(next) = fits else {
                self.denials.fetch_add(1, Ordering::Relaxed);
                return Err((bytes, budget.saturating_sub(held)));
            };
            if word & SHARED != 0 {
                if let Err(held) = process::try_add(self.tier, bytes, budget) {
                    self.denials.fetch_add(1, Ordering::Relaxed);
                    return Err((bytes, budget.saturating_sub(held)));
                }
                let used = self.used.fetch_add(bytes, Ordering::AcqRel) & !SHARED;
                self.peak.fetch_max(used + bytes, Ordering::Relaxed);
                return Ok(());
            }
            match self
                .used
                .compare_exchange_weak(word, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => {
                    self.peak.fetch_max(next, Ordering::Relaxed);
                    return Ok(());
                }
                Err(actual) => word = actual,
            }
        }
    }

    fn give_back(&self, bytes: u64) {
        // Saturating rather than wrapping: a double release would otherwise
        // make the ledger claim a negative amount is held, and a ledger that
        // reads below zero is worse than one that reads slightly high — the
        // first grants memory that is gone, the second only refuses early.
        let mut word = self.used.load(Ordering::Relaxed);
        loop {
            let next = (word & SHARED) | (word & !SHARED).saturating_sub(bytes);
            match self
                .used
                .compare_exchange_weak(word, next, Ordering::AcqRel, Ordering::Relaxed)
            {
                Ok(_) => {
                    if word & SHARED != 0 {
                        process::sub(self.tier, word - next);
                    }
                    return;
                }
                Err(actual) => word = actual,
            }
        }
    }
}

/// One ledger per renderer. Shared by `Arc`, read and written from any thread.
#[derive(Debug)]
pub struct Ledger {
    vram: Meter,
    ram: Meter,
    drawing: AtomicU64,
    exports: AtomicBool,
}

impl Default for Ledger {
    fn default() -> Self {
        Ledger {
            vram: Meter::new(DEFAULT_VRAM_BUDGET, Tier::Vram),
            ram: Meter::new(DEFAULT_RAM_BUDGET, Tier::Ram),
            drawing: AtomicU64::new(0),
            exports: AtomicBool::new(false),
        }
    }
}

impl Ledger {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Ledger::default())
    }

    #[must_use]
    pub fn with_budgets(vram: u64, ram: u64) -> Arc<Self> {
        Arc::new(Ledger {
            vram: Meter::new(vram, Tier::Vram),
            ram: Meter::new(ram, Tier::Ram),
            drawing: AtomicU64::new(0),
            exports: AtomicBool::new(false),
        })
    }

    pub fn join_process(&self) {
        for meter in [&self.vram, &self.ram] {
            let word = meter.used.fetch_or(SHARED, Ordering::AcqRel);
            if word & SHARED == 0 {
                process::add(meter.tier, word);
            }
        }
    }

    pub fn want(&self, tier: Tier, bytes: u64) {
        let meter = self.meter(tier);
        if meter.shared() {
            process::want(tier, meter.id(), bytes);
        }
    }

    pub fn unwant(&self, tier: Tier) {
        process::unwant(tier, self.meter(tier).id());
    }

    pub fn begin_drawing(&self) {
        if self.vram.shared() {
            self.drawing.fetch_add(1, Ordering::AcqRel);
            process::draw(true);
        }
    }

    pub fn end_drawing(&self) {
        let ours = self
            .drawing
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
        if ours.is_ok() {
            process::draw(false);
        }
    }

    pub fn stop_drawing(&self) {
        for _ in 0..self.drawing.swap(0, Ordering::AcqRel) {
            process::draw(false);
        }
    }

    pub fn mark_export(&self) {
        if !self.exports.swap(true, Ordering::AcqRel) {
            process::export(true);
        }
    }

    pub fn end_export(&self) {
        if self.exports.swap(false, Ordering::AcqRel) {
            process::export(false);
        }
    }

    #[must_use]
    pub fn exports(&self) -> bool {
        self.exports.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn others_drawing(&self) -> bool {
        self.vram.shared() && process::drawing() > self.drawing.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn others(&self, tier: Tier) -> u64 {
        let meter = self.meter(tier);
        meter.others(meter.bytes())
    }

    fn meter(&self, tier: Tier) -> &Meter {
        match tier {
            Tier::Vram => &self.vram,
            Tier::Ram => &self.ram,
        }
    }

    /// Ask for `bytes` of `tier`.
    ///
    /// The answer is a [`Reservation`] that holds the memory until it is
    /// dropped, or [`BudgetError::Denied`] naming what was wanted and what was
    /// free. A denial is the degradation ladder's trigger (docs/13 §4), not
    /// necessarily a failure to report.
    ///
    /// # Errors
    ///
    /// [`BudgetError::Denied`].
    pub fn reserve(self: &Arc<Self>, tier: Tier, bytes: u64) -> Result<Reservation, BudgetError> {
        self.meter(tier)
            .take(bytes)
            .map_err(|(wanted, free)| BudgetError::Denied { tier, wanted, free })?;
        Ok(Reservation {
            ledger: Arc::clone(self),
            tier,
            bytes,
        })
    }

    /// [`Ledger::reserve`] for a raster, worked out by the same checked
    /// multiplication the allocation will use.
    ///
    /// The pairing is the point: a caller that reserves `w * h * 4` and then
    /// allocates `w * h * 8` has a ledger that lies, and a ledger that lies is
    /// worse than none because it will confidently grant the frame that breaks
    /// the machine.
    ///
    /// # Errors
    ///
    /// [`BudgetError::Overflow`] if the sizes do not multiply;
    /// [`BudgetError::Denied`] if they do and there is no room.
    pub fn reserve_raster(
        self: &Arc<Self>,
        tier: Tier,
        width: u64,
        height: u64,
        channels: u64,
        bytes_per_sample: u64,
    ) -> Result<Reservation, BudgetError> {
        let bytes = checked_raster_bytes(width, height, channels, bytes_per_sample)?;
        self.reserve(tier, bytes)
    }

    /// Take `bytes` if they fit, and answer `None` rather than an error if they
    /// do not — for the caller whose response to "no" is to do less rather than
    /// to stop.
    #[must_use]
    pub fn try_reserve(self: &Arc<Self>, tier: Tier, bytes: u64) -> Option<Reservation> {
        self.reserve(tier, bytes).ok()
    }

    #[must_use]
    pub fn used(&self, tier: Tier) -> u64 {
        self.meter(tier).bytes()
    }

    #[must_use]
    pub fn budget(&self, tier: Tier) -> u64 {
        self.meter(tier).budget.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn free(&self, tier: Tier) -> u64 {
        self.budget(tier).saturating_sub(self.held(tier))
    }

    #[must_use]
    pub fn outside(&self, tier: Tier) -> u64 {
        self.meter(tier).outside_now()
    }

    pub fn set_outside(&self, tier: Tier, bytes: u64) {
        let meter = self.meter(tier);
        if meter.shared() {
            process::set_outside(tier, bytes);
        }
        meter.outside.store(bytes, Ordering::Relaxed);
    }

    #[must_use]
    pub fn held(&self, tier: Tier) -> u64 {
        self.used(tier)
            .saturating_add(self.others(tier))
            .saturating_add(self.outside(tier))
    }

    #[must_use]
    pub fn spare(&self, tier: Tier) -> u64 {
        (self.budget(tier).saturating_mul(85) / 100).saturating_sub(self.held(tier))
    }

    #[must_use]
    pub fn peak(&self, tier: Tier) -> u64 {
        self.meter(tier).peak.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn denials(&self, tier: Tier) -> u64 {
        self.meter(tier).denials.load(Ordering::Relaxed)
    }

    /// Move the ceiling — the frontend's preference, or a platform figure once
    /// somebody has asked the platform.
    ///
    /// Lowering it below what is already held is allowed and does not take
    /// anything away: the reservations that exist are memory that exists. What
    /// it does is refuse everything new until enough has been given back, which
    /// is exactly what shrinking a budget under pressure should do.
    pub fn set_budget(&self, tier: Tier, bytes: u64) {
        self.meter(tier).budget.store(bytes, Ordering::Relaxed);
    }

    pub fn reset_statistics(&self) {
        for meter in [&self.vram, &self.ram] {
            meter.peak.store(meter.bytes(), Ordering::Relaxed);
            meter.denials.store(0, Ordering::Relaxed);
        }
    }

    /// How close to the ceiling this tier is, without reserving anything.
    ///
    /// Readable by a kernel that would rather trim its own work than be
    /// refused — the particle system's cap rung is the first of those
    /// (docs/13 §4 step 3). Deliberately cheap: two relaxed atomic loads, so
    /// asking once per effect costs nothing measurable.
    #[must_use]
    pub fn pressure(&self, tier: Tier) -> Pressure {
        let (used, budget) = (self.held(tier), self.budget(tier));
        if budget == 0 {
            return Pressure::Full;
        }
        // Integer percent rather than a float: this is compared against fixed
        // thresholds and reported in a status line, and neither wants a value
        // that differs in the last bit between machines (docs/14 §3).
        let percent = used.saturating_mul(100) / budget;
        match percent {
            0..=74 => Pressure::Easy,
            75..=89 => Pressure::Tight,
            90..=99 => Pressure::Severe,
            _ => Pressure::Full,
        }
    }

    /// Every number this ledger keeps, read in one go.
    ///
    /// For the status readout, which has to show all of them together or not at
    /// all: "silent degradation is a bug" (docs/13 §4), and a reader that took
    /// them one at a time would show a used figure from one moment against a
    /// budget from another and could report an impossible state.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            vram: self.tier_snapshot(Tier::Vram),
            ram: self.tier_snapshot(Tier::Ram),
        }
    }

    fn tier_snapshot(&self, tier: Tier) -> TierSnapshot {
        TierSnapshot {
            used: self.held(tier),
            budget: self.budget(tier),
            peak: self.peak(tier),
            denials: self.denials(tier),
            pressure: self.pressure(tier),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    pub vram: TierSnapshot,
    pub ram: TierSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TierSnapshot {
    pub used: u64,
    pub budget: u64,
    pub peak: u64,
    /// How many reservations have been refused since then.
    ///
    /// **The field to read when something is slow.** A tier sitting under its
    /// budget with a denial count climbing is a tier that is turning work away
    /// — which is a different fault from one that is merely full, and is
    /// invisible in every other number here.
    pub denials: u64,
    pub pressure: Pressure,
}

/// How close a tier is to its ceiling.
///
/// The signal the degradation ladder reads. Ordered, so `>=` is a meaningful
/// test and a caller can say "trim above Tight" in one comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pressure {
    Easy,
    /// Three quarters to nine tenths. Cheap trims are worth making.
    Tight,
    /// Nine tenths and up. Trim properly; a refusal is close.
    Severe,
    Full,
}

impl Pressure {
    #[must_use]
    pub const fn should_trim(self) -> bool {
        matches!(self, Pressure::Severe | Pressure::Full)
    }
}

/// Memory the ledger has granted, held until this is dropped.
///
/// # In plain terms
///
/// This *is* the accounting. There is no "release" to call and no way to call it
/// twice: the memory is given back when the value goes out of scope, including
/// when that happens because something failed half way through, which is the
/// case a hand-written release is always eventually missing.
///
/// Keep it beside the thing it paid for — in the same struct, in the same `Vec`
/// — so that the two cannot be separated by a later edit. A reservation that
/// outlives its allocation only makes the ledger pessimistic; one that dies
/// first makes it wrong.
#[derive(Debug)]
pub struct Reservation {
    ledger: Arc<Ledger>,
    tier: Tier,
    bytes: u64,
}

impl Reservation {
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    #[must_use]
    pub fn tier(&self) -> Tier {
        self.tier
    }

    /// Fold another reservation of the same tier into this one.
    ///
    /// For the caller accumulating a frame's worth and wanting one value to
    /// drop at the end rather than a growing `Vec` of them.
    ///
    /// Same-tier only, and a mismatch **hands the other back** rather than
    /// answering false and dropping it. The difference matters: this takes
    /// ownership, so a bare `bool` would mean a caller that got the tiers wrong
    /// silently released memory it still holds, and the ledger would then grant
    /// that memory to somebody else. Giving it back makes the mistake
    /// impossible to make quietly.
    ///
    /// # Errors
    ///
    /// The reservation that was handed in, unchanged, when its tier is not this
    /// one's.
    pub fn absorb(&mut self, mut other: Reservation) -> Result<(), Reservation> {
        if other.tier != self.tier {
            return Err(other);
        }
        // Take the bytes across, then let `other` drop *empty*: a destructor
        // giving back nought is a no-op, and dropping — rather than
        // forgetting — is what releases its `Arc` on the ledger. `mem::forget`
        // here leaked one strong count per fold, which is one per work texture
        // per frame, and a ledger that could never be freed once its renderer
        // was rebuilt.
        self.bytes = self.bytes.saturating_add(other.bytes);
        other.bytes = 0;
        drop(other);
        Ok(())
    }

    #[must_use]
    pub fn split(&mut self, bytes: u64) -> Self {
        let bytes = bytes.min(self.bytes);
        self.bytes -= bytes;
        Self {
            ledger: Arc::clone(&self.ledger),
            tier: self.tier,
            bytes,
        }
    }

    pub fn shrink_to(&mut self, bytes: u64) {
        let Some(giving_back) = self.bytes.checked_sub(bytes) else {
            return;
        };
        self.ledger.meter(self.tier).give_back(giving_back);
        self.bytes = bytes;
    }

    pub fn split_off(&mut self, bytes: u64) -> Option<Self> {
        self.bytes = self.bytes.checked_sub(bytes)?;
        Some(Self {
            ledger: Arc::clone(&self.ledger),
            tier: self.tier,
            bytes,
        })
    }
}

impl Drop for Ledger {
    fn drop(&mut self) {
        for meter in [&self.vram, &self.ram] {
            if meter.shared() {
                process::sub(meter.tier, meter.bytes());
            }
            process::unwant(meter.tier, meter.id());
        }
        if self.exports.load(Ordering::Acquire) {
            process::export(false);
        }
        for _ in 0..self.drawing.load(Ordering::Acquire) {
            process::draw(false);
        }
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.ledger.meter(self.tier).give_back(self.bytes);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    #[test]
    fn a_machine_that_answers_is_budgeted_by_what_it_has() {
        let (vram, ram) = budgets_for(24 * GB, 32 * GB, false);
        assert_eq!(vram, 24 * GB * 70 / 100, "70% of the card");
        assert_eq!(ram, 32 * GB * 60 / 100, "60% of physical");

        // A small card is budgeted small, which is the direction that matters:
        // the fallback would have promised this one every byte it has and then
        // some, which is the driver reset the whole ledger exists to avoid.
        let (small, _) = budgets_for(2 * GB, 32 * GB, false);
        assert_eq!(small, 2 * GB * 70 / 100);
        assert!(
            small < DEFAULT_VRAM_BUDGET,
            "under the fallback, which on this card is the whole of it"
        );

        let (card, host) = budgets_for(512 << 20, 16 * GB, true);
        assert_eq!(
            card,
            16 * GB * 40 / 100,
            "a shared card takes 40% of the machine"
        );
        assert_eq!(
            card + host,
            16 * GB * 60 / 100,
            "out of the 60%, not on top of it"
        );
    }

    #[test]
    fn a_refusal_names_what_was_wanted_and_what_was_free() {
        let ledger = Ledger::with_budgets(1000, 1000);
        let _held = ledger.reserve(Tier::Vram, 700).unwrap();

        let refused = ledger.reserve(Tier::Vram, 400).unwrap_err();
        assert_eq!(
            refused,
            BudgetError::Denied {
                tier: Tier::Vram,
                wanted: 400,
                free: 300
            }
        );
        let words = refused.to_string();
        assert!(words.contains("400") && words.contains("300"), "{words}");
        assert!(words.contains("video memory"), "{words}");

        assert_eq!(ledger.used(Tier::Vram), 700);
        assert_eq!(ledger.denials(Tier::Vram), 1);

        assert!(ledger.reserve(Tier::Vram, 300).is_ok());
    }

    #[test]
    fn two_threads_racing_for_the_last_of_it_get_one_grant_between_them() {
        // The property a fetch-add would not have: both would be let through
        // and both would discover it afterwards, by which point both have
        // allocated.
        for _ in 0..200 {
            let ledger = Ledger::with_budgets(100, 100);
            let a = Arc::clone(&ledger);
            let b = Arc::clone(&ledger);
            // The reservations are carried back out rather than tested for
            // success inside the thread: dropping one at the end of the closure
            // would give its bytes back before the other had asked, and both
            // would then be granted for the entirely innocent reason that they
            // never overlapped.
            let one = std::thread::spawn(move || a.reserve(Tier::Vram, 60));
            let two = std::thread::spawn(move || b.reserve(Tier::Vram, 60));
            let (one, two) = (one.join().unwrap(), two.join().unwrap());
            let granted = usize::from(one.is_ok()) + usize::from(two.is_ok());
            assert_eq!(granted, 1, "exactly one of two racing asks may win");
            assert_eq!(ledger.used(Tier::Vram), 60);
            drop((one, two));
            assert_eq!(ledger.used(Tier::Vram), 0);
        }
    }

    #[test]
    fn a_raster_is_reserved_by_the_arithmetic_that_will_allocate_it() {
        let ledger = Ledger::with_budgets(1 << 30, 1 << 30);
        let held = ledger.reserve_raster(Tier::Vram, 1920, 1080, 4, 2).unwrap();
        assert_eq!(held.bytes(), 1920 * 1080 * 4 * 2);

        assert_eq!(
            ledger
                .reserve_raster(Tier::Vram, u64::MAX, 2, 4, 4)
                .unwrap_err(),
            BudgetError::Overflow
        );
    }

    #[test]
    fn absorbing_folds_two_into_one_without_releasing_either() {
        let ledger = Ledger::with_budgets(1000, 1000);
        let mut a = ledger.reserve(Tier::Vram, 100).unwrap();
        let b = ledger.reserve(Tier::Vram, 250).unwrap();
        assert_eq!(ledger.used(Tier::Vram), 350);

        assert!(a.absorb(b).is_ok());
        assert_eq!(a.bytes(), 350);
        assert_eq!(
            ledger.used(Tier::Vram),
            350,
            "folding must not release anything"
        );

        let ram = ledger.reserve(Tier::Ram, 10).unwrap();
        let ram = a.absorb(ram).expect_err("a mismatched tier comes back");
        assert_eq!(ram.bytes(), 10);
        assert_eq!(ledger.used(Tier::Ram), 10);
        drop(ram);
        assert_eq!(ledger.used(Tier::Ram), 0);

        drop(a);
        assert_eq!(ledger.used(Tier::Vram), 0);
    }

    #[test]
    fn pressure_reads_the_ceiling_without_reserving_anything() {
        let ledger = Ledger::with_budgets(100, 100);
        assert_eq!(ledger.pressure(Tier::Vram), Pressure::Easy);

        let _a = ledger.reserve(Tier::Vram, 80).unwrap();
        assert_eq!(ledger.pressure(Tier::Vram), Pressure::Tight);
        assert!(!Pressure::Tight.should_trim());

        let _b = ledger.reserve(Tier::Vram, 12).unwrap();
        assert_eq!(ledger.pressure(Tier::Vram), Pressure::Severe);
        assert!(Pressure::Severe.should_trim());

        let _c = ledger.reserve(Tier::Vram, 8).unwrap();
        assert_eq!(ledger.pressure(Tier::Vram), Pressure::Full);

        assert_eq!(ledger.used(Tier::Vram), 100);
        assert!(Pressure::Full > Pressure::Easy);
    }
}

//! A plan played from frame 0 in order, its racks run offline: what an
//! export writes and every mixdown reads, so a file is the preview's own
//! arithmetic (docs/09-AUDIO.md).
//!
//! Runs on whichever thread asks (an export's, a measure's), never the
//! callback. Waits for decodes and plugins as long as they take.

use lumit_audio::block::{MixWork, SCRATCH_FRAMES};
use lumit_audio::plan::{Fader, MixPlan};
use lumit_audio::rack::RackPuller;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const STEP_FRAMES: usize = 64 * SCRATCH_FRAMES;

pub struct Render {
    plan: Arc<MixPlan>,
    work: MixWork,
    racks: RackPuller,
    offline: bool,
    at: usize,
    /// Frames the limiter still owes: the master comes out this late, so the
    /// first ones mixed are not the mix.
    owed: usize,
}

impl Render {
    #[must_use]
    pub fn new(plan: Arc<MixPlan>, rate: u32, limit: bool) -> Self {
        Self::at_frame(plan, rate, limit, true, 0)
    }

    pub(super) fn at_frame(
        plan: Arc<MixPlan>,
        rate: u32,
        limit: bool,
        offline: bool,
        at: usize,
    ) -> Self {
        let mut work = MixWork::new(rate);
        work.set_limiter(limit);
        let owed = work.latency() as usize;
        Self {
            plan,
            work,
            racks: RackPuller::new(rate, offline),
            offline,
            at,
            owed,
        }
    }

    pub(super) fn nested(plan: Arc<MixPlan>, rate: u32, offline: bool, at: usize) -> Self {
        let mut run = Self::at_frame(plan, rate, false, offline, at);
        run.work.set_open(true);
        run
    }

    /// The next frames of the mix into `out` (interleaved stereo,
    /// overwritten).
    pub fn fill(&mut self, out: &mut [f32]) {
        self.fill_until(out, &AtomicBool::new(false));
    }

    pub(super) fn fill_until(&mut self, out: &mut [f32], cancel: &AtomicBool) -> bool {
        let mut spare = [0.0f32; SCRATCH_FRAMES * 2];
        while self.owed > 0 {
            let n = self.owed.min(SCRATCH_FRAMES);
            if !self.mix(&mut spare[..n * 2], cancel) {
                return false;
            }
            self.owed -= n;
        }
        self.mix(out, cancel)
    }

    pub(super) fn advance_to(
        &mut self,
        to: usize,
        scratch: &mut [f32],
        cancel: &AtomicBool,
    ) -> bool {
        let start = self.at.saturating_sub(self.latency() - self.owed);
        if start > to || scratch.len() < 2 {
            return false;
        }
        let Some(preroll) = self.work.preroll(&self.plan).filter(|n| to - start > *n) else {
            return self.skip(to - start, scratch, cancel);
        };
        if preroll == 0 {
            self.at = to;
            return true;
        }
        let mut trial = Self::at_frame(
            Arc::clone(&self.plan),
            self.work.rate(),
            true,
            self.offline,
            to - preroll,
        );
        if !trial.skip(preroll, scratch, cancel) {
            return false;
        }
        if trial.work.released() {
            *self = trial;
            return true;
        }
        self.skip(to - start, scratch, cancel)
    }

    fn skip(&mut self, mut count: usize, scratch: &mut [f32], cancel: &AtomicBool) -> bool {
        while count > 0 {
            let n = count.min(scratch.len() / 2);
            if cancel.load(Ordering::Relaxed) || !self.fill_until(&mut scratch[..n * 2], cancel) {
                return false;
            }
            count -= n;
        }
        true
    }

    pub(super) fn plan(&self) -> &MixPlan {
        &self.plan
    }
    pub(super) fn history(&self) -> lumit_audio::block::MixHistory {
        self.work.history(&self.plan)
    }
    pub(super) fn latency(&self) -> usize {
        self.work.latency() as usize
    }
    pub(super) fn resume(&mut self, frame: usize, history: lumit_audio::block::MixHistory) {
        self.at = frame + self.latency();
        self.owed = 0;
        self.work.resume(&self.plan, history);
    }

    pub(super) fn observe_input(&mut self, node: u16, frames: usize) {
        self.work
            .observe_input(node, frames.saturating_add(self.owed));
    }

    pub(super) fn input(&mut self, node: u16) -> Option<&mut Vec<f32>> {
        self.work.observed_input(node)
    }

    fn mix(&mut self, out: &mut [f32], cancel: &AtomicBool) -> bool {
        let frames = out.len() / 2;
        let to = self.at.saturating_add(frames);
        if !self.plan.prepare(self.at, to, self.offline, cancel) {
            return false;
        }
        self.plan
            .mix_block(self.at, out, &mut self.work, &mut self.racks, None, None);
        self.at = to;
        true
    }
}

pub(super) fn each_step(
    plan: Arc<MixPlan>,
    rate: u32,
    limit: bool,
    on_step: &mut dyn FnMut(usize, &[f32]) -> bool,
) {
    let total = plan.total_frames;
    let mut run = Render::new(plan, rate, limit);
    let mut chunk = vec![0.0f32; total.min(STEP_FRAMES) * 2];
    for at in (0..total).step_by(STEP_FRAMES) {
        let step = &mut chunk[..(total - at).min(STEP_FRAMES) * 2];
        run.fill(step);
        if !on_step(at, step) {
            return;
        }
    }
}

#[must_use]
pub fn render_range(
    plan: Arc<MixPlan>,
    rate: u32,
    limit: bool,
    keep: Range<usize>,
    stop: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<Vec<f32>> {
    let end = keep.end.min(plan.total_frames);
    if keep.start > keep.end || stop.load(Ordering::Relaxed) {
        return None;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(end.saturating_sub(keep.start).checked_mul(2)?)
        .ok()?;
    each_step(plan, rate, limit, &mut |at, step| {
        let done = at + step.len() / 2;
        let within = |frame: usize| (frame.clamp(at, done) - at) * 2;
        out.extend_from_slice(&step[within(keep.start)..within(end)]);
        on_progress(done.min(end) as f64 / end.max(1) as f64);
        done < end && !stop.load(Ordering::Relaxed)
    });
    (!stop.load(Ordering::Relaxed)).then_some(out)
}

#[must_use]
pub fn render(
    plan: Arc<MixPlan>,
    rate: u32,
    limit: bool,
    on_progress: &mut dyn FnMut(f64),
) -> Vec<f32> {
    let whole = 0..plan.total_frames;
    let never = AtomicBool::new(false);
    render_range(plan, rate, limit, whole, &never, on_progress).unwrap_or_default()
}

pub(crate) struct MixRange {
    run: Render,
    block: Vec<f32>,
    block_end: usize,
    first: usize,
    frames: usize,
    sent: usize,
}

impl MixRange {
    pub(crate) fn new(
        plan: Arc<MixPlan>,
        rate: u32,
        limit: bool,
        first: usize,
        frames: usize,
    ) -> Self {
        Self {
            run: Render::new(plan, rate, limit),
            block: vec![0.0; STEP_FRAMES * 2],
            block_end: 0,
            first,
            frames,
            sent: 0,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.frames
    }

    pub(crate) fn sent(&self) -> usize {
        self.sent
    }

    pub(crate) fn through(&mut self, frames: usize) -> Vec<f32> {
        let mut out = Vec::new();
        while let Ok(Some(step)) = self.read(frames, &AtomicBool::new(false)) {
            out.extend_from_slice(step);
        }
        out
    }

    pub(crate) fn read(
        &mut self,
        through: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<&[f32]>, super::graph::GraphError> {
        let remaining = self.frames.min(through).saturating_sub(self.sent);
        if remaining == 0 {
            return Ok(None);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(super::graph::GraphError::Cancelled);
        }
        let at = self.first.saturating_add(self.sent);
        let plan = self.run.plan();
        let total = plan.total_frames;
        if at >= total || (plan.clips.is_empty() && plan.racks.is_empty()) {
            let count = remaining.min(STEP_FRAMES);
            self.block[..count * 2].fill(0.0);
            self.sent += count;
            return Ok(Some(&self.block[..count * 2]));
        }
        if self.block_end == 0 && at >= STEP_FRAMES {
            let start = at - at % STEP_FRAMES;
            if !self.run.advance_to(start, &mut self.block, cancel) {
                return Err(super::graph::GraphError::Cancelled);
            }
            self.block_end = start;
        }
        while at >= self.block_end {
            let count = STEP_FRAMES.min(total - self.block_end);
            if cancel.load(Ordering::Relaxed)
                || !self.run.fill_until(&mut self.block[..count * 2], cancel)
            {
                return Err(super::graph::GraphError::Cancelled);
            }
            self.block_end += count;
        }
        let offset = at % STEP_FRAMES;
        let count = remaining.min(self.block_end - at);
        self.sent += count;
        Ok(Some(&self.block[offset * 2..(offset + count) * 2]))
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Measured {
    /// Integrated loudness, in LUFS. Minus infinity for a silent mix.
    pub integrated: f64,
    /// The loudest true peak, in dBTP.
    pub true_peak_db: f64,
    /// Loudness range, in LU.
    pub range: f64,
    /// The loudest short-term reading, in LUFS.
    pub short_term_max: f64,
}

/// `plan`'s master measured as playback and an export hear it: through the
/// limiter at the plan's ceiling. None once `stop` is raised. `on_progress`
/// as [`render`]'s.
#[must_use]
pub fn measure(
    plan: &MixPlan,
    rate: u32,
    stop: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<Measured> {
    // A tenth of a second at a time, the step the short-term reading moves by.
    let step = (rate as usize / 10).max(1);
    let total = plan.total_frames;
    let mut run = Render::new(Arc::new(plan.clone()), rate, true);
    let mut meter = lumit_audio::loudness::Loudness::new(rate);
    let mut chunk = vec![0.0f32; step * 2];
    let mut short_term_max = f64::NEG_INFINITY;
    let mut done = 0usize;
    let mut told = 0usize;
    while done < total {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let n = (total - done).min(step);
        run.fill(&mut chunk[..n * 2]);
        meter.add(&chunk[..n * 2]);
        short_term_max = short_term_max.max(f64::from(meter.reading().short_term));
        done += n;
        let now = done * 100 / total;
        if now != told {
            told = now;
            on_progress(done as f64 / total as f64);
        }
    }
    let reading = meter.reading();
    Some(Measured {
        integrated: f64::from(reading.integrated),
        true_peak_db: 20.0 * f64::from(reading.true_peak.max(1e-10)).log10(),
        range: f64::from(reading.range),
        short_term_max,
    })
}

/// How far from a loudness a mix may land, in LU.
const LAND_WITHIN: f64 = 0.5;

/// Move `plan`'s master so the mix, as it is heard, measures `lufs`: lift
/// it by the difference, measure again, and where the limiter took more
/// than half a unit back, lift once more by what the two measures say a
/// decibel buys. With `verify` the mix is measured after that too. Answers
/// the whole lift in dB and the last measure (the one after the lift when
/// verified or not needed, else the one before the correction), or None
/// when stopped. A silent mix keeps its master. `on_progress` as
/// [`render`]'s.
pub fn land(
    plan: &mut MixPlan,
    rate: u32,
    lufs: f64,
    verify: bool,
    stop: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<(f64, Measured)> {
    let mut pass = 0.0;
    let mut measured = |plan: &MixPlan, pass: &mut f64| {
        let at = *pass;
        *pass += 1.0;
        measure(plan, rate, stop, &mut |f| on_progress((at + f) / 3.0))
    };
    let before = measured(plan, &mut pass)?;
    if !before.integrated.is_finite() {
        on_progress(1.0);
        return Some((0.0, before));
    }
    let first = lufs - before.integrated;
    lift(plan, first);
    let after = measured(plan, &mut pass)?;
    let short = lufs - after.integrated;
    if !after.integrated.is_finite() || short.abs() <= LAND_WITHIN {
        on_progress(1.0);
        return Some((first, after));
    }
    // The limiter gives back less than a decibel for each one put in.
    let per_db = if first.abs() > 1e-6 {
        ((after.integrated - before.integrated) / first).clamp(0.2, 1.0)
    } else {
        1.0
    };
    let more = short / per_db;
    lift(plan, more);
    let last = if verify {
        measured(plan, &mut pass)?
    } else {
        after
    };
    on_progress(1.0);
    Some((first + more, last))
}

pub fn aim(
    plan: &mut MixPlan,
    rate: u32,
    lufs: f64,
    true_peak_db: f64,
    stop: &AtomicBool,
    on_progress: &mut dyn FnMut(f64),
) -> Option<()> {
    plan.ceiling = lumit_audio::mix::db_to_gain(true_peak_db);
    land(plan, rate, lufs, false, stop, on_progress).map(|_| ())
}

pub fn lift(plan: &mut MixPlan, db: f64) {
    scale(&mut plan.master, 10f64.powf(db / 20.0) as f32);
}

fn scale(fader: &mut Fader, gain: f32) {
    fader.gain = fader.gain.map(|g| g * gain);
    if let Some(envelope) = &mut fader.envelope {
        let mut scaled = (**envelope).clone();
        for point in scaled
            .points
            .iter_mut()
            .chain(scaled.exact.iter_mut().flat_map(|run| run.gains.iter_mut()))
        {
            *point = point.map(|g| g * gain);
        }
        *envelope = Arc::new(scaled);
    }
}

/// `plan` as one bus's stem: only node `bus` reaches the master, at its own
/// fader, with the master's fader, limiter and ceiling left out. None when
/// the plan will not take it (it always should).
#[must_use]
pub fn stem(plan: &MixPlan, bus: u16) -> Option<MixPlan> {
    let mut stem = plan.clone();
    for (i, node) in stem.nodes.iter_mut().enumerate() {
        if i == usize::from(bus) {
            node.out = None;
        } else if node.out.is_none() {
            node.out_on = false;
        }
    }
    for clip in &mut stem.clips {
        if clip.node == lumit_audio::plan::NONE {
            clip.silent = true;
        }
    }
    stem.master = Fader::default();
    stem.ceiling = f32::MAX;
    stem.finish().ok()
}

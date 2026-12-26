//! Racks on nodes: audio effects that run on a strip's whole sum, ahead of
//! the callback (docs/09-AUDIO.md).
//!
//! A rack is opened from a [`RackOpener`] the plan carries and runs as a
//! [`RackStream`], one block at a time. Its output reaches the mix two ways:
//!
//! - **Live**, the rack thread ([`crate::rack_thread`]) runs each racked
//!   node's stream ahead of the playhead and writes what comes out into the
//!   node's [`RackRing`], which the audio callback reads without waiting.
//! - **Offline** and on that rack thread, a [`RackPuller`] runs the streams
//!   itself as [`crate::plan::MixPlan::mix_block`] asks for their output.
//!
//! Either way a rack that delays its sound (a lookahead, say) is fed that
//! much ahead of where its output is wanted, so its delay is never heard.
//!
//! The ring is written by one thread and read by the callback with atomics
//! only. The puller runs on whichever thread owns it and may allocate.

use crate::block::{MixWork, RackSource, SCRATCH_FRAMES};
use crate::plan::MixPlan;
use arc_swap::ArcSwapOption;
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{fence, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

/// How many frames a rack processes at a time. The same as
/// `lumit_core::fx::audio_chain::AUDIO_BLOCK_FRAMES`, which this crate does
/// not depend on.
pub const AUDIO_BLOCK_FRAMES: usize = 512;

pub struct RackSidechain {
    pub effect: u128,
    pub(crate) node: u16,
    pub samples: Vec<f32>,
}
pub(crate) const LIVE_RUN_IN: usize = 4;

/// One opened rack, with its state. Fed one [`AUDIO_BLOCK_FRAMES`] block at
/// a time, in order.
pub trait RackStream: Send {
    fn has_live_controls(&self) -> bool {
        false
    }

    fn process_routed(
        &mut self,
        input: &[f32],
        _sidechains: &[RackSidechain],
        output: &mut [f32],
        at: i64,
    ) -> bool {
        self.process(input, output, at)
    }

    /// How many frames late its output is.
    fn latency(&self) -> u32;
    /// How long it goes on sounding after its input stops, in frames.
    fn tail(&self) -> u32;
    /// Process one block of interleaved stereo `input` into `output`; `at` is
    /// the timeline frame of the input's first frame. False when it could
    /// not, and the block is then heard dry.
    fn process(&mut self, input: &[f32], output: &mut [f32], at: i64) -> bool;
    /// The stream as itself, so the opener that made it can reach its own
    /// type in [`RackOpener::update`]. Written `self` in every stream.
    fn as_any_mut(&mut self) -> &mut dyn Any;
    fn quick(&self) -> bool {
        false
    }
    fn rewinds(&self) -> bool {
        false
    }
    fn rewind(&mut self, frames: usize) {
        let _ = frames;
    }
    fn wants_reopen(&self) -> bool {
        false
    }
}

pub trait RackOpener: Send + Sync {
    /// The rack's structure: which effects, in which order, which are on,
    /// and any plugin state. Not their parameter values. Equal for two
    /// openers of the same structure, so a stream is kept open across a plan
    /// swap and handed the new values through [`Self::update`] instead:
    /// dragging or keying a parameter never restarts the stream and never
    /// cuts a tail.
    fn identity(&self) -> u64;
    /// A fresh stream at `rate`. `offline` for an export, which may take as
    /// long as it needs. None when the rack will not open: its node is then
    /// heard dry.
    fn open(&self, rate: u32, offline: bool) -> Option<Box<dyn RackStream>>;
    fn open_live(&self, rate: u32) -> Option<Box<dyn RackStream>> {
        self.open(rate, false)
    }
    /// Hand an open stream of the same identity this opener's parameter
    /// values, without restarting it. Answers whether it did. The default
    /// hands nothing, and the stream carries on as it was, which is right for
    /// an opener whose identity covers its values too. A stream whose delay
    /// changes with the new values is started again.
    fn update(&self, stream: &mut dyn RackStream) -> bool {
        let _ = stream;
        false
    }
}

/// A racked node's output waiting for the callback, by timeline frame.
///
/// One writer (the rack thread) and one reader (the callback). The writer
/// appends at the frame it has produced to; the reader copies what it needs
/// from the frames still in the ring. A restart (a seek, a new stream) moves
/// the generation on, and a read that saw the generation change while it
/// copied hands back nothing, so the sound of one moment is never played as
/// another's.
pub struct RackRing {
    /// Interleaved stereo as f32 bits, `capacity` frames.
    samples: ArcSwapOption<Box<[AtomicU32]>>,
    /// Frames the ring holds: a power of two.
    capacity: usize,
    /// The first frame still in the ring, and one past the last written.
    valid_from: AtomicI64,
    produced_to: AtomicI64,
    /// Odd while a restart is under way. Moved on by every restart.
    gen: AtomicU64,
    tail: AtomicU32,
}

struct Opened {
    gen: u64,
    frames: usize,
}

impl RackRing {
    /// A ring of at least a second at `rate`, empty.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        let ring = Self::lazy(rate);
        ring.allocate();
        ring
    }

    #[must_use]
    pub fn lazy(rate: u32) -> Self {
        let capacity = (rate as usize).max(4 * SCRATCH_FRAMES).next_power_of_two();
        Self {
            samples: ArcSwapOption::empty(),
            capacity,
            valid_from: AtomicI64::new(0),
            produced_to: AtomicI64::new(0),
            gen: AtomicU64::new(0),
            tail: AtomicU32::new(0),
        }
    }

    fn allocate(&self) {
        if self.samples.load().is_none() {
            self.samples.store(Some(Arc::new(
                (0..self.capacity * 2).map(|_| AtomicU32::new(0)).collect(),
            )));
        }
    }

    pub(crate) fn release(&self) {
        self.restart(0);
        self.samples.store(None);
    }

    pub(crate) fn tail(&self) -> usize {
        self.tail.load(Ordering::Acquire) as usize
    }

    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    #[must_use]
    pub fn valid_from(&self) -> i64 {
        self.valid_from.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn produced_to(&self) -> i64 {
        self.produced_to.load(Ordering::Acquire)
    }

    pub fn truncate(&self, frame: i64) -> bool {
        if frame < self.valid_from() || frame >= self.produced_to() {
            return false;
        }
        self.produced_to.store(frame, Ordering::Release);
        true
    }

    pub fn restart(&self, frame: i64) {
        self.gen.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.valid_from.store(frame, Ordering::Relaxed);
        self.produced_to.store(frame, Ordering::Relaxed);
        self.gen.fetch_add(1, Ordering::Release);
    }

    /// The writer adds interleaved stereo `samples` at frame `at`, which must
    /// be where it got to ([`Self::produced_to`]), and no further than the
    /// ring's length less two buffers past `reader`, the frame the callback is
    /// reading at. Answers how many frames went in.
    pub fn write(&self, at: i64, samples: &[f32], reader: i64) -> usize {
        if at != self.produced_to.load(Ordering::Relaxed) {
            return 0;
        }
        let room = reader + (self.capacity - 2 * SCRATCH_FRAMES) as i64 - at;
        let frames = (samples.len() / 2).min(room.max(0) as usize);
        if frames == 0 {
            return 0;
        }
        // The frames these overwrite leave the ring before they are touched.
        let floor = at + frames as i64 - self.capacity as i64;
        if floor > self.valid_from.load(Ordering::Relaxed) {
            self.valid_from.store(floor, Ordering::Relaxed);
            fence(Ordering::Release);
        }
        if !self.store(at, &samples[..frames * 2]) {
            return 0;
        }
        self.produced_to
            .store(at + frames as i64, Ordering::Release);
        frames
    }

    pub(crate) fn prepend(&self, at: i64, samples: &[f32]) -> bool {
        let frames = samples.len() / 2;
        if frames > self.capacity || at + frames as i64 != self.valid_from() {
            return false;
        }
        let end = at + self.capacity as i64;
        if end < self.produced_to() {
            self.produced_to.store(end, Ordering::Relaxed);
            fence(Ordering::Release);
        }
        if !self.store(at, samples) {
            return false;
        }
        self.valid_from.store(at, Ordering::Release);
        true
    }

    fn store(&self, at: i64, samples: &[f32]) -> bool {
        let mask = self.capacity - 1;
        self.allocate();
        let held = self.samples.load();
        let Some(samples_in_ring) = held.as_ref() else {
            return false;
        };
        for (n, frame) in samples.chunks_exact(2).enumerate() {
            let slot = ((at as usize).wrapping_add(n) & mask) * 2;
            if let Some([l, r]) = samples_in_ring.get(slot..slot + 2) {
                l.store(frame[0].to_bits(), Ordering::Relaxed);
                r.store(frame[1].to_bits(), Ordering::Relaxed);
            }
        }
        true
    }

    /// The reader copies up to `frames` frames from frame `at` into `out`
    /// (interleaved stereo). Answers how many, from `at` on; nought when `at`
    /// is not in the ring or a restart or the writer got in the way.
    pub fn read(&self, at: i64, frames: usize, out: &mut [f32]) -> usize {
        let Some(opened) = self.open(at, frames.min(out.len() / 2)) else {
            return 0;
        };
        if self.copy(at, opened.frames, out) && self.close(&opened, at) {
            opened.frames
        } else {
            0
        }
    }

    fn open(&self, at: i64, frames: usize) -> Option<Opened> {
        let gen = self.gen.load(Ordering::Acquire);
        if gen % 2 == 1 {
            return None;
        }
        let produced = self.produced_to.load(Ordering::Acquire);
        let from = self.valid_from.load(Ordering::Acquire);
        if at < from || at >= produced {
            return None;
        }
        Some(Opened {
            gen,
            frames: frames.min((produced - at) as usize),
        })
    }

    fn copy(&self, at: i64, frames: usize, out: &mut [f32]) -> bool {
        let held = self.samples.load();
        let Some(samples) = held.as_ref() else {
            return false;
        };
        let mask = self.capacity - 1;
        for (n, frame) in out.chunks_exact_mut(2).take(frames).enumerate() {
            let slot = ((at as usize).wrapping_add(n) & mask) * 2;
            if let Some([l, r]) = samples.get(slot..slot + 2) {
                frame[0] = f32::from_bits(l.load(Ordering::Relaxed));
                frame[1] = f32::from_bits(r.load(Ordering::Relaxed));
            }
        }
        true
    }

    fn close(&self, opened: &Opened, at: i64) -> bool {
        fence(Ordering::Acquire);
        self.gen.load(Ordering::Relaxed) == opened.gen
            && self.valid_from.load(Ordering::Relaxed) <= at
            && self.produced_to.load(Ordering::Relaxed) >= at + opened.frames as i64
    }
}

#[derive(Default)]
struct Pull {
    /// The ring of the plan rack it runs, which is how a stream is found
    /// again in the next plan.
    ring: Option<Arc<RackRing>>,
    opened: Option<u64>,
    reopened: bool,
    stream: Option<Box<dyn RackStream>>,
    latency: usize,
    /// Output frames from `out_from`, stereo.
    out: VecDeque<f32>,
    out_from: i64,
    /// Input frames from where the output has got to, stereo: what a block
    /// the stream will not process is heard as.
    dry: VecDeque<f32>,
    /// The mix that works out the node's input, kept so a duck on the way in
    /// carries on from block to block.
    work: Option<Box<MixWork>>,
    input: Vec<f32>,
    output: Vec<f32>,
    sidechains: Vec<RackSidechain>,
}

impl Pull {
    fn produced(&self) -> i64 {
        self.out_from + (self.out.len() / 2) as i64
    }
}

/// Runs a plan's racks itself, as [`MixPlan::mix_block`] asks for their
/// output: an export, and the rack thread working out what to put in the
/// rings. A rack with a delay is fed that far ahead, so its output lands on
/// its own input's frame.
///
/// A request behind what it has kept, or more than a block past what it has
/// made, starts the rack again: run in from far enough back that its tail is
/// there. Offline the stream is opened afresh for it (racks have no reset,
/// and a fresh one is the same every run); live the open stream is run in
/// again, since opening a hosted plugin can take longer than a ring holds. A
/// rack whose identity changes is opened afresh either way.
///
/// Handed a new plan, it finds each rack's stream by the rack's ring, which
/// the builder hands an unchanged rack again ([`Self::adopt`]).
pub struct RackPuller {
    rate: u32,
    pub(crate) looping: Option<Arc<crate::looping::Span>>,
    offline: bool,
    live: bool,
    racks: Vec<Pull>,
    inputs: Vec<Box<[f32]>>,
    seen: u64,
    /// Frames of some clip that were due and not in memory while working out
    /// a rack's input. Only grows.
    pub missed: usize,
}

impl crate::plan::PlanRack {
    pub fn sidechain_buffers(&self, frames: usize) -> Vec<RackSidechain> {
        self.sidechains
            .iter()
            .map(|&(effect, node)| RackSidechain {
                effect,
                node,
                samples: vec![0.0; frames * 2],
            })
            .collect()
    }
}

impl RackPuller {
    #[must_use]
    pub fn new(rate: u32, offline: bool) -> Self {
        Self {
            rate,
            offline,
            live: false,
            looping: None,
            racks: Vec::new(),
            inputs: Vec::new(),
            seen: 0,
            missed: 0,
        }
    }

    pub(crate) fn for_playback(rate: u32) -> Self {
        Self {
            live: true,
            ..Self::new(rate, false)
        }
    }

    /// Take on `plan`, once per plan: each of its racks gets the stream
    /// already running for the same ring. Where the opener's identity is
    /// unchanged the stream is handed the new parameter values
    /// ([`RackOpener::update`]) and carries on; where it changed, the stream
    /// is opened afresh when next asked, from where it is asked. Streams
    /// whose rings are gone are dropped.
    pub fn adopt(&mut self, plan: &MixPlan) {
        if plan.id == self.seen {
            return;
        }
        self.seen = plan.id;
        let mut old: HashMap<_, _> = self
            .racks
            .drain(..)
            .filter_map(|pull| {
                let key = Arc::as_ptr(pull.ring.as_ref()?);
                Some((key, pull))
            })
            .collect();
        self.racks = plan
            .racks
            .iter()
            .map(|rack| {
                let mut pull = old.remove(&Arc::as_ptr(&rack.ring)).unwrap_or_default();
                if pull
                    .sidechains
                    .iter()
                    .map(|tap| (tap.effect, tap.node))
                    .ne(rack.sidechains.iter().copied())
                {
                    pull.sidechains = rack.sidechain_buffers(AUDIO_BLOCK_FRAMES);
                }
                pull.ring = Some(Arc::clone(&rack.ring));
                pull.reopened = false;
                if pull.opened == Some(rack.opener.identity()) {
                    if let Some(stream) = pull.stream.as_mut() {
                        let updated = rack.opener.update(stream.as_mut());
                        if updated && stream.latency() as usize != pull.latency {
                            pull.opened = None;
                        }
                    }
                }
                pull
            })
            .collect();
    }

    /// Rack `rack`'s delay in frames, as its stream reports it; nought
    /// before it is opened.
    #[must_use]
    pub fn latency(&self, rack: usize) -> u32 {
        self.racks
            .get(rack)
            .map_or(0, |p| u32::try_from(p.latency).unwrap_or(u32::MAX))
    }

    pub(crate) fn has_live_controls(&self) -> bool {
        self.racks.iter().any(|pull| {
            pull.stream
                .as_ref()
                .is_some_and(|stream| stream.has_live_controls())
        })
    }

    pub(crate) fn retire_clip(&mut self, r: usize) {
        let Some(pull) = self.racks.get_mut(r).filter(|pull| pull.opened.is_some()) else {
            return;
        };
        let ring = pull.ring.take();
        let sidechains = std::mem::take(&mut pull.sidechains);
        *pull = Pull {
            ring,
            sidechains,
            ..Pull::default()
        };
        if let Some(ring) = &pull.ring {
            ring.release();
        }
    }

    #[must_use]
    pub fn quick(&self, rack: usize) -> bool {
        self.racks
            .get(rack)
            .and_then(|p| p.stream.as_ref())
            .is_some_and(|s| s.quick())
    }

    #[must_use]
    pub fn rewinds(&self, rack: usize) -> bool {
        self.racks.get(rack).is_some_and(|p| {
            p.latency == 0
                && p.stream
                    .as_ref()
                    .is_some_and(|s| s.rewinds() && s.latency() == 0)
        })
    }

    pub fn rewind(&mut self, rack: usize, to: i64) -> bool {
        let Some(pull) = self.racks.get_mut(rack) else {
            return false;
        };
        let (keep, dropped) = (to - pull.out_from, pull.produced() - to);
        let Some(stream) = pull.stream.as_mut() else {
            return false;
        };
        if keep < 0 || dropped <= 0 || pull.latency != 0 {
            return false;
        }
        stream.rewind(dropped as usize);
        pull.out.truncate(keep as usize * 2);
        pull.dry.clear();
        true
    }

    /// Set rack `r` to make output from `start`, with its tail run in and its
    /// delay fed ahead: opened afresh when offline or when it is not open for
    /// its identity.
    fn restart(&mut self, plan: &MixPlan, r: usize, start: i64) {
        let (Some(rack), Some(pull)) = (plan.racks.get(r), self.racks.get_mut(r)) else {
            return;
        };
        let identity = rack.opener.identity();
        if self.offline || pull.opened != Some(identity) {
            pull.stream = if self.live {
                rack.opener.open_live(self.rate)
            } else {
                rack.opener.open(self.rate, self.offline)
            };
            pull.opened = Some(identity);
        }
        let (latency, tail) = pull
            .stream
            .as_ref()
            .map_or((0, 0), |s| (s.latency() as usize, s.tail() as usize));
        let reach = if self.offline {
            start.clamp(0, i64::from(self.rate)) as usize
        } else {
            self.rate as usize / LIVE_RUN_IN
        };
        let preroll = tail.min(reach).div_ceil(AUDIO_BLOCK_FRAMES) * AUDIO_BLOCK_FRAMES;
        pull.latency = latency;
        rack.ring
            .tail
            .store(tail.min(u32::MAX as usize) as u32, Ordering::Release);
        pull.out.clear();
        pull.out_from = start - (preroll + latency) as i64;
        // The input under the first `latency` frames was never fed: silence.
        pull.dry.clear();
        pull.dry.resize(latency * 2, 0.0);
    }

    fn pull_block(&mut self, plan: &MixPlan, r: usize) {
        let (Some(rack), Some(pull)) = (plan.racks.get(r), self.racks.get_mut(r)) else {
            return;
        };
        let node = rack.node;
        let block = AUDIO_BLOCK_FRAMES * 2;
        let produced = pull.produced();
        let at = produced + pull.latency as i64;
        let mut stream = pull.stream.take();
        let mut work = pull.work.take();
        let mut input = std::mem::take(&mut pull.input);
        let mut output = std::mem::take(&mut pull.output);
        let mut sidechains = std::mem::take(&mut pull.sidechains);
        for tap in &mut sidechains {
            tap.samples.fill(0.0);
        }
        input.clear();
        input.resize(block, 0.0);
        output.clear();
        output.resize(block, 0.0);
        let before = (-at).clamp(0, AUDIO_BLOCK_FRAMES as i64) as usize;
        if let Some(rest) = input.get_mut(before * 2..) {
            if !rest.is_empty() {
                let from = (at + before as i64) as usize;
                let looping = self.looping.clone();
                let mut logical = from;
                let mut remaining = rest;
                while !remaining.is_empty() {
                    let (source, available) = looping
                        .as_ref()
                        .map_or((logical, remaining.len() / 2), |span| span.block(logical));
                    let len = remaining.len().min(available * 2);
                    let (output, tail) = remaining.split_at_mut(len);
                    let missed = if let Some(clip) =
                        rack.input_clip.and_then(|clip| plan.clips.get(clip))
                    {
                        crate::block::read_clip(clip, source, output, false)
                    } else {
                        let work = work.get_or_insert_with(|| Box::new(MixWork::new(self.rate)));
                        work.borrow_inputs(plan, &mut self.inputs);
                        let missed = plan.mix_rack_input(
                            source,
                            output,
                            work,
                            &mut LoopRacks {
                                puller: self,
                                offset: logical - source,
                            },
                            (node, &mut sidechains, (before + logical - from) * 2),
                        );
                        work.return_inputs(&mut self.inputs);
                        missed
                    };
                    self.missed += missed;
                    remaining = tail;
                    logical += len / 2;
                }
            }
        }
        let heard = match (&self.looping, usize::try_from(at)) {
            (Some(span), Ok(at)) => span.frame(at) as i64,
            _ => at,
        };
        let processed = stream
            .as_mut()
            .is_some_and(|s| s.process_routed(&input, &sidechains, &mut output, heard));
        let Some(pull) = self.racks.get_mut(r) else {
            return;
        };
        pull.dry.extend(input.iter().copied());
        let dry = pull.dry.drain(..block.min(pull.dry.len()));
        if processed {
            pull.out.extend(output.iter().copied());
        } else {
            pull.out.extend(dry);
        }
        let moved = stream.as_ref().is_some_and(|s| s.wants_reopen());
        if moved && !self.offline && !pull.reopened {
            (pull.opened, pull.reopened) = (None, true);
        }
        pull.stream = stream;
        pull.work = work;
        pull.input = input;
        pull.output = output;
        pull.sidechains = sidechains;
    }
}

struct LoopRacks<'a> {
    puller: &'a mut RackPuller,
    offset: usize,
}

impl RackSource for LoopRacks<'_> {
    fn output(
        &mut self,
        plan: &MixPlan,
        rack: u16,
        start: usize,
        input: &[f32],
        out: &mut [f32],
    ) -> bool {
        self.puller
            .output(plan, rack, start.saturating_add(self.offset), input, out)
    }
}

impl RackSource for RackPuller {
    fn output(
        &mut self,
        plan: &MixPlan,
        rack: u16,
        start: usize,
        _input: &[f32],
        out: &mut [f32],
    ) -> bool {
        self.adopt(plan);
        let r = usize::from(rack);
        let Some(identity) = plan.racks.get(r).map(|p| p.opener.identity()) else {
            out.fill(0.0);
            return false;
        };
        if self.racks.len() <= r {
            self.racks.resize_with(r + 1, Pull::default);
        }
        let start = start as i64;
        let frames = (out.len() / 2) as i64;
        let behind = self.racks.get(r).is_none_or(|p| {
            p.opened != Some(identity)
                || start < p.out_from
                || start > p.produced() + AUDIO_BLOCK_FRAMES as i64
        });
        if behind {
            self.restart(plan, r, start);
        }
        // Keep a second behind the newest ask: a rack downstream with its own
        // delay asks for this one's output that much further on than the mix
        // does, and both are served from the one stream.
        if let Some(pull) = self.racks.get_mut(r) {
            let old = (start - i64::from(self.rate) - pull.out_from).max(0) as usize;
            let old = old.min(pull.out.len() / 2);
            pull.out.drain(..old * 2);
            pull.out_from += old as i64;
        }
        while self
            .racks
            .get(r)
            .is_some_and(|p| p.produced() < start + frames)
        {
            self.pull_block(plan, r);
        }
        let Some(pull) = self.racks.get_mut(r) else {
            return false;
        };
        if behind && self.live {
            let run_in = (start - pull.out_from).max(0) as usize;
            pull.out.drain(..(run_in * 2).min(pull.out.len()));
            pull.out_from = start;
        }
        let skip = ((start - pull.out_from).max(0) as usize) * 2;
        for (o, s) in out.iter_mut().zip(pull.out.iter().skip(skip)) {
            *o = *s;
        }
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::plan::{MixNode, PlacedClip, PlanRack};
    use crate::stream::Source;
    use std::sync::Arc;

    fn level(v: f32, frames: usize) -> Vec<f32> {
        vec![v; frames * 2]
    }

    #[test]
    fn a_restart_mid_read_never_hands_back_another_moment() {
        let ring = RackRing::new(8_000);
        ring.restart(0);
        assert_eq!(ring.write(0, &level(0.1, 1_000), 0), 1_000);

        let opened = ring.open(100, 200).unwrap();
        ring.restart(100);
        assert_eq!(ring.write(100, &level(0.9, 500), 100), 500);
        let mut out = level(0.0, 200);
        ring.copy(100, opened.frames, &mut out);
        assert!(!ring.close(&opened, 100), "the restart is seen");
        assert_eq!(ring.read(100, 200, &mut out), 200);
        assert!(out.iter().all(|v| *v == 0.9));

        let opened = ring.open(150, 100).unwrap();
        let cap = ring.capacity() as i64;
        let mut at = 600;
        while at < 150 + cap + 100 {
            at += ring.write(at, &level(0.5, 1_000), at - 100) as i64;
        }
        ring.copy(150, opened.frames, &mut out);
        assert!(!ring.close(&opened, 150), "the lapped frames are seen");
        assert_eq!(ring.read(150, 100, &mut out), 0);

        let end = ring.produced_to();
        let opened = ring.open(end - 120, 120).unwrap();
        let at = ring.valid_from() - 240;
        assert!(ring.prepend(at, &level(0.25, 240)));
        assert!(!ring.close(&opened, end - 120));
        assert_eq!(ring.read(at, 200, &mut out), 200);
        assert!(out.iter().all(|v| *v == 0.25));
    }

    #[test]
    fn a_ring_reads_back_exactly_across_the_wrap() {
        let ring = RackRing::new(8_000);
        ring.restart(-37);
        let frames = 3 * ring.capacity() + 501;
        let wave: Vec<f32> = (0..frames * 2).map(|n| n as f32 * 1e-4).collect();
        let (mut written, mut read) = (0usize, 0usize);
        let mut out = vec![0.0f32; 700 * 2];
        while read < frames {
            let at = written as i64 - 37;
            let chunk = &wave[written * 2..(written + 333).min(frames) * 2];
            written += ring.write(at, chunk, read as i64 - 37);
            let n = ring.read(read as i64 - 37, 700, &mut out);
            assert_eq!(&out[..n * 2], &wave[read * 2..(read + n) * 2]);
            read += n;
        }
    }

    struct Delay {
        latency: u32,
        line: VecDeque<f32>,
    }

    impl RackStream for Delay {
        fn latency(&self) -> u32 {
            self.latency
        }
        fn tail(&self) -> u32 {
            0
        }
        fn process(&mut self, input: &[f32], output: &mut [f32], _at: i64) -> bool {
            self.line.extend(input.iter().copied());
            for o in output.iter_mut() {
                *o = self.line.pop_front().unwrap_or(0.0);
            }
            true
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    struct Opens(u32);

    impl RackOpener for Opens {
        fn identity(&self) -> u64 {
            u64::from(self.0)
        }
        fn open(&self, _rate: u32, _offline: bool) -> Option<Box<dyn RackStream>> {
            Some(Box::new(Delay {
                latency: self.0,
                line: std::iter::repeat_n(0.0, self.0 as usize * 2).collect(),
            }))
        }
    }

    struct KeyGain;

    impl RackStream for KeyGain {
        fn latency(&self) -> u32 {
            0
        }
        fn tail(&self) -> u32 {
            0
        }
        fn process(&mut self, input: &[f32], output: &mut [f32], _: i64) -> bool {
            output.copy_from_slice(input);
            true
        }
        fn process_routed(
            &mut self,
            input: &[f32],
            sidechains: &[RackSidechain],
            output: &mut [f32],
            _: i64,
        ) -> bool {
            let Some(key) = sidechains.iter().find(|tap| tap.effect == 6) else {
                return false;
            };
            for ((out, main), key) in output.iter_mut().zip(input).zip(&key.samples) {
                *out = *main * (1.0 - *key);
            }
            true
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    impl RackOpener for KeyGain {
        fn identity(&self) -> u64 {
            6
        }
        fn open(&self, _: u32, _: bool) -> Option<Box<dyn RackStream>> {
            Some(Box::new(Self))
        }
    }

    #[test]
    fn a_bus_can_key_a_mono_strip_without_losing_its_own_output() {
        let rate = 48_000;
        let clip = |node, left, right| PlacedClip {
            source: Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
                rate,
                samples: [left, right].repeat(AUDIO_BLOCK_FRAMES),
            })),
            start_frame: 0,
            src_start: 0,
            len: AUDIO_BLOCK_FRAMES,
            gain: [1.0; 2],
            envelope: None,
            node,
            silent: false,
        };
        let plan = MixPlan {
            clips: vec![clip(0, 0.1, 0.1), clip(2, 0.24, 0.16)],
            nodes: vec![
                MixNode {
                    out: Some(1),
                    ..MixNode::default()
                },
                MixNode {
                    fader: crate::plan::Fader::constant([0.5; 2]),
                    ..MixNode::default()
                },
                MixNode {
                    mono: true,
                    rack: Some(0),
                    ..MixNode::default()
                },
            ],
            racks: vec![PlanRack {
                node: 2,
                input_clip: None,
                sidechains: vec![(6, 1)],
                opener: Arc::new(KeyGain),
                ring: Arc::new(RackRing::new(rate)),
            }],
            total_frames: AUDIO_BLOCK_FRAMES,
            ..MixPlan::default()
        }
        .finish()
        .unwrap();
        let mut work = MixWork::new(rate);
        work.set_limiter(false);
        let mut out = vec![0.0; AUDIO_BLOCK_FRAMES * 2];
        let mut racks = RackPuller::new(rate, true);
        plan.mix_block(0, &mut out, &mut work, &mut racks, None, None);
        assert!(out.iter().all(|sample| (*sample - 0.24).abs() < 1e-6));

        work.sidechain_monitor = Some(crate::block::ListenSidechain {
            effect: 6,
            mono: true,
        });
        plan.mix_block(0, &mut out, &mut work, &mut racks, None, None);
        assert!(out.iter().all(|sample| (*sample - 0.05).abs() < 1e-6));

        work.sidechain_monitor = None;
        plan.mix_block(0, &mut out, &mut work, &mut racks, None, None);
        assert!(out.iter().all(|sample| (*sample - 0.24).abs() < 1e-6));
    }

    struct Told;

    impl RackStream for Told {
        fn latency(&self) -> u32 {
            0
        }
        fn tail(&self) -> u32 {
            0
        }
        fn process(&mut self, _input: &[f32], output: &mut [f32], at: i64) -> bool {
            output.fill(at as f32);
            true
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    impl RackOpener for Told {
        fn identity(&self) -> u64 {
            1
        }
        fn open(&self, _rate: u32, _offline: bool) -> Option<Box<dyn RackStream>> {
            Some(Box::new(Told))
        }
    }

    struct Changes(Arc<AtomicU32>);

    impl RackOpener for Changes {
        fn identity(&self) -> u64 {
            1
        }
        fn open(&self, rate: u32, offline: bool) -> Option<Box<dyn RackStream>> {
            let now = self.0.load(Ordering::Relaxed);
            let line = Opens(now).open(rate, offline)?;
            Some(Box::new(Changing(line, now, Arc::clone(&self.0))))
        }
        fn update(&self, _stream: &mut dyn RackStream) -> bool {
            true
        }
    }

    struct Changing(Box<dyn RackStream>, u32, Arc<AtomicU32>);

    impl RackStream for Changing {
        fn latency(&self) -> u32 {
            self.1
        }
        fn tail(&self) -> u32 {
            0
        }
        fn process(&mut self, input: &[f32], output: &mut [f32], at: i64) -> bool {
            self.0.process(input, output, at)
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
        fn wants_reopen(&self) -> bool {
            self.2.load(Ordering::Relaxed) != self.1
        }
    }

    #[test]
    fn a_rack_whose_delay_changes_is_opened_again() {
        let delay = Arc::new(AtomicU32::new(0));
        let plan = MixPlan {
            nodes: vec![MixNode {
                rack: Some(0),
                ..MixNode::default()
            }],
            total_frames: 48_000,
            racks: vec![PlanRack {
                input_clip: None,
                sidechains: Vec::new(),
                node: 0,
                opener: Arc::new(Changes(Arc::clone(&delay))),
                ring: Arc::new(RackRing::new(48_000)),
            }],
            ..MixPlan::default()
        }
        .finish()
        .unwrap();
        let mut puller = RackPuller::new(48_000, false);
        let mut out = vec![0.0; AUDIO_BLOCK_FRAMES * 2];
        assert!(puller.output(&plan, 0, 0, &[], &mut out));
        delay.store(300, Ordering::Relaxed);
        for n in 1..4 {
            assert!(puller.output(&plan, 0, n * AUDIO_BLOCK_FRAMES, &[], &mut out));
        }
        assert_eq!(puller.latency(0), 300);
    }

    #[test]
    fn a_looped_rack_is_told_the_moment_that_is_heard() {
        let plan = MixPlan {
            nodes: vec![MixNode {
                rack: Some(0),
                ..MixNode::default()
            }],
            total_frames: 5_000,
            racks: vec![PlanRack {
                input_clip: None,
                sidechains: Vec::new(),
                node: 0,
                opener: Arc::new(Told),
                ring: Arc::new(RackRing::new(48_000)),
            }],
            ..MixPlan::default()
        }
        .finish()
        .unwrap();
        let mut puller = RackPuller::new(48_000, false);
        puller.looping = Some(Arc::new(crate::looping::Span {
            first: 1_000,
            end: 2_000,
        }));
        let mut out = vec![0.0; 6_000 * 2];
        assert!(puller.output(&plan, 0, 1_000, &[], &mut out));
        assert!(out.iter().all(|at| (1_000.0..2_000.0).contains(at)));
    }

    #[test]
    fn racks_with_latency_come_out_on_their_own_frame() {
        let rate = 48_000;
        let mut impulse = vec![0.0f32; 4_000 * 2];
        impulse[0] = 0.5;
        impulse[1] = 0.5;
        let clip = PlacedClip {
            source: Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
                rate,
                samples: impulse,
            })),
            start_frame: 1_000,
            src_start: 0,
            len: 4_000,
            gain: [1.0, 1.0],
            envelope: None,
            node: 0,
            silent: false,
        };
        let rack = |node: u16, latency: u32| PlanRack {
            input_clip: None,
            sidechains: Vec::new(),
            node,
            opener: Arc::new(Opens(latency)),
            ring: Arc::new(RackRing::new(rate)),
        };
        let one = MixPlan {
            clips: vec![clip.clone()],
            nodes: vec![MixNode {
                rack: Some(0),
                ..MixNode::default()
            }],
            total_frames: 5_000,
            racks: vec![rack(0, 300)],
            ..MixPlan::default()
        };
        let two = MixPlan {
            clips: vec![clip],
            nodes: vec![
                MixNode {
                    rack: Some(0),
                    out: Some(1),
                    ..MixNode::default()
                },
                MixNode {
                    rack: Some(1),
                    ..MixNode::default()
                },
            ],
            total_frames: 5_000,
            racks: vec![rack(0, 300), rack(1, 700)],
            ..MixPlan::default()
        };
        for plan in [one, two] {
            let plan = plan.finish().unwrap();
            let mut work = MixWork::new(rate);
            let mut puller = RackPuller::new(rate, true);
            let mut out = vec![0.0f32; 3_000 * 2];
            for (n, chunk) in out.chunks_mut(480 * 2).enumerate() {
                plan.mix_block(n * 480, chunk, &mut work, &mut puller, None, None);
            }
            let at = 1_000 + work.latency() as usize;
            for (f, s) in out.chunks_exact(2).enumerate() {
                let want = if f == at { 0.5 } else { 0.0 };
                assert!(
                    (s[0] - want).abs() < 1e-6,
                    "{} racks, frame {f}: {}",
                    plan.racks.len(),
                    s[0]
                );
            }
            let mut looped = RackPuller::new(rate, false);
            looped.looping = Some(Arc::new(crate::looping::Span {
                first: 1_000,
                end: 2_000,
            }));
            let mut out = vec![0.0; 2_000 * 2];
            let last = (plan.racks.len() - 1) as u16;
            assert!(looped.output(&plan, last, 1_800, &[], &mut out));
            for (f, sample) in out.chunks_exact(2).enumerate() {
                let want = if f == 200 || f == 1_200 { 0.5 } else { 0.0 };
                assert!((sample[0] - want).abs() < 1e-6, "looped rack frame {f}");
            }
        }
    }
}

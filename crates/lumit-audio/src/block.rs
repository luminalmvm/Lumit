//! The mix itself, a block at a time: clips into their nodes, nodes through
//! their racks, ducks, sends and faders into later nodes, and the master
//! through its fader and the limiter (docs/09-AUDIO.md).
//!
//! The audio callback, the rack thread and an export all mix through
//! [`MixPlan::mix_block`], each with a [`MixWork`] of its own: the buffers and
//! the state that runs on from one block to the next. Everything is made when
//! the `MixWork` is, so on the callback a block allocates nothing, takes no
//! lock and never waits: a clip whose sound is not in memory is silence and
//! counted, and a rack's output comes from wherever the caller's
//! [`RackSource`] says.

use crate::duck::{self, Follower};
use crate::limiter::Limiter;
use crate::live::{LiveFader, FOLLOW, HOLD, TRIM};
pub(crate) mod buffers;
use crate::meter::MeterAccs;
use crate::plan::{Fader, MixPlan, PlacedClip, NONE};
use crate::rack::AUDIO_BLOCK_FRAMES;
use buffers::Buffers;

pub const SCRATCH_FRAMES: usize = 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ListenSidechain {
    pub effect: u128,
    pub mono: bool,
}

/// A master limiter reduction past this (0.1 dB) lights the master's clip
/// lamp.
const LAMP_GAIN: f32 = 0.988_553_1;

pub trait RackSource {
    fn needs_clip_input(&self) -> bool {
        false
    }
    /// Rack `rack`'s output for the frames from `start` into `out`, given the
    /// node's `input` for the same frames (interleaved stereo, both). False
    /// when there is none, and the node is silent.
    fn output(
        &mut self,
        plan: &MixPlan,
        rack: u16,
        start: usize,
        input: &[f32],
        out: &mut [f32],
    ) -> bool;
}

/// The callback's racks: what the rack thread has put in each node's ring.
/// Frames not there yet are silence, and counted.
#[derive(Debug, Default)]
pub struct RingSource {
    /// Frames of rack output that were due and not in the ring. Only grows.
    pub missed: usize,
    /// Frames silent by design: the ring was started again ahead of them
    /// after a seek, or has not yet been started where they are, so the
    /// rack is running in rather than falling behind. Only grows.
    pub waiting: usize,
}

impl RackSource for RingSource {
    fn output(
        &mut self,
        plan: &MixPlan,
        rack: u16,
        start: usize,
        _input: &[f32],
        out: &mut [f32],
    ) -> bool {
        let frames = out.len() / 2;
        let ring = plan.racks.get(usize::from(rack)).map(|r| &r.ring);
        let at = start as i64;
        let got = ring.map_or(0, |ring| ring.read(at, frames, out));
        if let Some(rest) = out.get_mut(got * 2..) {
            rest.fill(0.0);
        }
        let running_in = ring.is_some_and(|ring| {
            at < ring.valid_from() || at > ring.produced_to() + AUDIO_BLOCK_FRAMES as i64
        });
        if running_in {
            self.waiting += frames - got;
        } else {
            self.missed += frames - got;
        }
        got > 0
    }
}

/// The scrub's racks: none. Each racked node is heard as it goes in.
#[derive(Debug, Default)]
pub struct DrySource;

impl RackSource for DrySource {
    fn needs_clip_input(&self) -> bool {
        true
    }

    fn output(
        &mut self,
        _plan: &MixPlan,
        _rack: u16,
        _start: usize,
        input: &[f32],
        out: &mut [f32],
    ) -> bool {
        out.copy_from_slice(input);
        true
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Glide {
    /// Held last block, at `last`, as a trim or not: a new held value of the
    /// same kind ramps from there.
    holding: bool,
    trim: bool,
    last: [f32; 2],
    /// Gliding back to the keys: the release it began at, and how far in.
    gliding: bool,
    epoch: u32,
    done: u32,
}

#[derive(Clone, Copy, Debug, Default)]
struct NodeState {
    duck: Follower,
    glide: Glide,
}

/// One mix's buffers and running state. The callback owns one, and so do the
/// rack thread and an export; none may be shared, since each block carries
/// on from the one before.
pub struct MixWork {
    inputs: Vec<Option<Vec<f32>>>,
    pub(crate) sidechain_monitor: Option<ListenSidechain>,
    buffers: Buffers,
    input: Box<[f32]>,
    gains: Box<[f32]>,
    master: Glide,
    /// Whether this mix is the one heard, the callback's, and so the only one
    /// that may end a glide in the plan's [`crate::live::LiveBank`]. The rack
    /// thread and the peaks run ahead of it and would cut it short.
    owns_live: bool,
    limiter: Limiter,
    limit: bool,
    seen: u64,
    rate: u32,
    /// What the jog reads the mix into before it is played at its speed
    /// ([`crate::jog`]): a chunk's worth at four times speed.
    jog: Box<[f32]>,
}

pub struct MixHistory {
    limiter: Limiter,
    duck: Vec<Follower>,
    pending: Vec<(usize, Vec<f32>)>,
}

impl MixWork {
    pub fn history(&self, plan: &MixPlan) -> MixHistory {
        MixHistory {
            limiter: self.limiter.clone(),
            duck: self
                .buffers
                .nodes
                .iter()
                .take(plan.nodes.len())
                .map(|n| n.duck)
                .collect(),
            pending: self
                .inputs
                .iter()
                .enumerate()
                .filter_map(|(i, input)| input.as_ref().map(|samples| (i, samples.clone())))
                .collect(),
        }
    }

    pub fn resume(&mut self, plan: &MixPlan, history: MixHistory) {
        self.prepare(plan);
        self.seen = plan.id;
        self.limiter = history.limiter;
        for (node, duck) in self.buffers.nodes.iter_mut().zip(history.duck) {
            node.duck = duck;
        }
        for (i, samples) in history.pending {
            if let Some(Some(input)) = self.inputs.get_mut(i) {
                input.clear();
                input.extend(samples);
            }
        }
    }
}

impl MixWork {
    pub fn observe_input(&mut self, node: u16, frames: usize) {
        let i = usize::from(node);
        if node == NONE {
            return;
        }
        if self.inputs.len() <= i {
            self.inputs.resize_with(i + 1, || None);
        }
        self.inputs[i] = Some(Vec::with_capacity(frames.saturating_mul(2)));
    }

    pub fn observed_input(&mut self, node: u16) -> Option<&mut Vec<f32>> {
        self.inputs.get_mut(usize::from(node))?.as_mut()
    }

    /// A mix's buffers for sound at `rate`, made here and never again.
    #[must_use]
    pub fn new(rate: u32) -> Self {
        Self {
            sidechain_monitor: None,
            inputs: Vec::new(),
            buffers: Buffers::default(),
            input: vec![0.0; SCRATCH_FRAMES * 2].into_boxed_slice(),
            gains: vec![0.0; SCRATCH_FRAMES * 2].into_boxed_slice(),
            master: Glide::default(),
            owns_live: false,
            limiter: Limiter::new(rate),
            limit: true,
            seen: 0,
            rate,
            jog: vec![0.0; crate::jog::JOG_FRAMES * 2].into_boxed_slice(),
        }
    }

    /// The same mix as the one heard: it ends the glides it finishes
    /// ([`Self::owns_live`]).
    #[must_use]
    pub(crate) fn owning_live(mut self) -> Self {
        self.owns_live = true;
        self.with_scratch()
    }

    #[must_use]
    pub(crate) fn with_scratch(mut self) -> Self {
        self.buffers.allocate(self.buffers.nodes.len());
        self
    }

    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub(crate) fn copy_state_from(&mut self, from: &MixWork) {
        for (a, b) in self.buffers.nodes.iter_mut().zip(from.buffers.nodes.iter()) {
            *a = *b;
        }
        for (a, b) in self.buffers.sends.iter_mut().zip(from.buffers.sends.iter()) {
            *a = *b;
        }
        self.sidechain_monitor = from.sidechain_monitor;
        self.master = from.master;
        self.limiter.copy_from(&from.limiter);
        self.limit = from.limit;
        self.seen = from.seen;
    }

    /// Lend the jog's buffer out, so the mix can run while the jog holds it.
    /// Hand it back with [`Self::return_jog`]. Allocates nothing.
    pub(crate) fn lend_jog(&mut self) -> Box<[f32]> {
        std::mem::take(&mut self.jog)
    }

    pub(crate) fn return_jog(&mut self, jog: Box<[f32]>) {
        self.jog = jog;
    }

    /// How many frames late the master is: the limiter's look ahead while it
    /// is on, else nought.
    #[must_use]
    pub fn latency(&self) -> u32 {
        if self.limit {
            self.limiter.latency()
        } else {
            0
        }
    }

    /// Put the master through the limiter (the default) or, off, through a
    /// plain clamp at the ceiling with no delay: what a mix read out of order
    /// (a scrub, slowed playback) needs, since the limiter looks ahead.
    pub fn set_limiter(&mut self, on: bool) {
        self.limit = on;
    }

    pub fn preroll(&self, plan: &MixPlan) -> Option<usize> {
        if !plan.racks.is_empty() || plan.nodes.iter().any(|node| node.duck.is_some()) {
            return None;
        }
        Some(if self.limit {
            self.limiter.preroll()
        } else {
            0
        })
    }

    pub fn released(&self) -> bool {
        !self.limit || self.limiter.released()
    }

    /// Take on `plan`: when it is not the plan of the last block, each node's
    /// state moves to where [`MixPlan::carry`] says the node now is, and each
    /// send's to where the plan's bank says it was seeded from.
    fn adopt(&mut self, plan: &MixPlan) {
        if plan.id == self.seen {
            return;
        }
        if !self.owns_live {
            self.prepare(plan);
        }
        for (n, state) in self
            .buffers
            .spare
            .iter_mut()
            .take(plan.nodes.len())
            .enumerate()
        {
            *state = plan
                .carry
                .get(n)
                .filter(|&&o| o != NONE)
                .and_then(|&o| self.buffers.nodes.get(usize::from(o)))
                .copied()
                .unwrap_or_default();
        }
        std::mem::swap(&mut self.buffers.nodes, &mut self.buffers.spare);
        for (s, glide) in self
            .buffers
            .spare_sends
            .iter_mut()
            .take(plan.live.send_count())
            .enumerate()
        {
            *glide = plan
                .live
                .send_carried(s)
                .and_then(|o| self.buffers.sends.get(usize::from(o)))
                .copied()
                .unwrap_or_default();
        }
        std::mem::swap(&mut self.buffers.sends, &mut self.buffers.spare_sends);
        self.seen = plan.id;
    }
}

/// `fader`'s gain for each of the frames `gains` holds (stereo), from
/// timeline frame `start`: its override where one is held or gliding (times
/// its keys for a trim), else its keys or constant. Only the mix that `owns`
/// the bank ends a glide there; any other holds at its end until it does.
fn fill_gains(
    fader: &Fader,
    live: Option<&LiveFader>,
    glide: &mut Glide,
    owns: bool,
    start: usize,
    gains: &mut [f32],
) {
    let frames = gains.len() / 2;
    let mode = live.map_or(FOLLOW, LiveFader::mode);
    let Some(live) = live.filter(|_| mode != FOLLOW) else {
        glide.holding = false;
        glide.gliding = false;
        for (k, g) in gains.chunks_exact_mut(2).enumerate() {
            g.copy_from_slice(&fader.at(start + k));
        }
        return;
    };
    let held = live.gains();
    if mode == HOLD || mode == TRIM {
        let trim = mode == TRIM;
        // A move while held ramps across the block rather than stepping.
        let from = if glide.holding && glide.trim == trim {
            glide.last
        } else {
            held
        };
        for (k, g) in gains.chunks_exact_mut(2).enumerate() {
            let t = (k + 1) as f32 / frames as f32;
            g[0] = from[0] + (held[0] - from[0]) * t;
            g[1] = from[1] + (held[1] - from[1]) * t;
            if trim {
                let keys = fader.at(start + k);
                g[0] *= keys[0];
                g[1] *= keys[1];
            }
        }
        glide.holding = true;
        glide.trim = trim;
        glide.gliding = false;
        glide.last = held;
        return;
    }
    let times = live.trims();
    let epoch = live.epoch();
    if !glide.gliding || glide.epoch != epoch {
        glide.gliding = true;
        glide.epoch = epoch;
        glide.done = 0;
    }
    glide.holding = false;
    let length = live.glide_frames().max(1);
    for (k, g) in gains.chunks_exact_mut(2).enumerate() {
        let t = ((glide.done as usize + k) as f32 / length as f32).min(1.0);
        let keys = fader.at(start + k);
        // From what was heard: the held gains, or the trimmed keys.
        let from = if times {
            [held[0] * keys[0], held[1] * keys[1]]
        } else {
            held
        };
        g[0] = from[0] + (keys[0] - from[0]) * t;
        g[1] = from[1] + (keys[1] - from[1]) * t;
    }
    glide.done = glide.done.saturating_add(frames as u32);
    if glide.done >= length && owns {
        live.finish_glide(epoch);
        glide.gliding = false;
    }
}

/// Add `clip`'s part of the frames from `start` into `dst` (stereo), through
/// its gain. Answers how many of its frames were due and not in memory.
pub(crate) fn read_clip(clip: &PlacedClip, start: usize, dst: &mut [f32], gain: bool) -> usize {
    let frames = dst.len() / 2;
    let Some((at, first, count)) = MixPlan::sounding(clip, start, start + frames) else {
        return 0;
    };
    clip.source
        .read_runs(clip.src_start + first, count, |into, run| {
            let Some(d) = dst.get_mut((at + into) * 2..) else {
                return;
            };
            for (k, (s, o)) in run.chunks_exact(2).zip(d.chunks_exact_mut(2)).enumerate() {
                let g = if gain {
                    clip_gain(clip, first + into + k)
                } else {
                    [1.0; 2]
                };
                o[0] += s[0] * g[0];
                o[1] += s[1] * g[1];
            }
        })
}

fn clip_gain(clip: &PlacedClip, frame: usize) -> [f32; 2] {
    clip.envelope
        .as_ref()
        .map_or(clip.gain, |envelope| envelope.gain_at(frame))
}

#[allow(clippy::too_many_arguments)]
fn add_racked_clip(
    plan: &MixPlan,
    clip: &PlacedClip,
    rack: u16,
    start: usize,
    dst: &mut [f32],
    input: &mut [f32],
    wet: &mut [f32],
    racks: &mut dyn RackSource,
) -> usize {
    let tail = plan.racks[usize::from(rack)].ring.tail();
    let len = clip.len.saturating_add(tail);
    let Some((at, first, count)) =
        MixPlan::sounding_span(clip.start_frame, len, start, start + dst.len() / 2)
    else {
        return 0;
    };
    let input = &mut input[..count * 2];
    let wet = &mut wet[..count * 2];
    input.fill(0.0);
    let missed = if racks.needs_clip_input() {
        read_clip(clip, start + at, input, false)
    } else {
        0
    };
    racks.output(plan, rack, start + at, input, wet);
    for (n, (sum, samples)) in dst[at * 2..]
        .chunks_exact_mut(2)
        .zip(wet.chunks_exact(2))
        .enumerate()
    {
        let gain = clip_gain(clip, first + n);
        sum[0] += samples[0] * gain[0];
        sum[1] += samples[1] * gain[1];
    }
    missed
}

fn fold_to_mono(samples: &mut [f32]) {
    for pair in samples.chunks_exact_mut(2) {
        let mono = pair[0] * 0.5 + pair[1] * 0.5;
        pair.fill(mono);
    }
}

impl MixPlan {
    /// **The mix.** The frames from timeline frame `start` into `out`
    /// (interleaved stereo, overwritten), through every node and the master,
    /// with each node's level metered into its slot and the master's into
    /// [`meter::MASTER`] when `acc` is given. Answers how many frames of some
    /// clip were due and not in memory, which were mixed as silence.
    ///
    /// With `stop_at` set to a node, only that node and what feeds it are
    /// mixed, and `out` is the node's input (its sum before its rack): what a
    /// rack is fed.
    ///
    /// Allocation-free and lock-free. With the limiter on (see
    /// [`MixWork::set_limiter`]) the master is [`MixWork::latency`] frames
    /// late.
    // ponytail: every clip is tested per call, which is 2,000 compares a
    // buffer for a long cut and nothing beside the mixing. An index of clips
    // by start is the upgrade if a plan ever holds hundreds of thousands.
    pub fn mix_block(
        &self,
        start: usize,
        out: &mut [f32],
        work: &mut MixWork,
        racks: &mut dyn RackSource,
        mut acc: Option<&mut MeterAccs>,
        stop_at: Option<u16>,
    ) -> usize {
        work.adopt(self);
        let mut missed = 0;
        let mut at = start;
        for chunk in out.chunks_mut(SCRATCH_FRAMES * 2) {
            missed += self.mix_chunk(
                at,
                chunk,
                work,
                racks,
                acc.as_deref_mut(),
                (stop_at, &mut [], 0),
            );
            at += chunk.len() / 2;
        }
        missed
    }

    pub fn mix_rack_input(
        &self,
        start: usize,
        out: &mut [f32],
        work: &mut MixWork,
        racks: &mut dyn RackSource,
        tap: (u16, &mut [crate::rack::RackSidechain], usize),
    ) -> usize {
        let (node, sidechains, offset) = tap;
        work.adopt(self);
        let mut missed = 0;
        for (index, chunk) in out.chunks_mut(SCRATCH_FRAMES * 2).enumerate() {
            let at = index * SCRATCH_FRAMES;
            missed += self.mix_chunk(
                start + at,
                chunk,
                work,
                racks,
                None,
                (Some(node), sidechains, offset + at * 2),
            );
        }
        missed
    }

    fn mix_chunk(
        &self,
        start: usize,
        out: &mut [f32],
        work: &mut MixWork,
        racks: &mut dyn RackSource,
        mut acc: Option<&mut MeterAccs>,
        tap: (Option<u16>, &mut [crate::rack::RackSidechain], usize),
    ) -> usize {
        let (stop_at, sidechains, offset) = tap;
        out.fill(0.0);
        let len = (out.len() / 2) * 2;
        let out = &mut out[..len];
        let count = self.nodes.len();
        let stride = SCRATCH_FRAMES * 2;
        let MixWork {
            buffers:
                Buffers {
                    scratch,
                    play,
                    nodes: states,
                    sends: send_glides,
                    ..
                },
            input,
            gains,
            master: master_glide,
            limiter,
            limit,
            owns_live,
            sidechain_monitor,
            ..
        } = work;
        let owns = *owns_live;
        let gains = &mut gains[..len];

        play[..count].fill(stop_at.is_none());
        if let Some(stop) = stop_at.map(usize::from).filter(|&s| s < count) {
            play[stop] = true;
            let needs = self.nodes[stop]
                .rack
                .and_then(|r| self.ancestors.get(usize::from(r)));
            match needs {
                Some(list) => {
                    for &a in list {
                        if let Some(p) = play.get_mut(usize::from(a)) {
                            *p = true;
                        }
                    }
                }
                None => play[..stop].fill(true),
            }
        }
        for (n, own) in scratch.chunks_exact_mut(stride).take(count).enumerate() {
            if play[n] {
                own[..len].fill(0.0);
            }
        }

        let mut missed = 0;
        for (index, clip) in self.clips_in(start, start.saturating_add(len / 2), true) {
            let dst = if clip.node == NONE {
                if stop_at.is_some() {
                    continue;
                }
                &mut *out
            } else {
                let n = usize::from(clip.node);
                if n >= count || !play[n] {
                    continue;
                }
                &mut scratch[n * stride..n * stride + len]
            };
            missed += if let Some(rack) = self.clip_racks.get(index).copied().flatten() {
                add_racked_clip(self, clip, rack, start, dst, input, gains, racks)
            } else {
                read_clip(clip, start, dst, true)
            };
        }

        for (i, node) in self.nodes.iter().enumerate().take(count) {
            if !play[i] {
                continue;
            }
            let (before, rest) = scratch.split_at_mut(i * stride);
            let (own, after) = rest.split_at_mut(stride);
            let own = &mut own[..len];
            if node.mono {
                fold_to_mono(own);
            }
            if stop_at.is_none() {
                if let Some(Some(input)) = work.inputs.get_mut(i) {
                    if input.capacity().saturating_sub(input.len()) >= own.len() {
                        input.extend_from_slice(own);
                    }
                }
            }
            if stop_at.map(usize::from) == Some(i) {
                out.copy_from_slice(own);
                return missed;
            }
            if let Some(r) = node.rack {
                let input = &mut input[..len];
                input.copy_from_slice(own);
                if !racks.output(self, r, start, input, own) {
                    own.fill(0.0);
                }
                if node.mono {
                    fold_to_mono(own);
                }
            }
            let mut lowest = 1.0f32;
            if let Some(d) = &node.duck {
                let k = usize::from(d.key);
                if k < i && play[k] {
                    let key = &before[k * stride..k * stride + len];
                    lowest = duck::apply(d, &mut states[i].duck, key, own);
                }
            }
            let mut send = |pre: bool, own: &[f32], after: &mut [f32], gains: &mut [f32]| {
                for s in node.sends.iter().filter(|s| s.pre == pre && s.on) {
                    let to = usize::from(s.to);
                    if to <= i || to >= count || !play[to] {
                        continue;
                    }
                    let live = s.level.live.and_then(|l| self.live.send(usize::from(l)));
                    let mut spare = Glide::default();
                    let glide = s
                        .level
                        .live
                        .and_then(|l| send_glides.get_mut(usize::from(l)))
                        .unwrap_or(&mut spare);
                    fill_gains(&s.level, live, glide, owns, start, gains);
                    let at = (to - i - 1) * stride;
                    let dst = &mut after[at..at + len];
                    for ((d, v), g) in dst.iter_mut().zip(own.iter()).zip(gains.iter()) {
                        *d += v * g;
                    }
                }
            };
            send(true, own, after, gains);
            let live = node
                .fader
                .live
                .and_then(|l| self.live.fader(usize::from(l)));
            fill_gains(&node.fader, live, &mut states[i].glide, owns, start, gains);
            for (v, g) in own.iter_mut().zip(gains.iter()) {
                *v *= g;
            }
            if stop_at.is_some() {
                for tap in sidechains
                    .iter_mut()
                    .filter(|tap| usize::from(tap.node) == i)
                {
                    if let Some(samples) = tap.samples.get_mut(offset..offset + len) {
                        samples.copy_from_slice(own);
                    }
                }
            }
            if let Some(slot) = acc.as_deref_mut().and_then(|a| a.get_mut(i)) {
                for f in own.chunks_exact(2) {
                    slot.add(f[0], f[1], 1.0);
                }
                slot.reduce(lowest);
            }
            send(false, own, after, gains);
            if node.out_on {
                let dst = match node.out.map(usize::from) {
                    None if stop_at.is_none() => Some(&mut *out),
                    Some(o) if o > i && o < count && play[o] => {
                        let at = (o - i - 1) * stride;
                        Some(&mut after[at..at + len])
                    }
                    _ => None,
                };
                if let Some(dst) = dst {
                    for (d, v) in dst.iter_mut().zip(own.iter()) {
                        *d += v;
                    }
                }
            }
        }
        if stop_at.is_some() {
            return missed;
        }

        if let Some(listen) = sidechain_monitor {
            let key = self
                .racks
                .iter()
                .flat_map(|rack| &rack.sidechains)
                .find_map(|&(effect, key)| (effect == listen.effect).then_some(usize::from(key)))
                .filter(|&key| key < count)
                .and_then(|key| scratch.get(key * stride..key * stride + len));
            if let Some(samples) = key {
                out.copy_from_slice(samples);
                if listen.mono {
                    fold_to_mono(out);
                }
            } else {
                out.fill(0.0);
            }
        }
        let live = self
            .master
            .live
            .and_then(|l| self.live.fader(usize::from(l)));
        fill_gains(&self.master, live, master_glide, owns, start, gains);
        for (v, g) in out.iter_mut().zip(gains.iter()) {
            *v *= g;
        }
        let ceiling = self.ceiling;
        let (lowest, clamped) = if *limit {
            (limiter.process(ceiling, out), false)
        } else {
            let mut clamped = false;
            for v in out.iter_mut() {
                clamped |= v.abs() > ceiling;
                *v = v.clamp(-ceiling, ceiling);
            }
            (1.0, clamped)
        };
        if let Some(slot) = acc.and_then(|a| a.get_mut(count)) {
            for f in out.chunks_exact(2) {
                slot.add(f[0], f[1], f32::INFINITY);
            }
            slot.reduce(lowest);
            if clamped || lowest < LAMP_GAIN {
                slot.clip();
            }
        }
        missed
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

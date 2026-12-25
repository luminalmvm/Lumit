//! The rack thread (`lumit-audio-racks`): keeps each racked node's ring
//! filled ahead of the playhead, so the callback finds the rack's output
//! waiting for it (docs/09-AUDIO.md).
//!
//! It runs beside the filling thread at normal priority, and may allocate
//! and wait; the callback never waits for it. A rack that cannot keep up is
//! heard as silence on its node, counted as starved frames, never as a late
//! callback. On the page, which has one thread, the same step runs a few
//! times a turn.
//!
//! Each step it takes the current plan, matches its racks to the streams it
//! already runs (by ring, through [`RackPuller::adopt`]), and tops each ring
//! up a block toward its target: [`RACK_AHEAD_MS`] past the playhead, and
//! further by the delays of the racks downstream, so those can pull what
//! they need from it. Upstream racks go first. A playhead outside what a
//! ring holds (a seek, a loop, a new comp) starts that ring again, with the
//! rack run in from before it so its tail is there: at the playhead when
//! stopped, and while playing far enough past it that the thread is there
//! first (twice what the last start took), the node silent until then.

use crate::block::RackSource;
use crate::plan::MixPlan;
use crate::rack::{RackPuller, AUDIO_BLOCK_FRAMES};
use crate::shuttle::Window;
use crate::Shared;
use std::sync::atomic::Ordering;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

pub const RACK_AHEAD_MS: i64 = 250;
const LIVE_CONTROL_AHEAD_MS: i64 = 85;

/// How long the thread rests once every ring is full. Swaps, seeks and play
/// wake it sooner.
#[cfg(not(target_arch = "wasm32"))]
const RACK_REST: std::time::Duration = std::time::Duration::from_millis(5);

pub(crate) struct RackThread {
    rate: u32,
    puller: RackPuller,
    /// Per rack, how much further than [`RACK_AHEAD_MS`] its ring is filled:
    /// the longest run of delays of the racks downstream of it.
    lead: Vec<i64>,
    order: Vec<usize>,
    plan_id: u64,
    block: Vec<f32>,
    /// How far the playhead moved during the last step that started a ring
    /// again while playing: how long that takes.
    cost: i64,
    /// How far past the playhead the rings last started again. A playing
    /// playhead no further than this short of a ring is waiting for it.
    reach: i64,
    seen: u64,
    fades: Vec<Fade>,
}

#[derive(Default)]
struct Fade {
    from: i64,
    old: Vec<f32>,
}

impl Fade {
    fn mix(&mut self, at: i64, new: &mut [f32]) {
        let frames = (self.old.len() / 2) as i64;
        if frames == 0 {
            return;
        }
        for (k, f) in new.chunks_exact_mut(2).enumerate() {
            let i = at + k as i64 - self.from;
            if let Some(o) = usize::try_from(i)
                .ok()
                .and_then(|i| self.old.get(i * 2..i * 2 + 2))
            {
                let t = (i + 1) as f32 / frames as f32;
                f[0] = o[0] + (f[0] - o[0]) * t;
                f[1] = o[1] + (f[1] - o[1]) * t;
            }
        }
        if at + (new.len() / 2) as i64 >= self.from + frames {
            self.old.clear();
        }
    }
}

impl RackThread {
    pub(crate) fn new(rate: u32) -> Self {
        Self {
            rate,
            puller: RackPuller::for_playback(rate),
            lead: Vec::new(),
            order: Vec::new(),
            plan_id: 0,
            block: Vec::new(),
            cost: 0,
            reach: 0,
            seen: 0,
            fades: Vec::new(),
        }
    }

    fn shuttle_step(&mut self, plan: &MixPlan, window: &Window, fresh: bool) -> bool {
        let rate = self.rate as usize;
        let mut wrote = false;
        for &r in &self.order {
            let (Some(rack), Ok(index)) = (plan.racks.get(r), u16::try_from(r)) else {
                continue;
            };
            let ring = &rack.ring;
            let mut floor = 0;
            let mut end = window.end.min(plan.total_frames);
            if let Some(clip) = rack.input_clip.and_then(|id| plan.clips.get(id)) {
                let last = clip
                    .start_frame
                    .saturating_add(clip.len.saturating_add(ring.tail()) as i64);
                floor = clip.start_frame.max(0) as usize;
                end = end.min(last.max(0) as usize);
                if clip.silent || floor.max(window.start) >= end {
                    self.puller.retire_clip(r);
                    continue;
                }
            }
            let first = floor.max(window.start);
            if first >= end {
                continue;
            }
            let valid = ring.valid_from().max(0) as usize;
            let last = ring.produced_to().max(0) as usize;
            let reset = fresh || last <= first || valid >= end || last == valid;
            let prepend = !reset && first < valid && last >= end;
            let (from, to) = if prepend {
                let lo = valid.saturating_sub(window.history);
                (lo.max(floor), valid)
            } else {
                let from = if reset {
                    if window.reverse {
                        first
                            .max(window.cursor.saturating_sub(rate / 12))
                            .min(end - 1)
                    } else {
                        first
                    }
                } else {
                    last
                };
                (from, end.min(from.saturating_add(AUDIO_BLOCK_FRAMES)))
            };
            if from >= to {
                continue;
            }
            let lookahead = self.puller.latency(r) as usize + AUDIO_BLOCK_FRAMES;
            if !plan.sources_ready(from, to.saturating_add(lookahead)) {
                continue;
            }
            if reset {
                ring.restart(from as i64);
                if fresh && self.puller.rewinds(r) {
                    self.puller.rewind(r, from as i64);
                }
            }
            self.block.resize((to - from) * 2, 0.0);
            if !self.puller.output(plan, index, from, &[], &mut self.block) {
                continue;
            }
            if prepend {
                wrote |= ring.prepend(from as i64, &self.block);
            } else {
                wrote |= ring.write(from as i64, &self.block, first as i64) > 0;
            }
        }
        wrote
    }

    fn plan_order(&mut self, plan: &MixPlan) {
        let count = plan.racks.len();
        if self.plan_id != plan.id {
            self.plan_id = plan.id;
            self.order.clear();
            self.order.extend(0..count);
            self.order.sort_by_key(|&r| {
                let rack = &plan.racks[r];
                (rack.input_clip.is_none(), rack.node)
            });
        }
        self.lead.clear();
        self.lead.resize(count, 0);
        // Downstream first, so a rack's lead is whole before it is passed on
        // to the racks that feed it.
        for &d in self.order.iter().rev() {
            let reach = self.lead.get(d).copied().unwrap_or(0) + i64::from(self.puller.latency(d));
            for &a in plan.ancestors.get(d).into_iter().flatten() {
                let rack = plan.nodes.get(usize::from(a)).and_then(|n| n.rack);
                if let Some(lead) = rack.and_then(|r| self.lead.get_mut(usize::from(r))) {
                    *lead = (*lead).max(reach);
                }
            }
        }
        let max_lead = self.lead.iter().copied().max().unwrap_or(0);
        for &r in self
            .order
            .iter()
            .take_while(|&&r| plan.racks[r].input_clip.is_some())
        {
            self.lead[r] = max_lead;
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn(shared: Arc<Shared>, rate: u32) -> std::io::Result<std::thread::Thread> {
    std::thread::Builder::new()
        .name("lumit-audio-racks".into())
        .spawn(move || {
            crate::priority::raise(true);
            let mut racks = RackThread::new(rate);
            while !shared.closed.load(Ordering::Relaxed) {
                if !rack_step(&shared, &mut racks) {
                    std::thread::park_timeout(RACK_REST);
                }
            }
        })
        .map(|handle| handle.thread().clone())
}

/// **One step of the rack thread**: each racked node's ring a block nearer
/// its target. `true` when anything was written, which means there may be
/// more and it should be called again at once.
pub(crate) fn rack_step(shared: &Shared, racks: &mut RackThread) -> bool {
    let plan = shared.plan.load_full();
    let Some(plan) = plan else {
        racks.puller = RackPuller::for_playback(racks.rate);
        return false;
    };
    racks.puller.adopt(&plan);
    if plan.racks.is_empty() {
        return false;
    }
    racks.puller.looping = shared.looping.load_full();
    racks.plan_order(&plan);
    let fresh = std::mem::replace(&mut racks.seen, plan.id) != plan.id;
    if fresh {
        racks.fades.clear();
        racks.fades.resize_with(plan.racks.len(), Fade::default);
    }
    if let Some(window) = Window::current(shared, racks.rate) {
        return racks.shuttle_step(&plan, &window, fresh);
    }
    let playhead = i64::try_from(shared.playhead.load(Ordering::Relaxed)).unwrap_or(i64::MAX);
    let playing = shared.playing.load(Ordering::Relaxed);
    let rate = i64::from(racks.rate);
    let period = i64::try_from(shared.period.load(Ordering::Relaxed)).unwrap_or(0);
    let block = AUDIO_BLOCK_FRAMES as i64;
    let long = rate * RACK_AHEAD_MS / 1000;
    let short = (2 * period).max(block) + if playing { 0 } else { rate / 20 };
    let fade = (rate / 200).max(16) as usize;
    let reach = if playing {
        (2 * racks.cost).max(block)
    } else {
        0
    };
    let RackThread {
        puller,
        lead,
        order,
        block: buffer,
        reach: waited,
        fades,
        ..
    } = racks;
    let mut wrote = false;
    let mut restarted = false;
    for &r in order.iter() {
        let (Some(rack), Ok(index)) = (plan.racks.get(r), u16::try_from(r)) else {
            continue;
        };
        let ring = &rack.ring;
        let ahead = if puller.has_live_controls() {
            short.max(rate * LIVE_CONTROL_AHEAD_MS / 1000)
        } else {
            match (puller.quick(r), puller.rewinds(r)) {
                (true, true) => short.max(rate / 10),
                (true, false) => short + rate / 50,
                _ => long,
            }
        };
        let target = playhead + ahead + lead.get(r).copied().unwrap_or(0);
        let (first, last) = if let Some(clip) =
            rack.input_clip.and_then(|clip| plan.clips.get(clip))
        {
            let last = clip
                .start_frame
                .saturating_add(clip.len.saturating_add(ring.tail()) as i64);
            if clip.silent || target <= clip.start_frame || playhead > last.saturating_add(block) {
                puller.retire_clip(r);
                continue;
            }
            (clip.start_frame.max(0), last)
        } else {
            (0, i64::MAX)
        };
        let valid = ring.valid_from();
        let waiting = playing && valid - playhead <= *waited;
        let restart = (playhead < valid && !waiting && playhead >= first)
            || playhead > ring.produced_to() + block
            || ring.produced_to() < first;
        if restart {
            ring.restart(playhead.saturating_add(reach).max(first));
            restarted = true;
        } else if fresh && puller.rewinds(r) {
            let now = i64::try_from(shared.playhead.load(Ordering::Relaxed)).unwrap_or(playhead);
            let from = (now + period).max(valid);
            if let Some(f) = fades.get_mut(r).filter(|_| from < ring.produced_to()) {
                f.old.resize(fade * 2, 0.0);
                let got = ring.read(from, fade, &mut f.old);
                f.old.truncate(got * 2);
                f.from = from;
                if !(puller.rewind(r, from) && ring.truncate(from)) {
                    f.old.clear();
                }
            }
        }
        let at = ring.produced_to();
        let mut target = target.min(last);
        if restart {
            // Run in now, so the time it takes is measured and the ring is
            // ready before the playhead gets there.
            target = target.max(at.saturating_add(block).min(last));
        }
        let frames = (target - at).clamp(0, block) as usize;
        let Ok(from) = usize::try_from(at) else {
            continue;
        };
        if frames == 0 {
            continue;
        }
        if let Some(clip) = rack.input_clip.and_then(|clip| plan.clips.get(clip)) {
            let to = from
                .saturating_add(AUDIO_BLOCK_FRAMES)
                .saturating_add(puller.latency(r) as usize);
            if let Some((_, first, count)) = MixPlan::sounding(clip, from, to) {
                if !clip.source.ready(clip.src_start + first, count) {
                    continue;
                }
            }
        }
        buffer.clear();
        buffer.resize(frames * 2, 0.0);
        puller.output(&plan, index, from, &[], buffer);
        if let Some(f) = fades.get_mut(r) {
            f.mix(at, buffer);
        }
        wrote |= ring.write(at, buffer, playhead) > 0;
    }
    if restarted {
        racks.reach = reach;
        if playing {
            let now = i64::try_from(shared.playhead.load(Ordering::Relaxed)).unwrap_or(i64::MAX);
            racks.cost = now.saturating_sub(playhead).max(0);
        }
    }
    wrote
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::block::{MixWork, RingSource};
    use crate::plan::{MixNode, PlacedClip, PlanRack};
    use crate::rack::{RackOpener, RackRing, RackStream};
    use crate::stream::Source;
    use lumit_media::audio::AudioBuffer;
    use std::any::Any;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;

    struct Invert {
        shared: Arc<Shared>,
        opens: Arc<AtomicUsize>,
    }

    impl RackStream for Invert {
        fn latency(&self) -> u32 {
            0
        }
        fn tail(&self) -> u32 {
            8_000
        }
        fn process(&mut self, input: &[f32], output: &mut [f32], _at: i64) -> bool {
            if self.shared.playing.load(Ordering::Relaxed) {
                self.shared.playhead.fetch_add(200, Ordering::Relaxed);
            }
            for (o, i) in output.iter_mut().zip(input) {
                *o = -i;
            }
            true
        }
        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    }

    impl RackOpener for Invert {
        fn identity(&self) -> u64 {
            1
        }
        fn open(&self, _rate: u32, _offline: bool) -> Option<Box<dyn RackStream>> {
            self.opens.fetch_add(1, Ordering::Relaxed);
            Some(Box::new(Invert {
                shared: Arc::clone(&self.shared),
                opens: Arc::clone(&self.opens),
            }))
        }
    }

    #[test]
    fn a_clip_rack_streams_only_near_its_placement_and_before_its_gain() {
        let rate = 8_000;
        let shared = Arc::new(Shared::new(None));
        let opens = Arc::new(AtomicUsize::new(0));
        let plan = Arc::new(
            MixPlan {
                clips: vec![PlacedClip {
                    source: Source::whole(Arc::new(AudioBuffer {
                        rate,
                        samples: vec![0.2; 2048],
                    })),
                    start_frame: 4_000,
                    src_start: 0,
                    len: 1_024,
                    gain: [0.5; 2],
                    envelope: None,
                    node: 0,
                    silent: false,
                }],
                nodes: vec![MixNode::default()],
                racks: vec![PlanRack {
                    node: 0,
                    input_clip: Some(0),
                    sidechains: Vec::new(),
                    opener: Arc::new(Invert {
                        shared: Arc::clone(&shared),
                        opens: Arc::clone(&opens),
                    }),
                    ring: Arc::new(RackRing::lazy(rate)),
                }],
                total_frames: 20_000,
                ..MixPlan::default()
            }
            .finish()
            .expect("a mix with a clip insert"),
        );
        shared.plan.store(Some(Arc::clone(&plan)));
        let mut racks = RackThread::new(rate);
        assert!(!rack_step(&shared, &mut racks));
        assert_eq!(opens.load(Ordering::Relaxed), 0);
        assert!(plan.ready(0, 400));
        assert!(plan.ready(3_900, 100));
        assert!(!plan.ready(3_900, 200));

        shared.playhead.store(3_900, Ordering::Relaxed);
        while rack_step(&shared, &mut racks) {}
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        assert!(plan.ready(3_900, 200));
        assert!(!plan.ready(9_000, 200));
        let mut output = [0.0; 400];
        let mut work = MixWork::new(rate);
        work.set_limiter(false);
        let mut rings = RingSource::default();
        plan.mix_block(3_900, &mut output, &mut work, &mut rings, None, None);
        assert!(output[..200].iter().all(|sample| *sample == 0.0));
        assert!(output[200..]
            .iter()
            .all(|sample| (*sample + 0.1).abs() < 1e-6));
        assert_eq!(rings.missed + rings.waiting, 0);

        shared.playhead.store(19_000, Ordering::Relaxed);
        assert!(!rack_step(&shared, &mut racks));
        assert!(plan.ready(19_000, 200));
        shared
            .shuttle
            .store(crate::shuttle::test_command(4_500, -2), Ordering::Release);
        while rack_step(&shared, &mut racks) {}
        plan.mix_block(3_900, &mut output, &mut work, &mut rings, None, None);
        assert!(output[..200].iter().all(|sample| *sample == 0.0));
        assert!(output[200..]
            .iter()
            .all(|sample| (*sample + 0.1).abs() < 1e-6));
        assert_eq!(rings.missed + rings.waiting, 0);
        shared.shuttle.store(0, Ordering::Release);
        shared.playhead.store(3_900, Ordering::Relaxed);
        while rack_step(&shared, &mut racks) {}
        assert_eq!(opens.load(Ordering::Relaxed), 2);
        shared.plan.store(None);
    }

    #[test]
    fn the_rack_thread_fills_the_ring_and_a_seek_starts_it_again() {
        let rate = 8_000u32;
        let frames = rate as usize * 4;
        let wave = |n: usize| (n as f32 * 0.013).sin() * 0.5;
        let samples = (0..frames).flat_map(|n| [wave(n), wave(n)]).collect();
        let clip = PlacedClip {
            source: Source::whole(Arc::new(AudioBuffer { rate, samples })),
            start_frame: 0,
            src_start: 0,
            len: frames,
            gain: [1.0, 1.0],
            envelope: None,
            node: 0,
            silent: false,
        };
        let shared = Arc::new(Shared::new(None));
        let opens = Arc::new(AtomicUsize::new(0));
        let plan = MixPlan {
            clips: vec![clip],
            nodes: vec![
                MixNode {
                    out: Some(1),
                    ..MixNode::default()
                },
                MixNode {
                    rack: Some(0),
                    ..MixNode::default()
                },
            ],
            total_frames: frames,
            racks: vec![PlanRack {
                sidechains: Vec::new(),
                node: 1,
                input_clip: None,
                opener: Arc::new(Invert {
                    shared: Arc::clone(&shared),
                    opens: Arc::clone(&opens),
                }),
                ring: Arc::new(RackRing::new(rate)),
            }],
            ..MixPlan::default()
        }
        .finish()
        .unwrap();
        let plan = Arc::new(plan);
        shared.plan.store(Some(Arc::clone(&plan)));
        let mut racks = RackThread::new(rate);
        let mut work = MixWork::new(rate);
        work.set_limiter(false);
        let mut out = vec![0.0f32; 1_000 * 2];
        let heard = |at: usize, work: &mut MixWork, out: &mut [f32]| {
            let mut rings = RingSource::default();
            plan.mix_block(at, out, work, &mut rings, None, None);
            rings.missed + rings.waiting
        };

        shared.playhead.store(300, Ordering::Relaxed);
        while rack_step(&shared, &mut racks) {}
        assert_eq!(heard(300, &mut work, &mut out), 0);
        for (k, f) in out.chunks_exact(2).enumerate() {
            assert!((f[0] + wave(300 + k)).abs() < 1e-6, "frame {}", 300 + k);
        }

        let far = 20_000;
        shared.playhead.store(far, Ordering::Relaxed);
        assert_eq!(heard(far, &mut work, &mut out), 1_000);
        assert!(out.iter().all(|s| *s == 0.0));
        while rack_step(&shared, &mut racks) {}
        assert_eq!(heard(far, &mut work, &mut out), 0);
        for (k, f) in out.chunks_exact(2).enumerate() {
            assert!((f[0] + wave(far + k)).abs() < 1e-6, "frame {}", far + k);
        }
        let ring = &plan.racks[0].ring;
        assert_eq!(ring.valid_from(), far as i64);
        assert_eq!(ring.read(300, 1_000, &mut out), 0);
        let mut plans = crate::held::Plans::new(rate, &shared);
        let mut scrub = crate::Scrub::new(rate);
        let mut samples = [0.0; 128 * 2];
        for (start, step) in [(1_000usize, 2), (27_000, -2), (16_000, -1)] {
            shared
                .shuttle
                .store(crate::shuttle::test_command(start, step), Ordering::Release);
            for block in 0..80 {
                let mut turns = 0;
                while rack_step(&shared, &mut racks) {
                    turns += 1;
                    assert!(turns < 100);
                }
                crate::fill(
                    &shared,
                    &mut plans,
                    &mut scrub,
                    &mut work,
                    None,
                    &mut samples,
                    2,
                );
                if block > 0 {
                    for (n, frame) in samples.chunks_exact(2).enumerate() {
                        let at =
                            start.saturating_add_signed(step as isize * (block * 128 + n) as isize);
                        assert!(
                            (frame[0] + wave(at)).abs() < 0.002,
                            "{step}x frame {at}: {}",
                            frame[0]
                        );
                    }
                }
            }
        }
        shared.shuttle.store(0, Ordering::Release);
        assert_eq!(shared.playhead.load(Ordering::Relaxed), far);

        shared.playing.store(true, Ordering::Relaxed);
        shared.playhead.store(5_000, Ordering::Relaxed);
        let mut steps = 0;
        loop {
            while rack_step(&shared, &mut racks) {
                steps += 1;
                assert!(steps < 1_000, "the ring starts again for ever");
            }
            let at = shared.playhead.load(Ordering::Relaxed);
            assert!(at < 25_000, "the ring never caught the playhead");
            if heard(at, &mut work, &mut out) == 0 {
                for (k, f) in out.chunks_exact(2).enumerate() {
                    assert!((f[0] + wave(at + k)).abs() < 1e-6, "frame {}", at + k);
                }
                break;
            }
            shared.playhead.store(at + 1_000, Ordering::Relaxed);
        }
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        shared.plan.store(None);
    }
}

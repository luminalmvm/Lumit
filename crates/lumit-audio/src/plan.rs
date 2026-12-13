//! A comp's sound as a plan the mix is made from: the placed clips, the
//! nodes they sum into, and how the nodes feed each other and the master
//! (docs/09-AUDIO.md).
//!
//! # In plain terms
//!
//! A mixing desk has a strip per layer and a strip per bus. Each layer's
//! clips sum into its strip; a strip's fader sets its level and its output
//! goes to a bus or the master, and its sends feed buses as well. This is
//! that desk written down: clips name the **node** they sum into, nodes are
//! listed so that every edge runs to a later one, and the master sits after
//! them all. [`MixPlan::mix_block`] walks it once a buffer.
//!
//! A plan is built on the bridge's thread, finished there ([`MixPlan::finish`]
//! checks it and works out what each rack needs), and shared read-only with
//! the audio callback, the filling thread and the rack thread. Editing sound
//! (solo, mute, a move, a trim) is building a new one and swapping it in. The
//! readers here ([`MixPlan::frame_at`] and the rest) run
//! on whichever thread asks and may wait for a decode; none of them is for
//! the callback.

use crate::duck::Duck;
use crate::live::LiveBank;
use crate::mix::{GainEnvelope, MASTER_CEILING};
use crate::rack::{RackOpener, RackRing};
use crate::stream::Source;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

/// The most nodes a plan may have. Every mix keeps a buffer per node, made
/// before the stream opens, so this is fixed. A builder with more strips than
/// this folds the rest into their clips and sends them straight to the master.
pub const MAX_NODES: usize = 256;

/// The most sends whose release can glide back to the keys. Past this many a
/// released send goes back at once.
pub const MAX_SENDS: usize = 1024;

/// "No index": a clip with no node (straight to the master), a node that is
/// new in [`MixPlan::carry`].
pub const NONE: u16 = u16::MAX;

/// How long a block a waiting caller has just had decoded stays safe from
/// being dropped for another, in milliseconds: long enough to be read.
const WARM_HOLD_MS: u64 = 2_000;

#[derive(Clone)]
pub struct PlacedClip {
    pub source: Arc<Source>,
    /// Output frame where the source's frame `src_start` lands (may be
    /// negative).
    pub start_frame: i64,
    pub src_start: usize,
    pub len: usize,
    /// `[left, right]` linear gain: the clip's own gain and everything folded
    /// into it below its strip. Used when `envelope` is None; an animated one
    /// rides the envelope instead.
    pub gain: [f32; 2],
    /// Control-rate gain curve, indexed on placed frames (0 = this clip's
    /// first audible frame). Shared so plan clones stay cheap.
    pub envelope: Option<Arc<GainEnvelope>>,
    /// The node this clip sums into, or [`NONE`] for straight to the master
    /// with no meter.
    pub node: u16,
    /// Its node has no path that is heard (muted, or silenced by a solo), so
    /// the mix and the filling thread pass it by.
    pub silent: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fader {
    /// `[left, right]` linear gain, used when `envelope` is None.
    pub gain: [f32; 2],
    /// Its keys as a control-rate curve, indexed on timeline frames from 0.
    pub envelope: Option<Arc<GainEnvelope>>,
    /// Its override in the plan's [`LiveBank`]: a fader index for a node or
    /// the master, a send index for a send. None for a fader nobody holds.
    pub live: Option<u16>,
}

impl Default for Fader {
    fn default() -> Self {
        Self::constant([1.0, 1.0])
    }
}

impl Fader {
    #[must_use]
    pub fn constant(gain: [f32; 2]) -> Self {
        Self {
            gain,
            envelope: None,
            live: None,
        }
    }

    /// The gain at timeline frame `frame`, from the keys or the constant. A
    /// held override is the mix's business, not this.
    #[inline]
    #[must_use]
    pub fn at(&self, frame: usize) -> [f32; 2] {
        self.envelope
            .as_ref()
            .map_or(self.gain, |e| e.gain_at(frame))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MixSend {
    pub to: u16,
    /// The send's level, the same on both sides.
    pub level: Fader,
    pub pre: bool,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MixNode {
    pub mono: bool,
    pub fader: Fader,
    /// The node fed after the fader, or None for the master.
    pub out: Option<u16>,
    /// False when the strip is muted or silenced by a solo: its output adds
    /// nothing (its sends still do).
    pub out_on: bool,
    pub sends: Vec<MixSend>,
    pub rack: Option<u16>,
    pub duck: Option<Duck>,
}

impl Default for MixNode {
    fn default() -> Self {
        Self {
            mono: false,
            fader: Fader::default(),
            out: None,
            out_on: true,
            sends: Vec::new(),
            rack: None,
            duck: None,
        }
    }
}

#[derive(Clone)]
pub struct PlanRack {
    pub node: u16,
    pub input_clip: Option<usize>,
    pub sidechains: Vec<(u128, u16)>,
    pub opener: Arc<dyn RackOpener>,
    /// Where its output waits for the callback. Handed from plan to plan
    /// while the rack stays the same, so an edit does not cut a tail.
    pub ring: Arc<RackRing>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("node {node} feeds or listens to a node that is not after it")]
    Order { node: usize },
    #[error("{nodes} nodes is more than a mix holds")]
    TooManyNodes { nodes: usize },
    #[error("clip {clip} sums into a node the plan does not have")]
    NoNode { clip: usize },
    #[error("rack {rack} and its node do not name each other")]
    Rack { rack: usize },
}

/// A comp's audio as a *plan* rather than a baked buffer. The realtime
/// callback mixes the clips sounding in each buffer through the nodes
/// ([`MixPlan::mix_block`]), so editing audio is a plan swap, heard on the
/// next callback. The clips' sound is not in the plan: each names a
/// [`Source`], whose blocks come and go under the pool's budget
/// ([`crate::stream`]), so a plan for a two-hour cut is a few hundred
/// kilobytes whatever it plays.
#[derive(Clone)]
pub struct MixPlan {
    pub clips: Vec<PlacedClip>,
    /// The desk's strips, each feeding only later ones.
    pub nodes: Vec<MixNode>,
    pub total_frames: usize,
    /// The master fader, ahead of the limiter.
    pub master: Fader,
    /// The limiter's ceiling as a linear true peak.
    pub ceiling: f32,
    pub racks: Vec<PlanRack>,
    pub live: Arc<LiveBank>,
    /// Each node's index in the plan before this one, or [`NONE`], so a held
    /// fader, a duck and a glide carry over an edit.
    pub carry: Vec<u16>,
    pub(crate) ancestors: Vec<Vec<u16>>,
    pub(crate) clip_racks: Vec<Option<u16>>,
    /// Which plan this is, so a mix can tell a new one from the one it was
    /// mixing. Not the plan's address: a freed plan's address comes back.
    pub(crate) id: u64,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Default for MixPlan {
    fn default() -> Self {
        Self {
            clips: Vec::new(),
            nodes: Vec::new(),
            total_frames: 0,
            master: Fader::default(),
            ceiling: MASTER_CEILING,
            racks: Vec::new(),
            live: Arc::new(LiveBank::default()),
            carry: Vec::new(),
            ancestors: Vec::new(),
            clip_racks: Vec::new(),
            id: next_id(),
        }
    }
}

impl MixPlan {
    #[must_use]
    pub fn single(mut clips: Vec<PlacedClip>, total_frames: usize) -> Self {
        for clip in &mut clips {
            clip.node = 0;
        }
        Self {
            clips,
            nodes: vec![MixNode::default()],
            total_frames,
            ..Self::default()
        }
    }

    /// Check the plan and work out what the mix needs to know about it: every
    /// output, send and duck key runs to a later node (a duck's key to an
    /// earlier one), the plan holds no more than [`MAX_NODES`] nodes, every
    /// clip's node is there, and each rack and its node name each other.
    pub fn finish(mut self) -> Result<Self, PlanError> {
        let count = self.nodes.len();
        if count > MAX_NODES {
            return Err(PlanError::TooManyNodes { nodes: count });
        }
        for (c, clip) in self.clips.iter().enumerate() {
            if !clip.silent && clip.node != NONE && usize::from(clip.node) >= count {
                return Err(PlanError::NoNode { clip: c });
            }
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let later = |to: u16| usize::from(to) > i && usize::from(to) < count;
            let ordered = node.out.is_none_or(later)
                && node.sends.iter().all(|s| later(s.to))
                && node.duck.is_none_or(|d| usize::from(d.key) < i);
            if !ordered {
                return Err(PlanError::Order { node: i });
            }
            if let Some(r) = node.rack {
                let named = self
                    .racks
                    .get(usize::from(r))
                    .is_some_and(|rack| usize::from(rack.node) == i);
                if !named {
                    return Err(PlanError::Rack {
                        rack: usize::from(r),
                    });
                }
            }
        }
        self.clip_racks = vec![None; self.clips.len()];
        for (r, rack) in self.racks.iter().enumerate() {
            if let Some(clip) = rack.input_clip {
                let slot = self
                    .clip_racks
                    .get_mut(clip)
                    .ok_or(PlanError::Rack { rack: r })?;
                let index = u16::try_from(r).map_err(|_| PlanError::Rack { rack: r })?;
                if slot.replace(index).is_some() {
                    return Err(PlanError::Rack { rack: r });
                }
                continue;
            }
            if rack
                .sidechains
                .iter()
                .any(|&(_, source)| source != NONE && source >= rack.node)
            {
                return Err(PlanError::Order {
                    node: usize::from(rack.node),
                });
            }
            let named = self
                .nodes
                .get(usize::from(rack.node))
                .is_some_and(|n| n.rack.map(usize::from) == Some(r));
            if !named {
                return Err(PlanError::Rack { rack: r });
            }
        }
        self.ancestors = self
            .racks
            .iter()
            .map(|rack| {
                if rack.input_clip.is_some() {
                    Vec::new()
                } else {
                    self.ancestors_of(usize::from(rack.node))
                }
            })
            .collect();
        self.id = next_id();
        Ok(self)
    }

    fn ancestors_of(&self, n: usize) -> Vec<u16> {
        let feeds = |from: &MixNode, to: usize| {
            from.out.map(usize::from) == Some(to)
                || from.sends.iter().any(|s| usize::from(s.to) == to)
        };
        let mut needed = vec![false; n];
        let listens = |to: usize, source: usize| {
            self.nodes[to]
                .rack
                .and_then(|r| self.racks.get(usize::from(r)))
                .is_some_and(|rack| {
                    rack.sidechains
                        .iter()
                        .any(|&(_, key)| usize::from(key) == source)
                })
        };
        // Edges run upward, so walking down decides each node after every
        // node it could feed.
        for m in (0..n).rev() {
            let from = &self.nodes[m];
            needed[m] = feeds(from, n)
                || listens(n, m)
                || (m + 1..n).any(|k| {
                    needed[k]
                        && (feeds(from, k)
                            || listens(k, m)
                            || self.nodes[k].duck.is_some_and(|d| usize::from(d.key) == m))
                });
        }
        (0..n).filter(|&m| needed[m]).map(|m| m as u16).collect()
    }

    /// Seed this plan's [`LiveBank`] from `old`'s, through [`Self::carry`]: a
    /// fader or a send held or gliding in the old plan is held or gliding in
    /// this one. A send carries when its node and the node it goes to both
    /// carry.
    pub fn seed_live(&self, old: &MixPlan) {
        let was = |n: usize| {
            self.carry
                .get(n)
                .filter(|&&o| o != NONE)
                .and_then(|&o| old.nodes.get(usize::from(o)).map(|node| (o, node)))
        };
        let faders = self.nodes.len();
        let mut fader_carry = vec![NONE; faders];
        let mut send_carry = vec![NONE; MAX_SENDS];
        for (n, node) in self.nodes.iter().enumerate() {
            let Some((_, old_node)) = was(n) else {
                continue;
            };
            if let (Some(slot), Some(from)) = (node.fader.live, old_node.fader.live) {
                if let Some(c) = fader_carry.get_mut(usize::from(slot)) {
                    *c = from;
                }
            }
            for send in &node.sends {
                let to = was(usize::from(send.to)).map(|(o, _)| o);
                let from = old_node
                    .sends
                    .iter()
                    .find(|s| Some(s.to) == to)
                    .and_then(|s| s.level.live);
                if let (Some(slot), Some(from)) = (send.level.live, from) {
                    if let Some(c) = send_carry.get_mut(usize::from(slot)) {
                        *c = from;
                    }
                }
            }
        }
        self.live.seed_from(&old.live, &fader_carry, &send_carry);
    }

    /// The `(left, right)` of output frame `i` through the whole desk: every
    /// covering clip into its node, each node through its sends, fader and
    /// output, then the master fader and the ceiling as a plain clamp. Racks
    /// are passed through dry, ducks and held faders left out, since each
    /// needs the sound before it. A frame whose block is not in memory reads
    /// as silence.
    ///
    /// What [`Self::mix_block`] is held against with its racks dry and its
    /// limiter off, and what the readers that want a frame here and there
    /// use. Not for the callback.
    #[must_use]
    pub fn frame_at(&self, i: usize) -> (f32, f32) {
        let count = self.nodes.len().min(MAX_NODES);
        let mut acc = [[0.0f32; 2]; MAX_NODES];
        let mut master = [0.0f32; 2];
        for clip in self.clips.iter().filter(|c| !c.silent) {
            let Ok(idx) = usize::try_from(i as i64 - clip.start_frame) else {
                continue;
            };
            if idx >= clip.len {
                continue;
            }
            let dst = if clip.node == NONE {
                &mut master
            } else {
                match acc
                    .get_mut(usize::from(clip.node))
                    .filter(|_| clip.node < count as u16)
                {
                    Some(dst) => dst,
                    None => continue,
                }
            };
            if let Some((sl, sr)) = clip.source.frame(clip.src_start + idx) {
                let g = clip.envelope.as_ref().map_or(clip.gain, |e| e.gain_at(idx));
                dst[0] += sl * g[0];
                dst[1] += sr * g[1];
            }
        }
        for (n, node) in self.nodes.iter().enumerate().take(count) {
            let mut v = acc[n];
            let send = |acc: &mut [[f32; 2]; MAX_NODES], v: [f32; 2], pre: bool| {
                for s in node.sends.iter().filter(|s| s.pre == pre && s.on) {
                    let to = usize::from(s.to);
                    if to > n && to < count {
                        let g = s.level.at(i);
                        acc[to][0] += v[0] * g[0];
                        acc[to][1] += v[1] * g[1];
                    }
                }
            };
            send(&mut acc, v, true);
            let g = node.fader.at(i);
            v = [v[0] * g[0], v[1] * g[1]];
            send(&mut acc, v, false);
            if node.out_on {
                match node.out.map(usize::from) {
                    None => {
                        master[0] += v[0];
                        master[1] += v[1];
                    }
                    Some(o) if o > n && o < count => {
                        acc[o][0] += v[0];
                        acc[o][1] += v[1];
                    }
                    Some(_) => {}
                }
            }
        }
        let g = self.master.at(i);
        let c = self.ceiling;
        (
            (master[0] * g[0]).clamp(-c, c),
            (master[1] * g[1]).clamp(-c, c),
        )
    }

    /// The stretch of `clip` sounding in output frames `[from, to)`: how far
    /// into the stretch asked for it begins, the placed frame it begins at,
    /// and how many frames.
    pub(crate) fn sounding(
        clip: &PlacedClip,
        from: usize,
        to: usize,
    ) -> Option<(usize, usize, usize)> {
        Self::sounding_span(clip.start_frame, clip.len, from, to)
    }

    pub(crate) fn sounding_span(
        start: i64,
        len: usize,
        from: usize,
        to: usize,
    ) -> Option<(usize, usize, usize)> {
        let a = (from as i64).max(start);
        let b = (to as i64).min(start.saturating_add(len as i64));
        (b > a).then(|| {
            (
                (a - from as i64) as usize,
                (a - start) as usize,
                (b - a) as usize,
            )
        })
    }

    /// **One step of filling ahead.** Mark every block sounding in output
    /// frames `[from, to)` as wanted until `until` (on
    /// [`crate::stream::now`]'s clock) and decode the one that is due soonest
    /// and not in memory. `false` when there was nothing to decode: the
    /// stretch is ready to play. A silent clip is not heard, so it is not
    /// filled.
    ///
    /// One block a call, so the thread that fills ahead looks at the playhead
    /// again between blocks and a seek is answered by the next decode, not
    /// after a queue of them. Waits for the decode; never called from the
    /// callback.
    pub fn fill_step(&self, from: usize, to: usize, until: u64) -> bool {
        let mut next: Option<(usize, &Arc<Source>, usize)> = None;
        for clip in self.clips.iter().filter(|c| !c.silent) {
            let Some((at, first, count)) = Self::sounding(clip, from, to) else {
                continue;
            };
            if let Some((block, into)) = clip.source.want(clip.src_start + first, count, until) {
                if next.as_ref().is_none_or(|n| at + into < n.0) {
                    next = Some((at + into, &clip.source, block));
                }
            }
        }
        match next {
            Some((_, source, block)) => {
                let _ = source.block(block, false, until);
                true
            }
            None => false,
        }
    }

    /// Whether `[from, from + frames)` can be mixed with nothing missing:
    /// every clip's sound there in memory and every rack's ring holding it.
    /// Never waits; what a start looks at before it plays.
    #[must_use]
    pub fn ready(&self, from: usize, frames: usize) -> bool {
        let to = from.saturating_add(frames);
        let clips = self.clips.iter().filter(|c| !c.silent).all(|clip| {
            Self::sounding(clip, from, to)
                .is_none_or(|(_, first, count)| clip.source.ready(clip.src_start + first, count))
        });
        clips
            && self.racks.iter().all(|rack| {
                let (at, count) = match rack.input_clip.and_then(|id| self.clips.get(id)) {
                    Some(clip) => {
                        let len = clip.len.saturating_add(rack.ring.tail());
                        let Some((offset, _, count)) =
                            Self::sounding_span(clip.start_frame, len, from, to)
                        else {
                            return true;
                        };
                        if clip.silent {
                            return true;
                        }
                        (from + offset, count)
                    }
                    None => (from, frames),
                };
                count == 0
                    || (rack.ring.valid_from() <= at as i64
                        && rack.ring.produced_to() >= at.saturating_add(count) as i64)
            })
    }

    /// Decode everything sounding in `[from, to)` that is not in memory, and
    /// wait for it: a scrub about to sound, a stretch about to be summarised.
    pub fn warm(&self, from: usize, to: usize) {
        self.prepare(from, to, false, &std::sync::atomic::AtomicBool::new(false));
    }

    pub fn prepare(
        &self,
        from: usize,
        to: usize,
        exact: bool,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> bool {
        use std::sync::atomic::Ordering;
        let until = crate::stream::now().saturating_add(WARM_HOLD_MS);
        for clip in self
            .clips
            .iter()
            .filter(|c| !c.silent && c.source.is_streaming())
        {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            if let Some((_, first, count)) = Self::sounding(clip, from, to) {
                clip.source.prepare(
                    clip.src_start.saturating_add(first),
                    count,
                    exact,
                    until,
                    cancel,
                );
            }
        }
        !cancel.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn streamed_frames(&self) -> usize {
        self.clips
            .iter()
            .filter(|c| c.source.is_streaming())
            .map(|c| c.len)
            .sum()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::mix::{mix_stereo, PlacedAudio};

    fn tone(frames: usize, value: f32) -> Vec<f32> {
        vec![value; frames * 2]
    }

    fn whole(samples: Vec<f32>) -> Arc<Source> {
        Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
            rate: 48_000,
            samples,
        }))
    }

    fn clip(source: Arc<Source>, start_frame: i64, src_start: usize, len: usize) -> PlacedClip {
        PlacedClip {
            source,
            start_frame,
            src_start,
            len,
            gain: [1.0, 1.0],
            envelope: None,
            node: 0,
            silent: false,
        }
    }

    /// A volume fade must sound identical through the baked mixer and the
    /// live plan: the same preview == export contract the static mix keeps.
    #[test]
    fn an_enveloped_fade_rides_through_both_mixers_identically() {
        let env = GainEnvelope {
            stride: 2,
            points: vec![[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]],
        };
        let src = tone(4, 0.8);
        let baked = mix_stereo(
            &[PlacedAudio {
                start_frame: 0,
                samples: &src,
                gain: [1.0, 1.0],
                envelope: Some(env.clone()),
            }],
            4,
        );
        for (i, want) in [0.0f32, 0.2, 0.4, 0.6].iter().enumerate() {
            assert!(
                (baked[i * 2] - want).abs() < 1e-6,
                "frame {i}: {} vs {want}",
                baked[i * 2]
            );
        }
        let plan = MixPlan::single(
            vec![PlacedClip {
                envelope: Some(Arc::new(env)),
                ..clip(whole(src), 0, 0, 4)
            }],
            4,
        );
        for i in 0..4 {
            let (l, r) = plan.frame_at(i);
            assert!(
                (l - baked[i * 2]).abs() < 1e-6 && (r - baked[i * 2 + 1]).abs() < 1e-6,
                "frame {i}: plan and baked mixes disagree"
            );
        }
    }

    #[test]
    fn a_mix_plan_matches_the_baked_mix_sample_for_sample() {
        let (a, b) = (tone(6, 0.6), tone(4, 0.7));
        let baked = mix_stereo(
            &[
                PlacedAudio {
                    start_frame: 0,
                    samples: &a,
                    gain: [1.0, 1.0],
                    envelope: None,
                },
                PlacedAudio {
                    start_frame: 4,
                    samples: &b,
                    gain: [1.0, 1.0],
                    envelope: None,
                },
            ],
            10,
        );
        let plan = MixPlan::single(vec![clip(whole(a), 0, 0, 6), clip(whole(b), 4, 0, 4)], 10);
        for i in 0..10 {
            let (l, r) = plan.frame_at(i);
            assert!(
                (l - baked[i * 2]).abs() < 1e-6 && (r - baked[i * 2 + 1]).abs() < 1e-6,
                "frame {i}: plan ({l},{r}) vs baked ({},{})",
                baked[i * 2],
                baked[i * 2 + 1]
            );
        }
        let c = whole(
            (0..8)
                .flat_map(|n| [n as f32 * 0.1, n as f32 * 0.1])
                .collect(),
        );
        let trimmed = MixPlan::single(vec![clip(c, 0, 3, 2)], 4);
        assert!((trimmed.frame_at(0).0 - 0.3).abs() < 1e-6);
        assert!((trimmed.frame_at(1).0 - 0.4).abs() < 1e-6);
        assert_eq!(trimmed.frame_at(2), (0.0, 0.0), "past the trim: silence");
    }
}

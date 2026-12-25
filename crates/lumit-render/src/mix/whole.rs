//! Node racks that cannot stream: a rack holding an effect that has to hear
//! all of its input before its first block (a noise floor learned over the
//! whole recording) is baked whole when the plan is built, and its node
//! plays the baked sound as a clip (docs/09-AUDIO.md).
//!
//! Runs on the thread building the plan. The node's input is mixed through
//! the plan itself, so the rack hears what it would have heard live, then
//! baked as a clip's rack is, and kept by what feeds it ([`Fed`]) and by what
//! it heard ([`super::live::RackBakes`]).

use lumit_audio::block::{MixWork, SCRATCH_FRAMES};
use lumit_audio::duck::Duck;
use lumit_audio::mix::GainEnvelope;
use lumit_audio::plan::{Fader, MixNode, MixPlan, MixSend, PlacedClip, NONE};
use lumit_audio::rack::RackPuller;
use lumit_audio::stream::Source;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use super::bake::chain_bake_until;
use super::graph::Cancelled;
use super::jobs::AudioChain;
use super::live::{Baked, KeptWhole, RackBakes, WholeKey};

const STEP_FRAMES: usize = 64 * SCRATCH_FRAMES;
const QUIET: f32 = 1e-6;

pub(super) struct Racked {
    pub node: usize,
    pub chain: Arc<AudioChain>,
    pub whole: bool,
}

#[derive(PartialEq)]
pub(super) struct Fed {
    frames: usize,
    offline: bool,
    clips: Vec<FedClip>,
    nodes: Vec<(MixNode, Option<Arc<AudioChain>>)>,
}

#[derive(PartialEq)]
struct FedClip {
    sound: Opened,
    start_frame: i64,
    src_start: usize,
    len: usize,
    gain: [f32; 2],
    envelope: Option<Arc<GainEnvelope>>,
    node: u16,
}

struct Opened {
    source: Weak<Source>,
    on_try: u32,
}

impl PartialEq for Opened {
    fn eq(&self, other: &Self) -> bool {
        self.source.ptr_eq(&other.source) && self.on_try == other.on_try
    }
}

impl Fed {
    fn of(
        plan: &MixPlan,
        node: usize,
        reaches: &[bool],
        racked: &[Racked],
        frames: usize,
        offline: bool,
    ) -> Option<Self> {
        let mut next = 0;
        let ranks: Vec<Option<u16>> = reaches
            .iter()
            .map(|reaches| {
                reaches.then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect();
        let rank = |n: u16| ranks.get(usize::from(n)).copied().flatten();
        let clips = plan
            .clips
            .iter()
            .filter_map(|clip| {
                let PlacedClip {
                    source,
                    start_frame,
                    src_start,
                    len,
                    gain,
                    envelope,
                    node,
                    silent,
                } = clip;
                let node = rank(*node).filter(|_| !silent)?;
                Some(source.good_on_try().map(|on_try| FedClip {
                    sound: Opened {
                        source: Arc::downgrade(source),
                        on_try,
                    },
                    start_frame: *start_frame,
                    src_start: *src_start,
                    len: *len,
                    gain: *gain,
                    envelope: envelope.clone(),
                    node,
                }))
            })
            .collect::<Option<Vec<_>>>()?;
        let nodes = plan
            .nodes
            .iter()
            .enumerate()
            .take(node)
            .filter(|(m, _)| reaches.get(*m).copied().unwrap_or(false))
            .map(|(m, from)| {
                let MixNode {
                    fader,
                    out,
                    out_on,
                    sends,
                    rack,
                    duck,
                } = from;
                let chain = match rack {
                    Some(_) => {
                        let mut racked = racked.iter();
                        let rack = racked.find(|r| r.node == m && repeats(&r.chain))?;
                        Some(Arc::clone(&rack.chain))
                    }
                    None => None,
                };
                let sends = sends.iter().filter(|s| s.on).filter_map(|send| {
                    Some(MixSend {
                        to: rank(send.to)?,
                        level: unheld(&send.level),
                        pre: send.pre,
                        on: true,
                    })
                });
                let node = MixNode {
                    fader: unheld(fader),
                    out: out.filter(|_| *out_on).and_then(rank),
                    out_on: true,
                    sends: sends.collect(),
                    rack: None,
                    duck: duck.and_then(|d| {
                        Some(Duck {
                            key: rank(d.key)?,
                            ..d
                        })
                    }),
                };
                Some((node, chain))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            frames,
            offline,
            clips,
            nodes,
        })
    }

    fn still_good(&self) -> bool {
        self.clips.iter().all(|clip| {
            let source = clip.sound.source.upgrade();
            source.and_then(|s| s.good_on_try()) == Some(clip.sound.on_try)
        })
    }
}

fn unheld(fader: &Fader) -> Fader {
    let Fader {
        gain,
        envelope,
        live: _,
    } = fader;
    Fader {
        gain: *gain,
        envelope: envelope.clone(),
        live: None,
    }
}

fn repeats(chain: &AudioChain) -> bool {
    let hosted = |name: &str| lumit_core::fx::builtins::audio_plugin_id(name).is_some();
    let mut on = chain.effects.iter().filter(|e| e.enabled);
    chain.graph.edges.is_empty() && !on.any(|e| hosted(&e.effect.match_name))
}

/// Bake every node rack in `racked` that has to hear its whole input, in node
/// order, over that input, and play the result on the node in place of its
/// clips and its inputs. The rack's own [`lumit_audio::plan::PlanRack`] is in
/// `plan` until then, so mixing its input mixes only what feeds it.
pub(super) fn bake_all(
    mut plan: MixPlan,
    racked: &[Racked],
    rate: u32,
    offline: bool,
    bakes: &mut RackBakes,
    cancel: &AtomicBool,
) -> Result<MixPlan, Cancelled> {
    let mut kept: Vec<KeptWhole> = Vec::new();
    for rack in racked.iter().filter(|r| r.whole) {
        match bake_one(&plan, rack, racked, rate, offline, bakes, cancel) {
            Ok(whole) => {
                plan = replace(plan, rack.node, &whole.baked, whole.key.start_frame);
                kept.push(whole);
            }
            Err(Cancelled) => {
                bakes.whole.extend(kept);
                return Err(Cancelled);
            }
        }
    }
    bakes.whole = kept;
    Ok(plan)
}

fn bake_one(
    plan: &MixPlan,
    rack: &Racked,
    racked: &[Racked],
    rate: u32,
    offline: bool,
    bakes: &mut RackBakes,
    cancel: &AtomicBool,
) -> Result<KeptWhole, Cancelled> {
    let stopped = || cancel.load(Ordering::Relaxed);
    let (node, chain) = (rack.node, Arc::clone(&rack.chain));
    let feeds = feeders(plan, node, true);
    let span = plan
        .clips
        .iter()
        .filter(|c| !c.silent && c.node != NONE)
        .filter(|c| feeds.get(usize::from(c.node)).copied().unwrap_or(false))
        .map(|c| (c.start_frame, c.start_frame + c.len as i64))
        .fold(None, |acc: Option<(i64, i64)>, (a, b)| {
            Some(acc.map_or((a, b), |(lo, hi)| (lo.min(a), hi.max(b))))
        });
    let Some((lo, hi)) = span else {
        let key = WholeKey {
            chain,
            rate,
            start_frame: 0,
            heard: [0; 32],
        };
        return Ok(KeptWhole {
            key,
            fed: None,
            baked: None,
        });
    };
    let lo = lo.max(0);
    let sounds = hi.max(lo) - lo;
    let second = i64::from(rate);
    let mut upstream = plan.nodes.iter().zip(&feeds).take(node);
    let rings = upstream.any(|(n, feeds)| *feeds && n.rack.is_some());
    let end = if rings { plan.total_frames as i64 } else { 0 };
    let frames = (sounds + second).max(end - lo) as usize;
    let reaches = feeders(plan, node, false);
    let fed = Fed::of(plan, node, &reaches, racked, frames, offline);
    let held = bakes.whole.iter().position(|w| {
        fed.is_some()
            && w.fed == fed
            && w.key.chain == chain
            && (w.key.rate, w.key.start_frame) == (rate, lo)
    });
    if let Some(at) = held {
        let KeptWhole { key, baked, .. } = bakes.whole.swap_remove(at);
        let key = WholeKey { chain, ..key };
        return Ok(KeptWhole { key, fed, baked });
    }
    let mut feeding = plan.clone();
    feeding.clips.retain(|c| {
        let reaches = reaches.get(usize::from(c.node));
        reaches.copied().unwrap_or(false)
    });
    let mut input = vec![0.0f32; frames * 2];
    let mut work = MixWork::new(rate);
    let mut racks = RackPuller::new(rate, offline);
    let mut missed = 0;
    let mut at = lo as usize;
    for chunk in input.chunks_mut(STEP_FRAMES * 2) {
        if stopped() {
            return Err(Cancelled);
        }
        let n = chunk.len() / 2;
        feeding.warm(at, at + n + rate as usize);
        missed += feeding.mix_block(at, chunk, &mut work, &mut racks, None, Some(node as u16));
        at += n;
    }
    let fed = fed.filter(|fed| missed + racks.missed == 0 && fed.still_good());
    let loud = input.iter().rposition(|s| s.abs() > QUIET).unwrap_or(0) / 2;
    input.truncate(frames.min(loud.max(sounds as usize) + rate as usize) * 2);
    let heard = fingerprint(&input);
    let key = WholeKey {
        chain,
        rate,
        start_frame: lo,
        heard,
    };
    if let Some(at) = bakes.whole.iter().position(|w| w.key == key) {
        let baked = bakes.whole.swap_remove(at).baked;
        return Ok(KeptWhole { key, fed, baked });
    }
    let baked = chain_bake_until(&key.chain, &input, lo, rate, offline, cancel);
    if stopped() {
        return Err(Cancelled);
    }
    let (samples, latency) = baked.unwrap_or((input, 0));
    let source = Source::whole(Arc::new(lumit_media::audio::AudioBuffer { rate, samples }));
    Ok(KeptWhole {
        key,
        fed,
        baked: Some((source, latency)),
    })
}

fn replace(mut plan: MixPlan, node: usize, baked: &Baked, start_frame: i64) -> MixPlan {
    let n = node as u16;
    plan.clips.retain(|c| c.node != n);
    for other in &mut plan.nodes {
        if other.out == Some(n) {
            other.out_on = false;
        }
        for send in other.sends.iter_mut().filter(|s| s.to == n) {
            send.on = false;
        }
    }
    if let Some(r) = plan.nodes.get_mut(node).and_then(|x| x.rack.take()) {
        if usize::from(r) < plan.racks.len() {
            plan.racks.remove(usize::from(r));
        }
        for other in &mut plan.nodes {
            if let Some(o) = other.rack.as_mut().filter(|o| **o > r) {
                *o -= 1;
            }
        }
    }
    if let Some((source, latency)) = baked {
        let len = source.frames().unwrap_or(0);
        plan.clips.push(PlacedClip {
            source: Arc::clone(source),
            start_frame: start_frame - i64::from(*latency),
            src_start: 0,
            len,
            gain: [1.0, 1.0],
            envelope: None,
            node: n,
            silent: false,
        });
    }
    let total = plan.total_frames;
    let fallback = plan.clips.clone();
    plan.finish()
        .unwrap_or_else(|_| super::graph::unrouted(fallback, total))
}

/// Which nodes' sound reaches node `n`'s input: those feeding it, those feeding
/// them, the keys of their ducks and `n` itself; with `own_duck` `n`'s key too.
fn feeders(plan: &MixPlan, n: usize, own_duck: bool) -> Vec<bool> {
    let feeds = |m: usize, to: usize| {
        plan.nodes.get(m).is_some_and(|from| {
            from.out.map(usize::from) == Some(to)
                || from.sends.iter().any(|s| usize::from(s.to) == to)
        })
    };
    let mut needed = vec![false; plan.nodes.len().max(n + 1)];
    needed[n] = true;
    for m in (0..n).rev() {
        needed[m] = (m + 1..=n).any(|k| {
            needed[k]
                && (feeds(m, k)
                    || plan
                        .nodes
                        .get(k)
                        .filter(|_| own_duck || k < n)
                        .and_then(|x| x.duck)
                        .is_some_and(|d| usize::from(d.key) == m))
        });
    }
    needed
}

fn fingerprint(samples: &[f32]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    let mut bytes = Vec::with_capacity(samples.len().min(1 << 14) * 4);
    for chunk in samples.chunks(1 << 14) {
        bytes.clear();
        for s in chunk {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        h.update(&bytes);
    }
    *h.finalize().as_bytes()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

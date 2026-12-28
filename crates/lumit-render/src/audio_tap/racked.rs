use std::cell::Cell;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};

use lumit_audio::plan::{Fader, MixPlan};
use lumit_core::fx::registry::installed::Definition;
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use super::ranges::{lock, Kept};
use super::{fingerprint, DocumentAudio, CACHE_ONLY, TAP_RATE};
use crate::mix::graph::build_graph;
use crate::mix::jobs::{expressed, AudioChain, AudioJob};
use crate::mix::live::RackBakes;
use crate::mix::render::{render, stem, MixRange};

pub(super) type Strip = (Option<Uuid>, Option<Uuid>);

pub(super) type Slot = Arc<OnceLock<Option<Arc<Vec<f32>>>>>;

const MIX_BYTES: usize = 128 * 1024 * 1024;

static MIXES: Mutex<Kept<u64, Slot>> = Mutex::new(Kept { used: Vec::new() });

fn chains(job: &AudioJob) -> impl Iterator<Item = &Arc<AudioChain>> {
    let carried = job.carriers.iter().filter_map(|c| c.chain.as_ref());
    job.clip_chain.iter().chain(&job.chain).chain(carried)
}

pub(super) fn racked(jobs: &[&AudioJob]) -> bool {
    jobs.iter().any(|job| chains(job).next().is_some())
}

pub(super) fn without_racks(job: &mut AudioJob) {
    job.chain = None;
    job.clip_chain = None;
    for c in &mut job.carriers {
        c.chain = None;
    }
}

pub(super) fn hash<'j>(jobs: impl Iterator<Item = &'j AudioJob>, h: &mut blake3::Hasher) {
    let mut seen: Vec<*const AudioChain> = Vec::new();
    for chain in jobs.flat_map(chains) {
        let this = Arc::as_ptr(chain);
        if let Some(at) = seen.iter().position(|c| *c == this) {
            h.update(&at.to_le_bytes());
            continue;
        }
        if seen.is_empty() {
            h.update(&crate::voice::stamp().to_le_bytes());
        }
        seen.push(this);
        hash_chain(chain, h);
    }
}

fn hash_chain(chain: &AudioChain, h: &mut blake3::Hasher) {
    use lumit_core::graph::{InputRef, NodeRef};
    let sounding: Vec<_> = chain
        .effects
        .iter()
        .filter(|e| e.enabled && lumit_core::fx::builtins::is_audio_effect(&e.effect.match_name))
        .collect();
    let routes = chain
        .layer_audio_routes()
        .map(|routes| (routes.layout, &routes.sidechains));
    let clocks = (chain.offset_s, chain.base_s, chain.clock_s);
    h.update(format!("{:?}", (&sounding, routes, clocks, chain.beat_grid())).as_bytes());
    for e in &sounding {
        let there = Definition::get(&e.effect.match_name).is_some();
        h.update(&[u8::from(there)]);
    }
    let wired = chain.graph.edges.iter().any(|edge| {
        matches!(&edge.to, InputRef::Param { node: NodeRef::Effect(id), .. }
            if sounding.iter().any(|e| e.id == *id))
    });
    if wired {
        h.update(format!("{:?}", chain.graph).as_bytes());
        if let Some(tap) = chain.tap(0.0) {
            let heard = fingerprint(&chain.doc, tap.comp, tap.jobs().iter(), true);
            h.update(&heard.to_le_bytes());
        }
    }
    if expressed(&chain.effects) || (wired && expressed(&chain.graph.nodes)) {
        h.update(&super::project_digest(&chain.doc));
    }
}

fn desk(doc: &Arc<Document>, comp: &Composition, (layer, clip): Strip) -> Option<Arc<MixPlan>> {
    let mut jobs = crate::headless::AudioJobsBuilder::new().audio_jobs(doc, comp);
    if clip.is_some() {
        jobs.retain(|job| job.clip == clip && layer.is_none_or(|id| job.layer == id));
    }
    let (mut plan, info) = build_graph(
        doc,
        comp,
        jobs,
        &|job| Some(crate::mix::waveform::source(&job.sound)),
        TAP_RATE,
        comp.duration.0.to_f64(),
        &mut RackBakes::default(),
        None,
        true,
        &AtomicBool::new(false),
        layer,
    )
    .ok()?;
    for node in &mut plan.nodes {
        node.duck = None;
    }
    let plan = match layer {
        Some(layer) => stem(&plan, info.node_of(layer)?)?,
        None => {
            plan.master = Fader::default();
            plan.ceiling = f32::MAX;
            plan
        }
    };
    Some(Arc::new(plan))
}

pub(super) struct Blocks<'t> {
    tap: &'t DocumentAudio<'t>,
    strip: Strip,
    jobs: &'t [&'t AudioJob],
    at: i64,
    last: i64,
    run: Option<MixRange>,
    heard: &'t Cell<bool>,
}

impl Iterator for Blocks<'_> {
    type Item = Vec<f32>;

    fn next(&mut self) -> Option<Vec<f32>> {
        if self.at >= self.last {
            return None;
        }
        let first = self.at;
        if let Some(run) = &mut self.run {
            let read = run.read(usize::MAX, &AtomicBool::new(false));
            let mut mixed = read.ok()??.to_vec();
            self.at += (mixed.len() / 2) as i64;
            self.heard.set(true);
            if self.strip == (None, None) {
                self.tap.master(&mut mixed, first);
            }
            return Some(lumit_audio::mix::downmix_to_mono(&mixed));
        }
        let block = (lumit_audio::stream::BLOCK_SECONDS * TAP_RATE as usize) as i64;
        self.at = first.saturating_add(block).min(self.last);
        let mixed = self.tap.dry(self.strip, self.jobs, first, self.at);
        Some(match mixed {
            Some(samples) => {
                self.heard.set(true);
                lumit_audio::mix::downmix_to_mono(&samples)
            }
            None => vec![0.0; (self.at - first) as usize],
        })
    }
}

impl DocumentAudio<'_> {
    pub(super) fn print(&self, jobs: &[&AudioJob], master: bool) -> u64 {
        let own = fingerprint(self.doc, self.comp, jobs.iter().copied(), master);
        let mut layers = self.comp.layers.iter();
        if racked(jobs) && layers.any(|l| !l.audio_routes.sidechains.is_empty()) {
            let all = fingerprint(self.doc, self.comp, self.jobs().iter(), false);
            return own ^ all.rotate_left(1);
        }
        own
    }

    pub(super) fn blocks<'t>(
        &'t self,
        strip: Strip,
        jobs: &'t [&'t AudioJob],
        (first, last): (i64, i64),
        heard: &'t Cell<bool>,
    ) -> Blocks<'t> {
        let run = racked(jobs)
            .then(|| desk(self.doc, self.comp, strip))
            .flatten()
            .map(|plan| {
                let frames = last.saturating_sub(first).max(0) as usize;
                MixRange::new(plan, TAP_RATE, false, first.max(0) as usize, frames)
            });
        Blocks {
            tap: self,
            strip,
            jobs,
            at: first,
            last,
            run,
            heard,
        }
    }

    pub(super) fn sum(
        &self,
        strip: Strip,
        jobs: &[&AudioJob],
        first: i64,
        last: i64,
    ) -> Option<Vec<f32>> {
        if last <= first {
            return None;
        }
        if !racked(jobs) {
            return self.dry(strip, jobs, first, last);
        }
        let Some(whole) = self.mixed(strip, jobs)? else {
            return self.dry(strip, jobs, first, last);
        };
        let mut out = vec![0.0; usize::try_from(last.checked_sub(first)?).ok()? * 2];
        let from = first.max(0);
        let to = last.min((whole.len() / 2) as i64);
        if to > from {
            let at = (from - first) as usize * 2;
            let sound = &whole[from as usize * 2..to as usize * 2];
            out[at..at + sound.len()].copy_from_slice(sound);
        }
        if strip == (None, None) {
            self.master(&mut out, first);
        }
        Some(out)
    }

    fn mixed(&self, strip: Strip, jobs: &[&AudioJob]) -> Option<Option<Arc<Vec<f32>>>> {
        let held = lock(&self.racked)
            .iter()
            .find(|(s, _)| *s == strip)
            .cloned();
        let slot = if let Some((_, slot)) = held {
            slot
        } else {
            let mut h = blake3::Hasher::new();
            h.update(format!("{strip:?}").as_bytes());
            h.update(&self.print(jobs, false).to_le_bytes());
            let mut name = [0u8; 8];
            name.copy_from_slice(&h.finalize().as_bytes()[..8]);
            let name = u64::from_le_bytes(name);
            let mut mixes = lock(&MIXES);
            let slot = match mixes.get(&name) {
                Some(slot) => slot,
                None if CACHE_ONLY.get() => return None,
                None => {
                    let slot = Slot::default();
                    mixes.used.push((name, Arc::clone(&slot)));
                    slot
                }
            };
            drop(mixes);
            lock(&self.racked).push((strip, Arc::clone(&slot)));
            slot
        };
        if CACHE_ONLY.get() {
            return slot.get().cloned();
        }
        let whole = slot
            .get_or_init(|| {
                let plan = desk(self.doc, self.comp, strip)?;
                Some(Arc::new(render(plan, TAP_RATE, false, &mut |_| {})))
            })
            .clone();
        lock(&MIXES).trim(MIX_BYTES, |slot| {
            let held = slot.get().and_then(Option::as_ref);
            held.map_or(0, |mix| mix.len() * std::mem::size_of::<f32>())
        });
        Some(whole)
    }

    fn dry(&self, strip: Strip, jobs: &[&AudioJob], first: i64, last: i64) -> Option<Vec<f32>> {
        let window = usize::try_from(last.checked_sub(first)?).ok()?;
        if window == 0 {
            return None;
        }
        let sound = |job: &AudioJob| crate::mix::waveform::source(&job.sound);
        let pieces = if CACHE_ONLY.get() {
            crate::mix::window::decoded_pieces(jobs, first, last, TAP_RATE, &sound)?
        } else {
            crate::mix::window::pieces(jobs, first, last, TAP_RATE, &sound)
        };
        let placed: Vec<_> = pieces.iter().map(|p| p.placed(first)).collect();
        if placed.is_empty() {
            return None;
        }
        let mut mixed = lumit_audio::mix::sum_stereo(&placed, window);
        if strip == (None, None) {
            self.master(&mut mixed, first);
        }
        Some(mixed)
    }

    fn master(&self, mixed: &mut [f32], first: i64) {
        const STRIDE: usize = TAP_RATE as usize / 100;
        const CEILING: f32 = lumit_audio::mix::MASTER_CEILING;
        if self.comp.master_keys.is_none() {
            let gain = lumit_audio::mix::db_to_gain(self.comp.master_volume_db);
            for s in mixed {
                *s = (*s * gain).clamp(-CEILING, CEILING);
            }
            return;
        }
        let level = self.comp.master_level();
        let gain = |frame: usize| {
            let t = (first + frame as i64) as f64 / f64::from(TAP_RATE);
            lumit_audio::mix::db_to_gain(level.value_at(t))
        };
        for (step, run) in mixed.chunks_mut(STRIDE * 2).enumerate() {
            let (a, b) = (gain(step * STRIDE), gain((step + 1) * STRIDE));
            for (i, frame) in run.chunks_mut(2).enumerate() {
                let g = a + (b - a) * i as f32 / STRIDE as f32;
                for s in frame {
                    *s = (*s * g).clamp(-CEILING, CEILING);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

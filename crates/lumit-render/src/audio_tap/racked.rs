use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use lumit_core::fx::drivers::audio_level::{heard_by, LISTENERS};
use lumit_core::fx::drivers::frequency_band;
use lumit_core::fx::registry::installed::Definition;
use lumit_core::graph::{InputRef, LayerGraph, NodeRef};
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use super::{DocumentAudio, TAP_RATE};
use crate::headless::AudioJobsBuilder;
use crate::mix::graph::build_graph;
use crate::mix::jobs::{expressed, AudioChain, AudioJob};
use crate::mix::live::RackBakes;
use crate::mix::render::{stem, MixRange};

fn chains(job: &AudioJob) -> impl Iterator<Item = &Arc<AudioChain>> {
    let carried = job.carriers.iter().filter_map(|c| c.chain.as_ref());
    job.clip_chain.iter().chain(&job.chain).chain(carried)
}

pub(super) fn racked(jobs: &[AudioJob]) -> bool {
    jobs.iter().any(|job| chains(job).next().is_some())
}

pub(super) fn listens(jobs: &[AudioJob]) -> bool {
    jobs.iter().any(|job| {
        let carried = job.carriers.iter().any(|c| c.driven.is_some());
        job.driven.is_some() || carried || chains(job).any(|chain| chain.hears())
    })
}

pub(super) fn plain(job: &mut AudioJob) {
    (job.driven, job.chain, job.clip_chain) = (None, None, None);
    for c in &mut job.carriers {
        (c.driven, c.chain) = (None, None);
    }
}

pub(super) fn fingerprint(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: Option<Uuid>,
    jobs: &[AudioJob],
) -> u64 {
    let mut h = blake3::Hasher::new();
    feed(&mut h, doc, comp, jobs, layer.is_none());
    if racked(jobs)
        && comp
            .layers
            .iter()
            .any(|l| !l.audio_routes.sidechains.is_empty())
    {
        for l in &comp.layers {
            let desk = (l.id, l.switches.audible, l.switches.solo, &l.audio_routes);
            h.update(format!("{desk:?}").as_bytes());
        }
        feed(
            &mut h,
            doc,
            comp,
            &AudioJobsBuilder::on_desk(doc, comp, layer),
            false,
        );
    }
    let mut first = [0u8; 8];
    first.copy_from_slice(&h.finalize().as_bytes()[..8]);
    u64::from_le_bytes(first)
}

fn feed(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    jobs: &[AudioJob],
    master: bool,
) {
    h.update(&super::fingerprint(doc, comp, jobs, master).to_le_bytes());
    let mut seen: Vec<*const AudioChain> = Vec::new();
    for chain in jobs.iter().flat_map(chains) {
        let this = Arc::as_ptr(chain);
        if let Some(at) = seen.iter().position(|c| *c == this) {
            h.update(&at.to_le_bytes());
            continue;
        }
        if seen.is_empty() {
            h.update(&crate::voice::stamp().to_le_bytes());
        }
        seen.push(this);
        feed_chain(h, chain);
    }
}

fn feed_chain(h: &mut blake3::Hasher, chain: &AudioChain) {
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
            feed_ears(h, &tap, &chain.graph, true);
        }
    }
    if expressed(&chain.effects) || (wired && expressed(&chain.graph.nodes)) {
        h.update(&super::project_digest(&chain.doc));
    }
}

pub(super) fn feed_ears(
    h: &mut blake3::Hasher,
    tap: &DocumentAudio<'_>,
    graph: &LayerGraph,
    alone: bool,
) {
    let ears = graph.nodes.iter();
    for ear in ears.filter(|n| LISTENERS.contains(&n.effect.match_name.as_str())) {
        if ear.effect.match_name == frequency_band::MATCH_NAME {
            let (name, _) = tap.strip_of(heard_by(ear), None);
            h.update(&name.to_le_bytes());
        } else if alone {
            let mix = super::fingerprint(tap.doc, tap.comp, tap.jobs(), true);
            h.update(&mix.to_le_bytes());
        }
    }
}

pub(super) fn run(
    doc: &Arc<Document>,
    comp: &Composition,
    (layer, clip): (Option<Uuid>, Option<Uuid>),
    first: usize,
    frames: usize,
) -> Option<MixRange> {
    let mut jobs = AudioJobsBuilder::on_desk(doc, comp, layer);
    if clip.is_some() {
        jobs.retain(|job| job.clip == clip || layer.is_some_and(|id| job.layer != id));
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
    plan.ceiling = lumit_audio::mix::MASTER_CEILING;
    let plan = match layer {
        Some(layer) => stem(&plan, info.node_of(layer)?)?,
        None => plan,
    };
    Some(MixRange::new(
        Arc::new(plan),
        TAP_RATE,
        false,
        first,
        frames,
    ))
}

#[cfg(test)]
mod tests;

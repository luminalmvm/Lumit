use std::sync::Arc;

use lumit_core::comp_graph::{CompGraph, GraphNode};
use lumit_core::fx::drivers::{
    audio_level::{heard_by, LISTENERS},
    frequency_band,
};
use lumit_core::fx::effects::audio_spectrum::MATCH_NAME;
use lumit_core::model::{Composition, Document, EffectInstance, EffectNamespace, Layer};
use uuid::Uuid;

use super::{feed_f64, SourceStamper};

pub(super) fn is_spectrum(e: &EffectInstance) -> bool {
    e.effect.namespace == EffectNamespace::Builtin && e.effect.match_name == MATCH_NAME
}

fn hears(e: &EffectInstance) -> bool {
    is_spectrum(e)
        || e.effect.namespace == EffectNamespace::Builtin
            && LISTENERS.contains(&e.effect.match_name.as_str())
}

pub(super) fn feed_clock(h: &mut blake3::Hasher, comp: &Composition, t: f64) {
    feed_f64(h, comp.duration.0.to_f64());
    feed_f64(h, comp.frame_rate.fps());
    feed_f64(h, t);
}

fn is_band(e: &EffectInstance) -> bool {
    e.effect.namespace == EffectNamespace::Builtin
        && e.effect.match_name == frequency_band::MATCH_NAME
}

pub(super) fn sound_of(
    doc: &Arc<Document>,
    comp: &Composition,
    e: &EffectInstance,
    stamper: &dyn SourceStamper,
) -> Option<u64> {
    if is_band(e) {
        return stamper.heard_fingerprint(doc, comp, heard_by(e));
    }
    hears(e).then(|| stamper.mix_fingerprint(doc, comp))?
}

pub(super) fn feed(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: Option<&Layer>,
    graph: &CompGraph,
    t: f64,
    stamper: &dyn SourceStamper,
) {
    let mut listeners = Vec::new();
    find(doc, graph, &mut Vec::new(), &mut listeners);
    if listeners.is_empty() {
        return;
    }
    h.update(b"host-sound/");
    let mixed = listeners.iter().any(|e| !is_band(e));
    if let Some(mix) = mixed.then(|| stamper.mix_fingerprint(doc, comp)).flatten() {
        h.update(&mix.to_le_bytes());
    }
    feed_clock(h, comp, t);
    for e in listeners {
        if let Some(id) = e.layer_ref("audio") {
            h.update(id.as_bytes());
        }
        if let Some(sound) = is_band(e)
            .then(|| sound_of(doc, comp, e, stamper))
            .flatten()
        {
            h.update(&sound.to_le_bytes());
        }
        if !is_spectrum(e) {
            continue;
        }
        let at = lumit_core::mask::mask_index_for_path_param(
            layer.map_or(&[][..], |l| &l.masks[..]),
            e.mask_ref("path"),
            true,
        );
        h.update(b"host-mask/");
        h.update(&at.map_or(u32::MAX, |i| i as u32).to_le_bytes());
    }
}

fn find<'a>(
    doc: &'a Document,
    graph: &'a CompGraph,
    inside: &mut Vec<Uuid>,
    listeners: &mut Vec<&'a EffectInstance>,
) {
    for node in &graph.nodes {
        let GraphNode::Fx(e) = node else { continue };
        if !e.enabled || e.effect.namespace != EffectNamespace::Builtin {
            continue;
        }
        if hears(e) {
            listeners.push(e);
        }
        if e.effect.match_name != lumit_core::comp_graph::NODE_GRAPH {
            continue;
        }
        let Some(id) = lumit_core::fx::effects::node_graph::comp_of(e)
            .filter(|id| !lumit_core::nesting::stops(inside, id))
        else {
            continue;
        };
        if let Some(inner) = doc.comp(id).and_then(|c| c.graph.as_ref()) {
            inside.push(id);
            find(doc, inner, inside, listeners);
            inside.pop();
        }
    }
}

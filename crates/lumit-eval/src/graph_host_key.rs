use std::sync::Arc;

use lumit_core::comp_graph::{CompGraph, GraphNode};
use lumit_core::fx::effects::sprite_flare::in_graph::lit_by_mask;
use lumit_core::model::{Composition, Document, EffectInstance, EffectNamespace, Layer};
use uuid::Uuid;

use super::{feed_f64, matte::feed_masks, SourceStamper};

pub(super) fn hears(e: &EffectInstance) -> bool {
    e.effect.namespace == EffectNamespace::Builtin
        && matches!(
            e.effect.match_name.as_str(),
            "audio_level" | "beat_trigger" | "audio_spectrum"
        )
}

pub(super) fn feed_sound(
    h: &mut blake3::Hasher,
    e: &EffectInstance,
    comp: &Composition,
    mix: Option<u64>,
    t: f64,
) {
    let Some(mix) = mix else { return };
    h.update(&mix.to_le_bytes());
    if e.effect.match_name == "audio_spectrum" {
        feed_f64(h, comp.duration.0.to_f64());
        feed_f64(h, comp.frame_rate.fps());
        let moves =
            lumit_core::fx::builtins::def("audio_spectrum").is_some_and(|d| d.moves_with_time(e));
        if !moves {
            return;
        }
    }
    feed_f64(h, t);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_graph_host(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: Option<&Layer>,
    graph: &CompGraph,
    t: f64,
    (graph_lt, lt): (f64, f64),
    stamper: &dyn SourceStamper,
) {
    let mut mix = None;
    let mut follows = false;
    let mut feed = |e: &EffectInstance| {
        if hears(e) {
            h.update(b"host-sound/");
            let mix = *mix.get_or_insert_with(|| stamper.mix_fingerprint(doc, comp));
            feed_sound(h, e, comp, mix, t);
            if let Some(id) = e.layer_ref("audio") {
                h.update(id.as_bytes());
            }
        }
        let (Some(layer), Some(schema)) = (
            layer,
            lumit_core::fx::builtins::schema(&e.effect.match_name),
        ) else {
            return;
        };
        for (param, self_default) in schema.mask_paths() {
            follows = true;
            let at = lumit_core::mask::mask_index_for_path_param(
                &layer.masks,
                e.mask_ref(param),
                self_default,
            );
            h.update(b"host-mask/");
            h.update(&at.map_or(u32::MAX, |i| i as u32).to_le_bytes());
        }
        if lit_by_mask(e) && comp.motion_blur.enabled && layer.switches.motion_blur {
            h.update(b"flare-time");
            feed_f64(h, graph_lt);
        }
    };
    each_box(doc, graph, &mut Vec::new(), &mut feed);
    if let Some(layer) = layer.filter(|_| follows && graph_lt != lt) {
        feed_masks(h, layer, graph_lt);
    }
}

fn each_box(
    doc: &Document,
    graph: &CompGraph,
    inside: &mut Vec<Uuid>,
    feed: &mut dyn FnMut(&EffectInstance),
) {
    for node in &graph.nodes {
        let GraphNode::Fx(e) = node else { continue };
        if !e.enabled {
            continue;
        }
        feed(e);
        let named = (e.effect.match_name == lumit_core::comp_graph::NODE_GRAPH)
            .then(|| lumit_core::fx::effects::node_graph::comp_of(e))
            .flatten()
            .filter(|id| !inside.contains(id));
        let Some(id) = named else { continue };
        if let Some(inner) = doc.comp(id).and_then(|c| c.graph.as_ref()) {
            inside.push(id);
            each_box(doc, inner, inside, feed);
            inside.pop();
        }
    }
}

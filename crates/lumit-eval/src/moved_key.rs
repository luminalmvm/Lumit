use lumit_core::fx::temporal::{stack_flow_wants, FlowWant};
use lumit_core::group::retime::GroupClocks;
use lumit_core::model::{Composition, Document, Layer, LayerKind};
use lumit_core::sequence::ClipSource;
use uuid::Uuid;

fn feed(h: &mut blake3::Hasher, (now, then): (f64, f64)) {
    let moved = ((then - now) * 1e6).round();
    h.update(&(moved as i64).to_le_bytes());
}

pub(super) fn sides(layer: &Layer) -> Vec<i32> {
    stack_flow_wants(&layer.effects, layer.switches.fx)
        .into_iter()
        .filter(|(_, want)| *want == FlowWant::Full)
        .flat_map(|(o, _)| [o, -o])
        .collect()
}

pub(super) fn feed_layers(
    h: &mut blake3::Hasher,
    doc: &Document,
    comp: &Composition,
    layers: &[Layer],
    (now, then): (f64, f64),
    visited: &mut Vec<Uuid>,
) {
    let clocks = GroupClocks::new(comp);
    feed(h, (now, then));
    for l in layers.iter().filter(|l| !l.audio_only) {
        let at = |t| clocks.local_time(l, t);
        feed_layer(h, doc, l, (at(now), at(then)), visited);
    }
}

pub(super) fn feed_layer(
    h: &mut blake3::Hasher,
    doc: &Document,
    layer: &Layer,
    (now, then): (f64, f64),
    visited: &mut Vec<Uuid>,
) {
    let mut within = |id: &Uuid, at: &dyn Fn(&Composition, f64) -> f64| {
        let Some(nested) = doc
            .comp(*id)
            .filter(|_| !crate::key_memo::seen(visited, id))
        else {
            return;
        };
        visited.push(*id);
        let times = (at(nested, now), at(nested, then));
        feed_layers(h, doc, nested, &nested.layers, times, visited);
        visited.pop();
    };
    match &layer.kind {
        LayerKind::Footage { .. } => {
            feed(h, (layer.source_time_at(now), layer.source_time_at(then)));
        }
        LayerKind::Precomp { comp } => within(comp, &|nested, lt| {
            lumit_core::model::nested_source_time(layer, nested, lt)
        }),
        LayerKind::Sequence { clips } => {
            for clip in clips.iter().filter(|c| c.contains(now)) {
                match &clip.source {
                    ClipSource::Comp(comp) => {
                        within(comp, &|nested, lt| clip.nested_time(nested, lt));
                    }
                    ClipSource::Footage(_) => {
                        feed(h, (clip.held_source_time(now), clip.held_source_time(then)))
                    }
                    ClipSource::Solid(_) => {}
                }
            }
        }
        _ => {}
    }
}

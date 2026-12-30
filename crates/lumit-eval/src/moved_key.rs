use lumit_core::comp_graph::GraphNode;
use lumit_core::fx::effects::node_graph;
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

fn reads(comp: &Composition) -> impl Iterator<Item = Uuid> + '_ {
    let nodes = comp.graph.iter().flat_map(|graph| &graph.nodes);
    nodes.filter_map(|node| match node {
        GraphNode::Read { item, .. } => Some(*item),
        GraphNode::Input { input, .. } => input.preview,
        _ => None,
    })
}

pub(super) fn feed_reads(
    h: &mut blake3::Hasher,
    doc: &Document,
    read: impl Iterator<Item = Uuid>,
    times: (f64, f64),
    visited: &mut Vec<Uuid>,
) {
    feed(h, times);
    let read: Vec<Uuid> = read.collect();
    for id in read {
        feed_comp(h, doc, &id, |_| times, visited);
    }
}

fn feed_comp(
    h: &mut blake3::Hasher,
    doc: &Document,
    id: &Uuid,
    times: impl Fn(&Composition) -> (f64, f64),
    visited: &mut Vec<Uuid>,
) {
    let Some(nested) = doc.comp(*id) else {
        return;
    };
    if crate::key_memo::seen(visited, id) {
        return;
    }
    visited.push(*id);
    feed_layers(h, doc, nested, &nested.layers, times(nested), visited);
    visited.pop();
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
    feed_reads(h, doc, reads(comp), (now, then), visited);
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
    feed(h, (now, then));
    for graph in layer.effects.iter().filter_map(node_graph::comp_of) {
        feed_comp(h, doc, &graph, |_| (now, then), visited);
    }
    let mut within = |h: &mut blake3::Hasher, id: &Uuid, at: &dyn Fn(&Composition, f64) -> f64| {
        let times = |nested: &Composition| (at(nested, now), at(nested, then));
        feed_comp(h, doc, id, times, visited);
    };
    match &layer.kind {
        LayerKind::Footage { .. } => {
            feed(h, (layer.source_time_at(now), layer.source_time_at(then)));
        }
        LayerKind::Precomp { comp } => within(h, comp, &|nested, lt| {
            lumit_core::model::nested_source_time(layer, nested, lt)
        }),
        LayerKind::Sequence { clips } => {
            for clip in clips.iter().filter(|c| c.contains(now)) {
                match &clip.source {
                    ClipSource::Comp(comp) => {
                        within(h, comp, &|nested, lt| clip.nested_time(nested, lt));
                    }
                    ClipSource::Footage(_) => {
                        feed(h, (clip.held_source_time(now), clip.held_source_time(then)))
                    }
                    ClipSource::Solid(_) | ClipSource::Adjustment => {}
                }
            }
        }
        _ => {}
    }
}

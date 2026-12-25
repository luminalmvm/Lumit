use std::collections::HashSet;

use uuid::Uuid;

use super::{Composition, Document, EffectInstance, Layer, LayerKind};
use crate::comp_graph::{GraphNode, NODE_GRAPH};
use crate::fx::effects::{node_graph, template};
use crate::sequence::{Clip, ClipSource};

impl Document {
    #[must_use]
    pub fn used_items(&self) -> HashSet<Uuid> {
        self.comps().flat_map(placed).collect()
    }
}

pub(super) fn placed(comp: &Composition) -> impl Iterator<Item = Uuid> + '_ {
    let nodes = comp.graph.iter().flat_map(|graph| &graph.nodes);
    let read = nodes.clone().filter_map(|node| match node {
        GraphNode::Read { item, .. } => Some(*item),
        _ => None,
    });
    let boxes = nodes.filter_map(|node| match node {
        GraphNode::Fx(inst) => Some(inst),
        _ => None,
    });
    let headers = comp.groups.iter().flat_map(|group| &group.effects);
    let worn = comp.layers.iter().flat_map(|layer| &layer.effects);
    let applied = worn.chain(headers).chain(boxes).filter_map(applied);
    let pictures = comp.effects().flat_map(template::pictures);
    let layers = comp.layers.iter().flat_map(named);
    (layers.chain(applied).chain(read)).chain(pictures.map(|(_, item)| item))
}

fn applied(inst: &EffectInstance) -> Option<Uuid> {
    if inst.effect.match_name == NODE_GRAPH {
        node_graph::comp_of(inst)
    } else {
        None
    }
}

pub(super) fn named(layer: &Layer) -> impl Iterator<Item = Uuid> + '_ {
    let one = match &layer.kind {
        LayerKind::Footage { item } | LayerKind::Model { item, .. } => Some(*item),
        LayerKind::Solid { def } => Some(*def),
        LayerKind::Precomp { comp } => Some(*comp),
        LayerKind::Sequence { .. }
        | LayerKind::Text { .. }
        | LayerKind::Shape { .. }
        | LayerKind::Camera { .. }
        | LayerKind::Light { .. }
        | LayerKind::Mesh { .. }
        | LayerKind::Adjustment
        | LayerKind::Null => None,
    };
    let clips = match &layer.kind {
        LayerKind::Sequence { clips } => clips.as_slice(),
        _ => &[],
    };
    let sources = clips.iter().flat_map(Clip::sources).map(ClipSource::id);
    one.into_iter().chain(sources)
}

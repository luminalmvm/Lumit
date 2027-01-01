use super::{Composition, Document, EffectInstance, Layer, LayerKind, ProjectItem};
use crate::comp_graph::{CompGraph, GraphNode, NODE_GRAPH};
use crate::fx::effects::template;
use crate::sequence::{Clip, ClipSource};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reference {
    Placement(Option<Uuid>),
    Dependency,
    Applied { enabled: bool },
    Preview,
    Footage,
    Asset,
}

impl Reference {
    pub(crate) fn may_be_comp(self) -> bool {
        !matches!(self, Self::Asset | Self::Footage)
    }

    fn feeds_picture(self) -> bool {
        matches!(self, Self::Applied { .. })
    }
}

pub(crate) type Edge = (Uuid, Reference);

pub(crate) fn applied(inst: &EffectInstance) -> Option<Edge> {
    if inst.effect.match_name != NODE_GRAPH {
        return None;
    }
    crate::fx::effects::node_graph::comp_of(inst).map(|id| {
        (
            id,
            Reference::Applied {
                enabled: inst.enabled,
            },
        )
    })
}

fn pictures(inputs: &Option<EffectInstance>) -> impl Iterator<Item = Edge> + '_ {
    let shown = inputs.iter().flat_map(template::pictures);
    shown.map(|(_, id)| (id, Reference::Dependency))
}

pub(crate) fn inputs(inputs: &EffectInstance) -> impl Iterator<Item = Edge> + '_ {
    let shown = template::pictures(inputs).map(|(_, id)| (id, Reference::Dependency));
    applied(inputs).into_iter().chain(shown)
}

pub(crate) fn graph(graph: &CompGraph) -> impl Iterator<Item = Edge> + '_ {
    graph.nodes.iter().filter_map(|node| match node {
        GraphNode::Read { item, .. } => Some((*item, Reference::Dependency)),
        GraphNode::Input { input, .. } => input.preview.map(|id| (id, Reference::Preview)),
        GraphNode::Fx(effect) => applied(effect),
        GraphNode::Output { .. } => None,
    })
}

pub(crate) fn clip(c: &Clip) -> impl Iterator<Item = Edge> + '_ {
    let sources = c
        .sources()
        .enumerate()
        .filter_map(move |(i, source)| match source {
            ClipSource::Comp(id) if i == 0 || c.adjustment_coverage == Some(id) => {
                Some((id, Reference::Placement(c.component_link())))
            }
            ClipSource::Comp(id) => Some((id, Reference::Dependency)),
            ClipSource::Footage(id) => Some((id, Reference::Footage)),
            ClipSource::Solid(id) => Some((id, Reference::Asset)),
            ClipSource::Adjustment => None,
        });
    sources
        .chain(c.stored_effects().filter_map(applied))
        .chain(pictures(&c.inputs))
}

pub(crate) fn kind(kind: &LayerKind) -> impl Iterator<Item = Edge> + '_ {
    let (source, clips): (Option<Edge>, &[Clip]) = match kind {
        LayerKind::Precomp { comp } => (Some((*comp, Reference::Placement(None))), &[]),
        LayerKind::Sequence { clips } => (None, clips),
        LayerKind::Footage { item } => (Some((*item, Reference::Footage)), &[]),
        LayerKind::Model { item, .. } | LayerKind::Solid { def: item } => {
            (Some((*item, Reference::Asset)), &[])
        }
        LayerKind::Text { .. }
        | LayerKind::Shape { .. }
        | LayerKind::Camera { .. }
        | LayerKind::Light { .. }
        | LayerKind::Mesh { .. }
        | LayerKind::Adjustment
        | LayerKind::Null => (None, &[]),
    };
    source.into_iter().chain(clips.iter().flat_map(clip))
}

pub(crate) fn layer(layer: &Layer) -> impl Iterator<Item = Edge> + '_ {
    kind(&layer.kind)
        .chain(layer.stored_effects().filter_map(applied))
        .chain(pictures(&layer.graph_inputs))
}

pub(crate) fn references(comp: &Composition) -> impl Iterator<Item = Edge> + '_ {
    entries(comp, false)
}

fn entries(comp: &Composition, pictures: bool) -> impl Iterator<Item = Edge> + '_ {
    comp.layers
        .iter()
        .filter(move |layer| !pictures || !layer.audio_only)
        .flat_map(layer)
        .chain(
            comp.groups
                .iter()
                .flat_map(|group| &group.effects)
                .filter_map(applied),
        )
        .chain(comp.graph.iter().flat_map(graph))
}

pub(super) fn footage(doc: &Document, root: &Composition) -> Vec<Uuid> {
    let mut found = Vec::new();
    let mut named = HashSet::new();
    let mut seen = HashSet::new();
    seen.insert((root.id, false));
    let mut stack = vec![(false, entries(root, true))];
    while let Some((fed, next)) = stack.last_mut() {
        let Some((id, via)) = next.next() else {
            stack.pop();
            continue;
        };
        match via {
            Reference::Asset | Reference::Applied { enabled: false } => continue,
            Reference::Preview if *fed => continue,
            Reference::Footage => {
                if named.insert(id) {
                    found.push(id);
                }
            }
            _ if seen.insert((id, via.feeds_picture())) => match doc.item(id) {
                Some(ProjectItem::Composition(c)) => {
                    stack.push((via.feeds_picture(), entries(c, true)))
                }
                Some(ProjectItem::Footage(_)) if named.insert(id) => found.push(id),
                _ => {}
            },
            _ => {}
        }
    }
    found
}

impl Document {
    #[must_use]
    pub fn used_items(&self) -> std::collections::BTreeSet<Uuid> {
        self.comps()
            .flat_map(references)
            .map(|(item, _)| item)
            .collect()
    }

    pub fn would_nest_itself(&self, parent: Uuid, source: Uuid) -> bool {
        self.would_cycle(parent, [(source, Reference::Placement(None))])
    }

    pub fn would_cycle_layer(&self, parent: Uuid, candidate: &Layer) -> bool {
        self.would_cycle(parent, layer(candidate))
    }

    pub fn would_cycle_clips(&self, parent: Uuid, clips: &[Clip]) -> bool {
        self.would_cycle(parent, clips.iter().flat_map(clip))
    }

    pub(crate) fn would_cycle(&self, parent: Uuid, edges: impl IntoIterator<Item = Edge>) -> bool {
        let comps = |(id, edge): Edge| {
            let reach = (id, edge == Reference::Preview, edge.feeds_picture());
            edge.may_be_comp().then_some(reach)
        };
        let mut added: HashSet<_> = edges.into_iter().filter_map(comps).collect();
        if let Some(comp) = self.comp(parent).filter(|_| !added.is_empty()) {
            for held in references(comp).filter_map(comps) {
                added.remove(&held);
            }
        }
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for (root, preview, fed) in added {
            pending.push((root, fed));
            while let Some((id, fed)) = pending.pop() {
                if id == parent {
                    if !(preview && fed) {
                        return true;
                    }
                    continue;
                }
                if !seen.insert((id, fed, preview)) {
                    continue;
                }
                if let Some(comp) = self.comp(id) {
                    for (child, via) in references(comp) {
                        if via.may_be_comp() && !(fed && via == Reference::Preview) {
                            pending.push((child, via.feeds_picture()));
                        }
                    }
                }
            }
        }
        false
    }
}

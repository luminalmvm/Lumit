use super::{Clip, ClipSource};
use crate::model::{Composition, Document, LayerKind, ProjectItem};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

pub const ARTWORK: &str = "placement_artwork";

pub fn is_artwork(comp: &Composition) -> bool {
    comp.extra.get(ARTWORK).and_then(|v| v.as_bool()) == Some(true)
}

impl ProjectItem {
    pub fn is_private_artwork(&self) -> bool {
        matches!(self, Self::Composition(c) if is_artwork(c))
    }
}

impl Document {
    pub fn project_items(&self) -> impl Iterator<Item = &ProjectItem> {
        self.items.iter().filter(|item| !item.is_private_artwork())
    }

    pub fn project_roots(&self) -> impl Iterator<Item = &ProjectItem> {
        let mut filed = HashSet::new();
        for item in &self.items {
            if let ProjectItem::Folder(folder) = item {
                filed.extend(folder.children.iter().copied());
            }
        }
        self.project_items()
            .filter(move |item| !filed.contains(&item.id()))
    }

    pub fn project_compositions(&self) -> impl Iterator<Item = &Composition> {
        self.project_items().filter_map(|item| match item {
            ProjectItem::Composition(comp) => Some(comp),
            _ => None,
        })
    }

    pub fn project_composition(&self, key: &str) -> Option<&Composition> {
        Uuid::try_parse(key)
            .ok()
            .and_then(|id| self.comp(id))
            .filter(|c| !is_artwork(c))
            .or_else(|| self.project_compositions().find(|c| c.name == key))
    }
}

impl Clip {
    pub fn component_link(&self) -> Option<Uuid> {
        self.link.filter(|_| !self.linked_by_user)
    }

    pub fn shares_placement(&self, other: &Self) -> bool {
        self.id == other.id
            || (self.component_link().is_some()
                && self.component_link() == other.component_link()
                && self.source == other.source
                && self.adjustment_coverage == other.adjustment_coverage)
    }
}

enum Reference {
    Placement(Option<Uuid>),
    Dependency,
}

fn references(comp: &Composition, mut visit: impl FnMut(Uuid, Reference)) {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::fx::effects::node_graph::comp_of;
    for layer in &comp.layers {
        for effect in layer
            .effects
            .iter()
            .chain(&layer.styles)
            .chain(&layer.graph.nodes)
            .chain(&layer.graph_inputs)
        {
            if let Some(id) = comp_of(effect) {
                visit(id, Reference::Dependency);
            }
        }
        match &layer.kind {
            LayerKind::Precomp { comp } => visit(*comp, Reference::Placement(None)),
            LayerKind::Sequence { clips } => {
                for c in clips {
                    for (i, source) in c.sources().enumerate() {
                        if let ClipSource::Comp(id) = source {
                            let kind = if i == 0 || c.adjustment_coverage == Some(id) {
                                Reference::Placement(c.component_link())
                            } else {
                                Reference::Dependency
                            };
                            visit(id, kind);
                        }
                    }
                    for effect in c.effects.iter().chain(&c.transition).chain(&c.inputs) {
                        if let Some(id) = comp_of(effect) {
                            visit(id, Reference::Dependency);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for effect in comp.groups.iter().flat_map(|group| &group.effects) {
        if let Some(id) = comp_of(effect) {
            visit(id, Reference::Dependency);
        }
    }
    if let Some(graph) = &comp.graph {
        for node in &graph.nodes {
            match node {
                GraphNode::Read { item, .. } => visit(*item, Reference::Dependency),
                GraphNode::Input { input, .. } => {
                    if let Some(id) = input.preview {
                        visit(id, Reference::Dependency);
                    }
                }
                GraphNode::Fx(effect) => {
                    if let Some(id) = comp_of(effect) {
                        visit(id, Reference::Dependency);
                    }
                }
                GraphNode::Output { .. } => {}
            }
        }
    }
}

pub fn count_uses(doc: &Document, wanted: Uuid, include_dependencies: bool, limit: u32) -> u32 {
    let mut count = 0u32;
    for item in &doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let mut seen = HashSet::new();
        references(comp, |id, kind| {
            if id != wanted {
                return;
            }
            match kind {
                Reference::Placement(Some(link)) if !seen.insert(link) => return,
                Reference::Dependency if !include_dependencies => return,
                _ => {}
            }
            count = count.saturating_add(1);
        });
        if count >= limit {
            break;
        }
    }
    count
}

pub fn unused_artwork(doc: &Document) -> HashSet<Uuid> {
    let mut owned: HashMap<_, _> = doc
        .items
        .iter()
        .filter_map(|item| match item {
            ProjectItem::Composition(c) if is_artwork(c) => Some((c.id, c)),
            _ => None,
        })
        .collect();
    if owned.is_empty() {
        return HashSet::new();
    }
    let mut pending = Vec::new();
    for item in &doc.items {
        if let ProjectItem::Composition(comp) = item {
            if !is_artwork(comp) {
                references(comp, |id, _| {
                    if let Some(c) = owned.remove(&id) {
                        pending.push(c);
                    }
                });
            }
        }
    }
    while let Some(comp) = pending.pop() {
        references(comp, |id, _| {
            if let Some(c) = owned.remove(&id) {
                pending.push(c);
            }
        });
    }
    owned.into_keys().collect()
}

pub fn contains_source(doc: &Document, source: Uuid, destination: Uuid) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![source];
    while let Some(id) = pending.pop() {
        if id == destination {
            return true;
        }
        if seen.insert(id) {
            if let Some(comp) = doc.comp(id) {
                references(comp, |nested, _| pending.push(nested));
            }
        }
    }
    false
}

#[derive(Default)]
pub struct Divisions {
    links: std::collections::BTreeMap<(Uuid, crate::time::Rational), Uuid>,
}

impl Divisions {
    pub fn separate(&mut self, right: &mut Clip, at: crate::time::Rational) {
        if let Some(link) = right.link {
            right.link = Some(*self.links.entry((link, at)).or_insert_with(Uuid::now_v7));
        }
    }

    pub fn overwrite(&mut self, clips: &[Clip], dropped: Uuid) -> Vec<Clip> {
        let Some(over) = clips.iter().find(|c| c.id == dropped) else {
            return clips.to_vec();
        };
        let (start, end) = (over.place_start, over.place_end());
        let mut out = Vec::with_capacity(clips.len() + 1);
        for c in clips {
            if c.id == dropped {
                out.push(c.clone());
                continue;
            }
            if c.place_end() <= start || c.place_start >= end {
                out.push(c.clone());
                continue;
            }
            if c.place_start >= start && c.place_end() <= end {
                continue;
            }
            if c.place_start < start && c.place_end() > end {
                if let Some(mut left) = c.trim_end(start) {
                    left.fade_out = super::Fade::default();
                    out.push(left);
                }
                if let Some(mut right) = c.trim_start(end) {
                    right.renew();
                    self.separate(&mut right, end);
                    right.fade_in = super::Fade::default();
                    right.transition = None;
                    out.push(right);
                }
                continue;
            }
            let trimmed = if c.place_start < start {
                c.trim_end(start)
            } else {
                c.trim_start(end)
            };
            if let Some(trimmed) = trimmed {
                out.push(trimmed);
            }
        }
        out.sort_by_key(|c| c.place_start);
        out
    }
}

use crate::comp_graph::GraphNode;
use crate::grade::versions::GradeVersions;
use crate::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind};
use crate::sequence::ClipData;
use crate::shape::modifier::ShapeEntry;
use std::collections::HashMap;
use uuid::Uuid;

mod connections;

pub type Remap = HashMap<Uuid, Uuid>;

type Renamed = fn(Uuid) -> Uuid;

enum Pass<'a> {
    Assign(&'a mut Remap, Renamed),
    Connect(&'a Remap),
    List(&'a mut Vec<Uuid>),
}

fn other_id(_: Uuid) -> Uuid {
    Uuid::now_v7()
}

pub(crate) fn twin_id(id: Uuid) -> Uuid {
    let new = Uuid::now_v7().as_u128();
    let half = (new ^ (new >> 64)) & 0x3fff_ffff_ffff_0fff;
    Uuid::from_u128(id.as_u128() ^ half ^ (half << 64))
}

fn renew(renamed: Renamed, mut visit: impl FnMut(&mut Pass<'_>)) -> Remap {
    let mut ids = Remap::new();
    visit(&mut Pass::Assign(&mut ids, renamed));
    visit(&mut Pass::Connect(&ids));
    ids
}

impl Pass<'_> {
    fn own(&mut self, id: &mut Uuid) {
        match self {
            Self::Assign(ids, renamed) => {
                *id = *ids.entry(*id).or_insert_with(|| renamed(*id));
            }
            Self::List(ids) => ids.push(*id),
            Self::Connect(_) => {}
        }
    }

    fn link(&self, id: &mut Uuid) {
        if let Self::Connect(ids) = self {
            if let Some(copy) = ids.get(id) {
                *id = *copy;
            }
        }
    }

    fn reference(&self, id: &mut Option<Uuid>) {
        if let Some(id) = id {
            self.link(id);
        }
    }

    fn value(&self, value: &mut EffectValue) {
        if let EffectValue::Layer(id) | EffectValue::Clip(id) | EffectValue::MaskPath(id) = value {
            self.reference(id);
        }
    }

    fn effect(&mut self, fx: &mut EffectInstance) {
        match self {
            Self::Assign(..) | Self::List(_) => {
                self.own(&mut fx.id);
                if let Some(roto) = &mut fx.roto {
                    for stroke in &mut roto.strokes {
                        self.own(&mut stroke.id);
                    }
                    for prompt in &mut roto.prompts {
                        self.own(&mut prompt.id);
                    }
                }
            }
            Self::Connect(_) => {
                for param in &mut fx.params {
                    self.value(&mut param.value);
                }
                use crate::fx::effects::particulate::systems;
                if let Some(mut head) = systems::part_of(fx) {
                    self.link(&mut head);
                    systems::set_part_of(fx, Some(head));
                }
                self.bound_controls(fx);
            }
        }
    }

    fn grades(&mut self, versions: &mut Option<GradeVersions>) {
        if let Some(grades) = versions {
            self.link(&mut grades.live);
            for version in &mut grades.versions {
                self.own(&mut version.id);
            }
        }
    }

    fn placement(&mut self, clip: &mut ClipData) {
        for id in clip.link.iter_mut().chain(&mut clip.group) {
            self.own(id);
        }
        self.clip(clip);
    }

    fn clip(&mut self, clip: &mut ClipData) {
        let old = clip.id;
        self.own(&mut clip.id);
        if let Self::Assign(ids, _) = self {
            if matches!(clip.source, crate::sequence::ClipSource::Comp(_)) {
                use crate::fx::effects::template::offered_id;
                ids.insert(offered_id(old), offered_id(clip.id));
            }
        }
        self.clip_contents(clip);
    }

    fn clip_contents(&mut self, clip: &mut ClipData) {
        self.reference(&mut clip.angle);
        for fx in clip.stored_effects_mut() {
            self.effect(fx);
        }
        if let Some(graph) = &mut clip.graph {
            self.stack_connections(graph);
        }
        if matches!(self, Self::Connect(_)) {
            let link = &mut |value: &mut EffectValue| self.value(value);
            crate::reactions::retime::relink(clip.retime.as_mut(), link);
        }
        self.grades(&mut clip.grade_versions);
    }

    fn shapes(&mut self, entries: &mut [ShapeEntry]) {
        for entry in entries {
            match entry {
                ShapeEntry::Modifier(m) => self.own(&mut m.id),
                ShapeEntry::Item(item) => self.own(&mut item.id),
                ShapeEntry::Group(g) => {
                    self.own(&mut g.id);
                    self.shapes(&mut g.entries);
                }
            }
        }
    }

    fn layer(&mut self, layer: &mut Layer) {
        if let Self::Assign(ids, renamed) = self {
            let old = layer.id;
            let copy = *ids.entry(old).or_insert_with(|| renamed(old));
            derived(layer, copy, ids);
            layer.id = copy;
            for marker in &mut layer.markers {
                self.own(&mut marker.id);
            }
            for mask in &mut layer.masks {
                self.own(&mut mask.id);
            }
            for stroke in &mut layer.paint {
                self.own(&mut stroke.id);
            }
            if let Some(puppet) = &mut layer.puppet {
                for pin in &mut puppet.pins {
                    self.own(&mut pin.id);
                }
            }
        } else {
            self.connections(layer);
            crate::palette::links::renamed(layer, |owner| self.link(owner));
        }
        match &mut layer.kind {
            LayerKind::Sequence { clips } => {
                for clip in clips {
                    self.placement(clip);
                }
            }
            LayerKind::Text { document } => {
                self.reference(&mut document.path);
                for a in &mut document.animators {
                    for s in std::iter::once(&mut a.selector).chain(&mut a.selectors) {
                        self.reference(&mut s.target);
                    }
                }
                if let Some(captions) = &mut document.captions {
                    let mut source = captions.source;
                    self.reference(&mut source);
                    if source != captions.source {
                        std::sync::Arc::make_mut(captions).source = source;
                    }
                }
            }
            LayerKind::Shape { contents } if matches!(self, Self::Assign(..)) => {
                self.shapes(contents);
            }
            LayerKind::Camera { solve_link, .. } => self.reference(solve_link),
            LayerKind::Light { light } => {
                self.reference(&mut light.environment.source);
                self.reference(&mut light.environment.background_source);
            }
            LayerKind::Shape { .. }
            | LayerKind::Footage { .. }
            | LayerKind::Solid { .. }
            | LayerKind::Precomp { .. }
            | LayerKind::Adjustment
            | LayerKind::Null
            | LayerKind::Mesh { .. }
            | LayerKind::Model { .. } => {}
        }
        for fx in layer.stored_effects_mut() {
            self.effect(fx);
        }
        self.grades(&mut layer.grade_versions);
    }

    fn groups(&mut self, groups: &mut [crate::group::LayerGroup]) {
        for group in groups {
            self.own(&mut group.id);
            if let Some(place) = &mut group.position {
                self.reference(&mut place.parent);
            }
            for id in &mut group.members {
                self.link(id);
            }
            for fx in &mut group.effects {
                self.effect(fx);
            }
        }
    }

    fn composition(&mut self, comp: &mut Composition) {
        for layer in &mut comp.layers {
            self.layer(layer);
        }
        for marker in &mut comp.markers {
            self.own(&mut marker.id);
        }
        self.groups(&mut comp.groups);
        if let Some(graph) = &mut comp.graph {
            for node in &mut graph.nodes {
                match node {
                    GraphNode::Read { id, .. }
                    | GraphNode::Input { id, .. }
                    | GraphNode::Output { id } => self.own(id),
                    GraphNode::Fx(fx) => self.effect(fx),
                }
            }
            if let Self::Connect(_) = self {
                self.graph(graph);
            }
        }
        if matches!(self, Self::Connect(_)) {
            self.controls(comp);
        }
    }
}

fn derived(layer: &Layer, copy: Uuid, ids: &mut Remap) {
    use crate::fx::effects::template::offered_id;
    use crate::model_material::material_id;
    use crate::model_part::{node_of, part_id, playback_id};
    use crate::sequence::placement::layer_clip_id;

    let owner = layer.id;
    if matches!(
        layer.kind,
        LayerKind::Precomp { .. } | LayerKind::Solid { .. } | LayerKind::Footage { .. }
    ) {
        ids.insert(layer_clip_id(owner), layer_clip_id(copy));
    }
    let slots = match &layer.kind {
        LayerKind::Precomp { .. } => {
            ids.insert(offered_id(owner), offered_id(copy));
            0
        }
        LayerKind::Model { settings, .. } => {
            ids.insert(playback_id(owner), playback_id(copy));
            for part in &settings.parts {
                if let Some(node) = node_of(owner, part.id) {
                    ids.insert(part.id, part_id(copy, node));
                }
            }
            settings.materials.len()
        }
        LayerKind::Mesh { .. } => 2,
        _ if crate::extrude::takes_geometry(layer) => crate::extrude::FACES.len() + 1,
        _ => 0,
    };
    for slot in 0..slots {
        ids.insert(material_id(owner, slot), material_id(copy, slot));
    }
}

pub(crate) fn renew_clip_contents(clip: &mut ClipData) {
    renew(twin_id, |pass| pass.clip_contents(clip));
}

pub(crate) fn renew_clip(clip: &mut ClipData) -> Remap {
    if clip.effects.is_empty()
        && clip.graph.is_none()
        && clip.inputs.is_none()
        && clip.transition.is_none()
        && clip.edges.iter().all(Option::is_none)
        && clip.grade_versions.is_none()
        && !matches!(clip.source, crate::sequence::ClipSource::Comp(_))
    {
        clip.id = Uuid::now_v7();
        return Remap::new();
    }
    let old = clip.id;
    let mut ids = renew(twin_id, |pass| pass.clip(clip));
    ids.remove(&old);
    ids
}

pub(crate) fn connect_clip(clip: &mut ClipData, ids: &Remap) {
    Pass::Connect(ids).clip(clip);
}

pub fn adopt_clip(clip: &mut ClipData, from: &ClipData) {
    let (mut own, mut kept) = (Vec::new(), Vec::new());
    Pass::List(&mut own).clip_contents(clip);
    Pass::List(&mut kept).clip_contents(&mut from.clone());
    let mut ids: Remap = own.into_iter().zip(kept).collect();
    use crate::fx::effects::template::offered_id;
    ids.insert(offered_id(clip.id), offered_id(from.id));
    clip.id = from.id;
    Pass::Assign(&mut ids, twin_id).clip_contents(clip);
    Pass::Connect(&ids).clip_contents(clip);
}

pub(super) fn compositions(comps: &mut [Composition]) -> Remap {
    renew(twin_id, |pass| {
        for comp in &mut *comps {
            pass.composition(comp);
        }
    })
}

pub fn renew_layer(layer: &mut Layer) {
    renew_keeping(layer, None);
}

pub(super) fn renew_keeping(layer: &mut Layer, effect: Option<Uuid>) {
    let mut ids = Remap::from([(layer.id, Uuid::now_v7())]);
    if let Some(id) = effect {
        ids.insert(id, id);
    }
    Pass::Assign(&mut ids, twin_id).layer(layer);
    Pass::Connect(&ids).layer(layer);
}

pub fn layers(originals: &[&Layer]) -> Vec<Layer> {
    copied(originals, other_id)
}

pub(super) fn twins(originals: &[&Layer]) -> Vec<Layer> {
    copied(originals, twin_id)
}

fn copied(originals: &[&Layer], renamed: Renamed) -> Vec<Layer> {
    let mut copies: Vec<_> = originals.iter().copied().cloned().collect();
    renew(renamed, |pass| {
        for layer in &mut copies {
            pass.layer(layer);
        }
    });
    copies
}

pub(crate) fn renew_group(layers: &mut [Layer], groups: &mut [crate::group::LayerGroup]) {
    renew(other_id, |pass| {
        for layer in &mut *layers {
            pass.layer(layer);
        }
        pass.groups(groups);
    });
}

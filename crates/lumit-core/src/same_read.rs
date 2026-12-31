use crate::fx::catalogue::BUILTIN_DEFS;
use crate::group::order::GroupOrder;
use crate::model::{dependencies, EffectNamespace, EffectValue};
use crate::model::{Composition, Document, EffectInstance, Layer, LayerKind};
use crate::sequence::{Clip, ClipSource};
use std::collections::HashSet;
use uuid::Uuid;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SameReads {
    pub comps: HashSet<Uuid>,
    pub sources: HashSet<Uuid>,
    pub placements: HashSet<Uuid>,
}

impl SameReads {
    #[must_use]
    pub fn of(doc: &Document) -> Self {
        let mut found = Self::default();
        if !doc.comps().any(|comp| comp.effects().any(wants)) {
            return found;
        }
        loop {
            let before = found.len();
            for comp in doc.comps() {
                found.walk(doc, comp);
            }
            if found.len() == before {
                return found;
            }
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn len(&self) -> usize {
        self.comps.len() + self.sources.len() + self.placements.len()
    }

    #[must_use]
    pub fn reached_from(&self, doc: &Document, comp: Uuid) -> Vec<Uuid> {
        if self.comps.is_empty() {
            return Vec::new();
        }
        let reached = crate::edits::reached_comps(doc, comp).into_iter();
        reached.filter(|id| self.comps.contains(id)).collect()
    }

    fn asks(&self, effect: &EffectInstance) -> bool {
        let graph = || dependencies::applied(effect);
        wants(effect)
            || (effect.enabled && graph().is_some_and(|(comp, _)| self.comps.contains(&comp)))
    }

    fn feed(&mut self, doc: &Document, edges: impl Iterator<Item = dependencies::Edge>) {
        let comps = edges.filter(|(id, via)| via.may_be_comp() && doc.comp(*id).is_some());
        self.comps.extend(comps.map(|(id, _)| id));
    }

    fn walk(&mut self, doc: &Document, comp: &Composition) {
        if comp.graph.is_some() && graph_effects(comp).any(|e| self.asks(e)) {
            self.comps.insert(comp.id);
        }
        let whole = self.comps.contains(&comp.id);
        if whole {
            self.feed(doc, comp.graph.iter().flat_map(dependencies::graph));
        }
        let groups = GroupOrder::live_spans(comp);
        let grouped = |found: &Self, at: usize| {
            groups.iter().any(|(span, group)| {
                (span.start..span.end).contains(&at) && group.effects.iter().any(|e| found.asks(e))
            })
        };
        let mut above = whole;
        for (at, layer) in comp.layers.iter().enumerate() {
            let own = effects(layer).any(|e| self.asks(e));
            if above || grouped(self, at) {
                self.placements.insert(layer.id);
                self.sources.insert(layer.id);
            } else if own {
                self.sources.insert(layer.id);
            }
            if self.sources.contains(&layer.id) {
                self.feed(doc, dependencies::layer(layer));
                self.sources.extend(inputs(layer));
            }
            above |= own && takes_what_is_below(layer);
        }
        for (span, group) in &groups {
            let first = comp.layers.get(span.start);
            if first.is_some_and(|layer| self.placements.contains(&layer.id)) {
                self.placements.insert(group.id);
                self.sources.insert(group.id);
            }
        }
    }
}

fn wants(effect: &EffectInstance) -> bool {
    use EffectNamespace::{Builtin, Lfx};
    effect.enabled
        && matches!(effect.effect.namespace, Builtin | Lfx)
        && (BUILTIN_DEFS.get(&effect.effect.match_name)).is_some_and(|def| def.wants_same_read())
}

fn graph_effects(comp: &Composition) -> impl Iterator<Item = &EffectInstance> {
    use crate::comp_graph::GraphNode;
    let nodes = comp.graph.iter().flat_map(|graph| &graph.nodes);
    nodes.filter_map(|node| match node {
        GraphNode::Fx(effect) => Some(effect),
        _ => None,
    })
}

fn clips(layer: &Layer) -> &[Clip] {
    match &layer.kind {
        LayerKind::Sequence { clips } => clips.as_slice(),
        _ => &[],
    }
}

fn effects(layer: &Layer) -> impl Iterator<Item = &EffectInstance> {
    let in_clips = clips(layer).iter().flat_map(|clip| clip.stored_effects());
    layer.stored_effects().chain(in_clips)
}

fn inputs(layer: &Layer) -> impl Iterator<Item = Uuid> + '_ {
    let rows = effects(layer).filter(|e| e.enabled);
    rows.flat_map(|effect| &effect.params)
        .filter_map(|param| match param.value {
            EffectValue::Layer(picked) => picked,
            _ => None,
        })
        .chain(layer.matte.as_ref().map(|matte| matte.layer))
}

fn takes_what_is_below(layer: &Layer) -> bool {
    let over_below = |effect: &EffectInstance| {
        (BUILTIN_DEFS.get(&effect.effect.match_name)).is_some_and(|def| def.backdrop())
    };
    let mut sources = clips(layer).iter().flat_map(|clip| clip.sources());
    let through_a_clip = sources.any(|source| matches!(source, ClipSource::Adjustment));
    layer.is_adjustment() || through_a_clip || effects(layer).any(over_below)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::edits::{self, CompSettings};
    use crate::fx::builtins::instantiate_for_raster;
    use crate::ops::Op;
    use crate::time::{Duration, FrameRate, Rational};

    fn comp(doc: &mut Document, layers: Vec<Layer>) -> Uuid {
        let settings = CompSettings {
            name: String::new(),
            width: 64,
            height: 64,
            frame_rate: FrameRate::new(25, 1).unwrap(),
            duration: Duration(Rational::ONE),
            background: [0.0; 4],
            shutter_angle: 180.0,
            motion_blur_samples: 1,
            motion_blur_limit: 1,
        };
        let (id, ops) = edits::new_comp_ops(doc, settings, None);
        doc.items.extend(ops.into_iter().filter_map(|op| match op {
            Op::AddItem { item, .. } => Some(*item),
            _ => None,
        }));
        doc.comp_mut(id).unwrap().layers = layers;
        id
    }

    fn effect(name: &str) -> EffectInstance {
        instantiate_for_raster(name, 64.0, 64.0).unwrap()
    }

    fn placing(doc: &Document, id: Uuid) -> Layer {
        let inner = doc.comp(id).unwrap();
        edits::precomp_layer(doc, inner, inner)
    }

    #[test]
    fn an_ordinary_document_asks_for_nothing() {
        let mut doc = Document::new();
        let inner = comp(&mut doc, Vec::new());
        let mut layer = placing(&doc, inner);
        layer.effects = vec![effect("blur"), effect("vector_blur")];
        layer.effects[1].enabled = false;
        comp(&mut doc, vec![layer]);
        assert!(SameReads::of(&doc).is_empty());
    }

    #[test]
    fn an_adjustment_layer_asks_of_what_is_below_it_only() {
        let mut doc = Document::new();
        let (over, under) = (comp(&mut doc, Vec::new()), comp(&mut doc, Vec::new()));
        let mut adjust = edits::adjustment_layer(doc.comp(over).unwrap());
        adjust.effects = vec![effect("pixel_sort")];
        let layers = vec![placing(&doc, over), adjust, placing(&doc, under)];
        let ids: Vec<Uuid> = layers.iter().map(|l| l.id).collect();
        let outer = comp(&mut doc, layers);
        let found = SameReads::of(&doc);
        assert_eq!(found.placements, HashSet::from([ids[2]]));
        assert_eq!(found.sources, HashSet::from([ids[1], ids[2]]));
        assert_eq!(found.comps, HashSet::from([under]));
        assert_eq!(found.reached_from(&doc, outer), [under]);
        assert!(found.reached_from(&doc, over).is_empty());
    }

    #[test]
    fn a_layers_own_effect_asks_of_its_source_its_matte_and_its_map() {
        let mut doc = Document::new();
        let made: Vec<Uuid> = (0..5).map(|_| comp(&mut doc, Vec::new())).collect();
        let inside = placing(&doc, made[0]);
        let deep = comp(&mut doc, vec![inside]);
        let mut top = placing(&doc, deep);
        let (matte, map) = (placing(&doc, made[1]), placing(&doc, made[2]));
        let plain = placing(&doc, made[3]);
        top.effects = vec![effect("vector_blur")];
        let picks_a_layer =
            |p: &&mut crate::model::EffectParam| matches!(p.value, EffectValue::Layer(_));
        let mut rows = top.effects[0].params.iter_mut();
        rows.find(picks_a_layer).unwrap().value = EffectValue::Layer(Some(map.id));
        top.matte = Some(crate::model::MatteRef {
            layer: matte.id,
            channel: crate::model::MatteChannel::Alpha,
            inverted: false,
            source: Default::default(),
        });
        let sources = HashSet::from([top.id, matte.id, map.id]);
        comp(&mut doc, vec![matte, map, plain, top]);
        let found = SameReads::of(&doc);
        assert!(found.sources.is_superset(&sources));
        assert_eq!(found.sources.len(), 4, "and the layer inside the Precomp");
        assert_eq!(found.placements.len(), 1, "only the layer inside it");
        assert_eq!(
            found.comps,
            HashSet::from([deep, made[0], made[1], made[2]])
        );
    }

    #[test]
    fn a_group_asks_of_its_members() {
        let mut doc = Document::new();
        let inner = comp(&mut doc, Vec::new());
        let (one, two) = (placing(&doc, inner), placing(&doc, inner));
        let member = one.id;
        let outer = comp(&mut doc, vec![one, two]);
        let group = crate::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Group".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: None,
            members: vec![member],
            effects: vec![effect("vegas")],
        };
        let known = group.id;
        doc.comp_mut(outer).unwrap().groups = vec![group];
        let found = SameReads::of(&doc);
        assert_eq!(found.placements, HashSet::from([member, known]));
        assert_eq!(found.comps, HashSet::from([inner]));
    }
}

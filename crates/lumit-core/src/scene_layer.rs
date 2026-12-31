use crate::anim::Animation;
use crate::edits::{base_layer, centred_transform};
use crate::fx::effects::particulate::{rows::STAY_BEHIND, rows_hits::HIT_ALL, systems};
use crate::fx::effects::{cloud, smoke};
use crate::model::{
    Composition, EffectInstance, EffectValue, Layer, LayerKind, TransformGroup, TransformProp,
};

const PARTICLES: &str = "particulate";
const ON_ORIGINAL: &str = "composite_on_original";
const IN_SCENE: &str = "in_scene";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneLayer {
    Particles,
    Smoke,
    Cloud,
}

impl SceneLayer {
    #[must_use]
    pub fn of(layer: &Layer) -> Option<Self> {
        if layer.audio_only || !matches!(layer.kind, LayerKind::Null) {
            return None;
        }
        layer.effects.iter().find_map(Self::from_effect)
    }

    fn from_effect(e: &EffectInstance) -> Option<Self> {
        match e.effect.match_name.as_str() {
            PARTICLES => Some(Self::Particles),
            smoke::MATCH_NAME => Some(Self::Smoke),
            cloud::MATCH_NAME => Some(Self::Cloud),
            _ => None,
        }
    }

    #[must_use]
    pub fn effect(self) -> &'static str {
        match self {
            Self::Particles => PARTICLES,
            Self::Smoke => smoke::MATCH_NAME,
            Self::Cloud => cloud::MATCH_NAME,
        }
    }

    #[must_use]
    pub fn make(self, comp: &Composition, name: String) -> Option<Layer> {
        let (w, h) = (f64::from(comp.width), f64::from(comp.height));
        let mut effect = crate::fx::builtins::instantiate_for_raster(self.effect(), w, h)?;
        if self == Self::Particles {
            systems::set_bool(&mut effect, IN_SCENE, true);
            systems::set_bool(&mut effect, ON_ORIGINAL, false);
            systems::set_bool(&mut effect, STAY_BEHIND, true);
            systems::set_bool(&mut effect, HIT_ALL, true);
        }
        let place = centred_transform(w, h, comp.width, comp.height);
        let mut layer = base_layer(name, LayerKind::Null, comp.duration.0, place);
        layer.switches.three_d = true;
        if self == Self::Particles {
            layer.transform.material = Box::default();
        }
        layer.effects = vec![effect];
        Some(layer)
    }
}

fn first_system(layer: &Layer) -> Option<&EffectInstance> {
    (SceneLayer::of(layer) == Some(SceneLayer::Particles))
        .then(|| {
            layer
                .effects
                .iter()
                .find(|e| e.effect.match_name == PARTICLES)
        })
        .flatten()
}

pub fn start_on(kind: &LayerKind, fresh: &mut EffectInstance) {
    if matches!(kind, LayerKind::Null) && fresh.effect.match_name == PARTICLES {
        systems::set_bool(fresh, IN_SCENE, true);
    }
}

pub fn suit(layer: &Layer, arriving: &mut [EffectInstance], beside: bool) {
    let Some(first) = first_system(layer) else {
        return;
    };
    let on = |e: &EffectInstance, id| matches!(e.param(id), Some(EffectValue::Bool(true)));
    let (stays, hits) = (on(first, STAY_BEHIND), on(first, HIT_ALL));
    let heads = arriving
        .iter_mut()
        .filter(|e| e.effect.match_name == PARTICLES && systems::part_of(e).is_none());
    for head in heads {
        systems::set_bool(head, ON_ORIGINAL, beside);
        systems::set_bool(head, STAY_BEHIND, stays);
        let hits = hits || on(head, HIT_ALL);
        systems::set_bool(head, HIT_ALL, hits);
    }
}

#[must_use]
pub fn onto_emitter(layer: &Layer, at: f64) -> Vec<(TransformProp, f64)> {
    let fixed = |p: &crate::anim::Property| match p.animation {
        Animation::Static(v) => Some(v),
        _ => None,
    };
    let t: &TransformGroup = &layer.transform;
    let Some(first) = first_system(layer) else {
        return Vec::new();
    };
    let anchor = [&t.anchor_x, &t.anchor_y, &t.anchor_z].map(fixed);
    let place = [&t.position_x, &t.position_y, &t.position_z].map(fixed);
    let ids = [
        "emitter_position_x",
        "emitter_position_y",
        "emitter_position_z",
    ];
    let to = ids.map(|id| first.float_at(id, at));
    let ([Some(ax), Some(ay), Some(az)], [Some(x), Some(y), Some(z)]) = (anchor, to) else {
        return Vec::new();
    };
    let (from, to) = ([ax, ay, az], [x, y, z]);
    let unmoved = place == from.map(Some);
    let anchors = [
        TransformProp::AnchorX,
        TransformProp::AnchorY,
        TransformProp::AnchorZ,
    ];
    let places = [
        TransformProp::PositionX,
        TransformProp::PositionY,
        TransformProp::PositionZ,
    ];
    let mut out: Vec<_> = anchors.into_iter().zip(to).collect();
    if unmoved {
        out.extend(places.into_iter().zip(to));
    }
    if from == to {
        out.clear();
    }
    out
}

#[must_use]
pub fn draws_particles(layer: &Layer) -> bool {
    SceneLayer::of(layer) == Some(SceneLayer::Particles)
        && layer.switches.fx
        && (layer.effects.iter()).any(|e| e.enabled && e.effect.match_name == PARTICLES)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    use crate::edits::{new_comp_ops, CompSettings};
    use crate::model::Document;

    fn comp() -> Composition {
        let mut doc = Document::new();
        let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
        for op in &ops {
            crate::ops::apply(&mut doc, op).unwrap();
        }
        doc.comp(comp).unwrap().clone()
    }

    #[test]
    fn a_scene_layer_is_a_null_known_by_what_it_carries() {
        let comp = comp();
        for kind in [SceneLayer::Particles, SceneLayer::Smoke, SceneLayer::Cloud] {
            let mut layer = kind.make(&comp, "Made".into()).unwrap();
            assert_eq!(SceneLayer::of(&layer), Some(kind));
            assert!(layer.switches.three_d);
            assert_eq!(draws_particles(&layer), kind == SceneLayer::Particles);
            layer.effects[0].enabled = false;
            assert_eq!(SceneLayer::of(&layer), Some(kind));
            assert!(!draws_particles(&layer));
            layer.effects.clear();
            assert_eq!(SceneLayer::of(&layer), None);
        }
    }

    #[test]
    fn particles_hit_the_3d_layers_they_are_added_among() {
        let mut comp = comp();
        let cube = crate::mesh_shape::mesh_layer(&comp, 0).unwrap();
        let source = crate::mesh_shape::mesh_layer(&comp, 1).unwrap();
        let smoke = SceneLayer::Smoke.make(&comp, "Smoke".into()).unwrap();
        let mut layer = SceneLayer::Particles.make(&comp, "Made".into()).unwrap();
        let from = (layer.effects[0].params.iter_mut())
            .find(|p| p.id == "physical_emitter_layer")
            .unwrap();
        from.value = EffectValue::Layer(Some(source.id));
        comp.layers = vec![layer.clone(), smoke, source, cube.clone()];
        let hit = |e: &EffectInstance| {
            crate::fx::points::stepped::sim::hit_layers(&comp, e, layer.id)
                .map(|l| l.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(hit(&layer.effects[0]), [cube.id]);
        let mut arriving = vec![crate::fx::builtins::instantiate(PARTICLES).unwrap()];
        assert!(hit(&arriving[0]).is_empty());
        suit(&layer, &mut arriving, false);
        assert_eq!(hit(&arriving[0]), [comp.layers[2].id, cube.id]);
    }

    #[test]
    fn an_unmoved_layer_follows_its_emitter_and_a_placed_one_keeps_its_place() {
        let comp = comp();
        let mut layer = SceneLayer::Particles.make(&comp, "Made".into()).unwrap();
        assert!(onto_emitter(&layer, 0.0).is_empty());
        let row = (layer.effects[0].params.iter_mut())
            .find(|p| p.id == "emitter_position_y")
            .unwrap();
        row.value = EffectValue::Float(crate::anim::Property::fixed(900.0));
        let both = onto_emitter(&layer, 0.0);
        assert!(both.contains(&(TransformProp::AnchorY, 900.0)));
        assert!(both.contains(&(TransformProp::PositionY, 900.0)));
        layer.transform.position_x = crate::anim::Property::fixed(10.0);
        let one = onto_emitter(&layer, 0.0);
        assert!(one.contains(&(TransformProp::AnchorY, 900.0)));
        assert_eq!(one.len(), 3);
    }
}

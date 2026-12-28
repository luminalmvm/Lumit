use lumit_core::anim::{Animation, Property};
use lumit_core::fx::points::stepped::sim::{fills_room, follows_camera};
use lumit_core::graph::{InputRef, NodeRef};
use lumit_core::model::{EffectParam, EffectValue, LayerKind, TextDocument};

use super::Source;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Still {
    pub(super) rows: bool,
    pub(super) settings: bool,
    pub(super) lasting: bool,
}

impl Still {
    pub(super) fn of(src: &Source<'_>) -> Self {
        let (sized, lasting) = match &src.layer.kind {
            LayerKind::Solid { .. }
            | LayerKind::Precomp { .. }
            | LayerKind::Adjustment
            | LayerKind::Null
            | LayerKind::Camera { .. }
            | LayerKind::Light { .. }
            | LayerKind::Model { .. }
            | LayerKind::Mesh { .. } => (true, true),
            LayerKind::Footage { .. } => (true, false),
            LayerKind::Text { document } => (typed(document), false),
            LayerKind::Shape { .. } | LayerKind::Sequence { .. } => (false, false),
        };
        let wired = src.layer.graph.edges.iter().any(|e| {
            matches!(&e.to, InputRef::Param { node: NodeRef::Effect(n), .. } if *n == src.inst.id)
        });
        let rows = sized
            && !wired
            && src.layer.masks.is_empty()
            && !lens_drives(src)
            && src.inst.params.iter().all(unkeyed);
        Self {
            rows,
            settings: rows
                && !forced(src)
                && !follows_camera(src.layer, src.inst)
                && !fills_room(src.layer, src.inst),
            lasting: rows && lasting,
        }
    }
}

fn typed(text: &TextDocument) -> bool {
    text.path.is_none()
        && text.expression.is_none()
        && text.keys.is_none()
        && text.number.is_none()
        && text.captions.is_none()
}

fn lens_drives(src: &Source<'_>) -> bool {
    src.comp.layers.iter().any(|l| match &l.kind {
        LayerKind::Camera { options, .. } => options.lens.as_deref().is_some_and(|l| l.drives),
        _ => false,
    })
}

fn forced(src: &Source<'_>) -> bool {
    let mut effects = src.comp.layers.iter().flat_map(|l| &l.effects);
    effects.any(|e| e.enabled && e.effect.match_name == "force")
}

fn unkeyed(p: &EffectParam) -> bool {
    let fixed = |v: &Property| matches!(v.animation, Animation::Static(_));
    p.seed_keys.is_none()
        && match &p.value {
            EffectValue::Float(v) => fixed(v),
            EffectValue::Point(x, y) => fixed(x) && fixed(y),
            EffectValue::Colour(c) => c.iter().all(fixed),
            EffectValue::Gradient(ramp) => ramp
                .stops
                .iter()
                .all(|s| fixed(&s.position) && fixed(&s.opacity) && s.colour.iter().all(fixed)),
            EffectValue::Bool(_)
            | EffectValue::Choice(_)
            | EffectValue::Seed(_)
            | EffectValue::File(_)
            | EffectValue::Layer(_)
            | EffectValue::Clip(_)
            | EffectValue::MaskPath(_)
            | EffectValue::Curve(_)
            | EffectValue::Text(_)
            | EffectValue::Shape(_) => true,
        }
}

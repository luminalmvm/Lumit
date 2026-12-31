use lumit_core::anim::{Animation, Property};
use lumit_core::model::{
    Composition, Document, EffectInstance, EffectValue, Layer, TransformGroup, TransformProp,
};
use lumit_core::ops::Op;
use lumit_core::sequence::{effect_stack::is_transform_crop, Clip};
use std::sync::Arc;

type Point = (f64, f64);

fn fixed(property: &Property) -> Option<f64> {
    match property.animation {
        Animation::Static(x) if x.is_finite() => Some(x),
        _ => None,
    }
}

fn centre(stack: &[EffectInstance], (w, h): Point) -> Option<Point> {
    let Some(crop) = stack
        .first()
        .filter(|fx| fx.enabled && is_transform_crop(fx))
    else {
        return Some((w / 2., h / 2.));
    };
    let edge = |id| {
        let param = crop.params.iter().find(|p| p.id == id)?;
        let EffectValue::Float(value) = &param.value else {
            return None;
        };
        Some(fixed(value)?.clamp(0., 100.) / 100.)
    };
    let (l, t, r, b) = (edge("left")?, edge("top")?, edge("right")?, edge("bottom")?);
    Some(((1. + l - r) * w / 2., (1. + t - b) * h / 2.))
}

fn follow(
    before: &[EffectInstance],
    after: &[EffectInstance],
    tf: &TransformGroup,
    size: Point,
    factors: Point,
) -> Option<[(TransformProp, f64); 4]> {
    use TransformProp::{AnchorX, AnchorY, PositionX, PositionY};
    let old = centre(before, size)?;
    let new = centre(after, size)?;
    if old == new || size.0 <= 0. || size.1 <= 0. || !tf.orient.is_off() {
        return None;
    }
    let (ax, ay) = (fixed(&tf.anchor_x)?, fixed(&tf.anchor_y)?);
    if (ax - old.0).abs() > 1e-6 || (ay - old.1).abs() > 1e-6 {
        return None;
    }
    let dx = (new.0 - ax) * fixed(&tf.scale_x)? * factors.0 / 100.;
    let dy = (new.1 - ay) * fixed(&tf.scale_y)? * factors.1 / 100.;
    let (s, c) = fixed(&tf.rotation)?.to_radians().sin_cos();
    Some([
        (AnchorX, new.0),
        (AnchorY, new.1),
        (PositionX, fixed(&tf.position_x)? + c * dx - s * dy),
        (PositionY, fixed(&tf.position_y)? + s * dx + c * dy),
    ])
}

pub(super) fn follow_clip(old: &Clip, next: &mut Clip) {
    let Some(p) = next.placement.as_deref() else {
        return;
    };
    let Some(changes) = follow(
        &old.effects,
        &next.effects,
        &p.transform,
        p.source,
        p.factors(),
    ) else {
        return;
    };
    if let Some(p) = next.placement.as_deref_mut() {
        for (prop, value) in changes {
            if let Some(channel) = p.transform.get_mut(prop) {
                channel.animation = Animation::Static(value);
            }
        }
    }
}

pub(super) fn set_layer_effects(
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    list: Vec<EffectInstance>,
) -> Op {
    let changes = if !layer.switches.three_d
        && (list.first().is_some_and(is_transform_crop)
            || layer.effects.first().is_some_and(is_transform_crop))
    {
        let size = lumit_core::fx::builtins::picture_size(doc, comp, layer);
        follow(&layer.effects, &list, &layer.transform, size, (1., 1.))
    } else {
        None
    };
    let set = lumit_core::fx::effects::depth_points::set_effects(doc, comp, layer, list);
    let Some(changes) = changes else { return set };
    let mut ops = vec![set];
    for (prop, value) in changes {
        ops.extend(lumit_core::edits::transform_ops(
            comp.id,
            layer,
            prop,
            Animation::Static(value),
            None,
        ));
    }
    Op::Batch { ops }
}

use super::Row;

/// The properties of the point `row` is one number of on `layer`, in order,
/// and which of them it is. An effect is found wherever it sits in `comp`.
pub(super) fn point_of_row<'l>(
    comp: &'l crate::model::Composition,
    layer: &'l crate::model::Layer,
    row: Row<'_>,
) -> Option<(Vec<&'l crate::anim::Property>, usize)> {
    match row {
        Row::Transform(prop) => {
            let (rows, axis) = layer.point_rows(prop);
            let props = rows
                .iter()
                .map(|r| layer.prop(*r))
                .collect::<Option<Vec<_>>>()?;
            Some((props, axis))
        }
        Row::Effect { effect, param } => effect_row(comp, effect, param, 0),
        Row::Channel {
            effect,
            param,
            channel,
        } => effect_row(comp, effect, param, channel),
    }
}

fn effect_row<'l>(
    comp: &'l crate::model::Composition,
    effect: uuid::Uuid,
    param: &str,
    channel: usize,
) -> Option<(Vec<&'l crate::anim::Property>, usize)> {
    use crate::model::EffectValue;
    let inst = comp.effects().find(|e| e.id == effect)?;
    if let EffectValue::Colour(channels) = &inst.params.iter().find(|p| p.id == param)?.value {
        return Some((channels.iter().collect(), channel.min(3)));
    }
    let float = |id: &str| match inst.params.iter().find(|p| p.id == id)?.value {
        EffectValue::Float(ref p) => Some(p),
        _ => None,
    };
    let pair = crate::fx::builtins::schema(&inst.effect.match_name)
        .and_then(|schema| schema.pairs().find(|p| p.x == param || p.y == param));
    if let Some(pair) = pair {
        if let (Some(x), Some(y)) = (float(pair.x), float(pair.y)) {
            return Some((vec![x, y], usize::from(pair.y == param)));
        }
    }
    Some((vec![float(param)?], 0))
}

pub(super) fn point_of<'c>(
    context: &'c super::ExpressionContext,
    slot: &super::Slot,
    keys: Option<&[crate::anim::Keyframe]>,
) -> Option<(&'c crate::model::Layer, Vec<&'c crate::anim::Property>)> {
    if slot.values().len() < 2 || slot.seed == 0 {
        return None;
    }
    let comp = context.document.comp(context.comp?)?;
    let layer = comp.layers.iter().find(|l| Some(l.id) == context.layer)?;
    Some((layer, rows_of(comp, layer, slot, keys)?))
}

pub(super) fn one_point(
    context: &super::ExpressionContext,
    from: (*const crate::anim::Property, &super::Slot),
    to: (*const crate::anim::Property, &super::Slot),
) -> bool {
    let (a, b) = (from.1.values(), to.1.values());
    if a.len() != b.len() || a.iter().zip(b).any(|(a, b)| a.to_bits() != b.to_bits()) {
        return false;
    }
    let points = [from.1, to.1].map(|slot| point_of(context, slot, None));
    let [Some((_, a)), Some((_, b))] = &points else {
        return points.iter().all(Option::is_none);
    };
    let sits = |(property, slot): (*const crate::anim::Property, &super::Slot)| {
        let row = a.get(usize::from(slot.axis));
        row.is_some_and(|row| std::ptr::eq(*row, property))
    };
    let same = a.len() == b.len() && a.iter().zip(b).all(|(a, b)| std::ptr::eq(*a, *b));
    same && sits(from) && sits(to)
}

fn rows_of<'l>(
    comp: &'l crate::model::Composition,
    layer: &'l crate::model::Layer,
    slot: &super::Slot,
    keys: Option<&[crate::anim::Keyframe]>,
) -> Option<Vec<&'l crate::anim::Property>> {
    use crate::model::{EffectValue, TransformProp as P};
    let mine = |property: &crate::anim::Property| {
        matches!(
            property.animation.base(),
            crate::anim::Animation::Expression(_)
        ) && {
            let kept = super::Slot::read(&property.extra);
            (kept.seed, kept.axis) == (slot.seed, slot.axis)
                && crate::anim::keys_kept_in(&property.extra).as_deref() == keys
        }
    };
    let transform = [
        P::AnchorX,
        P::AnchorY,
        P::AnchorZ,
        P::PositionX,
        P::PositionY,
        P::PositionZ,
        P::ScaleX,
        P::ScaleY,
        P::ScaleZ,
        P::OrientationX,
        P::OrientationY,
        P::OrientationZ,
        P::PoiX,
        P::PoiY,
        P::PoiZ,
    ]
    .into_iter()
    .find(|prop| layer.prop(*prop).is_some_and(mine))
    .map(Row::Transform);
    let row = transform.or_else(|| {
        layer.effects.iter().find_map(|effect| {
            effect.params.iter().find_map(|param| {
                let (effect, id) = (effect.id, param.id.as_str());
                match &param.value {
                    EffectValue::Float(p) if mine(p) => Some(Row::Effect { effect, param: id }),
                    EffectValue::Colour(channels) => {
                        channels.iter().position(mine).map(|channel| Row::Channel {
                            effect,
                            param: id,
                            channel,
                        })
                    }
                    _ => None,
                }
            })
        })
    })?;
    point_of_row(comp, layer, row).map(|(rows, _)| rows)
}

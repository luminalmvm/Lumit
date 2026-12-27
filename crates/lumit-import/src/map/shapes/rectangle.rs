use lumit_core::anim::{Animation, Property as LumProperty};
use lumit_core::shape::modifier::ModifierKind;
use lumit_core::shape::primitive::ShapePrimitive;

use super::super::fx_colour::affine;
use super::{Drawn, Make};

pub(super) fn rectangle(drawn: &Drawn) -> Option<ShapePrimitive> {
    let Make::Rect { size, at, round } = &drawn.make else {
        return None;
    };
    if drawn.reversed
        || drawn
            .mods
            .iter()
            .any(|m| matches!(m, ModifierKind::Trim(_)))
        || !drawn.bakes.is_empty()
    {
        return None;
    }
    let fixed = |p: &LumProperty| match p.animation {
        Animation::Static(v) => Some(v),
        _ => None,
    };
    let (mut k, mut c) = ([1.0, 1.0], [0.0, 0.0]);
    for group in &drawn.chain {
        if fixed(&group.rotation)? != 0.0 {
            return None;
        }
        for axis in 0..2 {
            let s = fixed(&group.scale[axis])? / 100.0;
            k[axis] *= s;
            c[axis] = (c[axis] - fixed(&group.anchor[axis])?) * s + fixed(&group.position[axis])?;
        }
    }
    let plain = |p: &LumProperty| match &p.animation {
        Animation::Static(v) => *v >= 0.0,
        Animation::Keyframed(keys) => keys.iter().all(|key| key.value >= 0.0),
        Animation::Layered(_) | Animation::Expression(_) => false,
    };
    let round_zero = fixed(round) == Some(0.0);
    let even = (k[0].abs() - k[1].abs()).abs() < 1e-9;
    if !size.iter().chain([round]).all(plain)
        || at
            .iter()
            .any(|p| matches!(p.animation, Animation::Expression(_)))
        || !(even || round_zero)
    {
        return None;
    }
    Some(ShapePrimitive {
        kind: 0,
        position_x: affine(at[0].clone(), k[0], c[0]),
        position_y: affine(at[1].clone(), k[1], c[1]),
        width: affine(size[0].clone(), k[0].abs(), 0.0),
        height: affine(size[1].clone(), k[1].abs(), 0.0),
        roundness: affine(round.clone(), k[0].abs(), 0.0),
        points: LumProperty::fixed(5.0),
        rotation: LumProperty::zero(),
        outer_radius: LumProperty::zero(),
        inner_radius: LumProperty::zero(),
        outer_roundness: LumProperty::zero(),
        inner_roundness: LumProperty::zero(),
        extra: serde_json::Map::new(),
    })
}

use lumit_core::anim::Property as LumProperty;
use lumit_core::model::{EffectInstance, EffectValue};

use crate::capture::Property;
use crate::report::ItemPath;

use super::fx_colour::Fx;
use super::props::match_name_of;
use super::Conv;

pub(super) fn claim(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    node: &Property,
) -> Option<EffectInstance> {
    let row = super::table::table().row(match_name_of(node))?;
    if row.conversion != "minimax" {
        return None;
    }
    let before = conv.report.rows.len();
    let mut fx = Fx::new(path, node, row)?;
    minimax(conv, &mut fx);
    if conv.report.rows.len() == before {
        conv.report.imported();
    }
    fx.done()
}

fn minimax(conv: &mut Conv<'_>, fx: &mut Fx<'_>) {
    fx.set("radius", EffectValue::Float(LumProperty::fixed(0.0)));
    fx.set("shape", EffectValue::Choice(1));
    fx.set("keep_edges", EffectValue::Bool(false));
    fx.set("directional", EffectValue::Float(LumProperty::fixed(0.0)));
    fx.choice(conv, "ADBE Minimax-0001", "operation", |v| {
        let index = match v {
            1 => 1,
            3 => 3,
            4 => 2,
            _ => 0,
        };
        (index, None)
    });
    fx.float(conv, "ADBE Minimax-0002", "radius", 1.0, 0.0);
    fx.choice(conv, "ADBE Minimax-0003", "channels", |v| {
        let index = match v {
            2 => 2,
            3 => 3,
            4 => 4,
            5 => 5,
            6 => 1,
            _ => 0,
        };
        (index, None)
    });
    let across = match fx
        .still(conv, "ADBE Minimax-0004")
        .map(|v| v.round() as i64)
    {
        Some(2) => Some(0.0),
        Some(3) => Some(90.0),
        _ => None,
    };
    if let Some(angle) = across {
        fx.set("angle", EffectValue::Float(LumProperty::fixed(angle)));
        fx.set("directional", EffectValue::Float(LumProperty::fixed(100.0)));
    }
    fx.toggle(conv, "ADBE Minimax-0005", "keep_edges");
}

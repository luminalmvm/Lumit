use super::schema;
use crate::anim::Property;
use crate::fx::schema::ParamKind;
use crate::model::{EffectInstance, EffectNamespace, EffectValue};

pub(super) fn switches_as_numbers(e: &mut EffectInstance) {
    let Some(s) =
        schema(&e.effect.match_name).filter(|_| e.effect.namespace == EffectNamespace::Clap)
    else {
        return;
    };
    let number = |id: &str| {
        let row = s.params.iter().find(|row| row.id == id);
        row.is_some_and(|row| matches!(row.kind, ParamKind::Slider { .. } | ParamKind::Int { .. }))
    };
    for p in &mut e.params {
        if let (EffectValue::Bool(on), true) = (&p.value, number(&p.id)) {
            p.value = EffectValue::Float(Property::fixed(f64::from(u8::from(*on))));
        }
    }
}

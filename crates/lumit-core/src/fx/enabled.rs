use super::builtins::{param_visible, schema};
use super::schema::EnabledCond;
use crate::model::{EffectInstance, EffectValue};

pub fn param_enabled(inst: &EffectInstance, id: &str) -> bool {
    let Some(s) = schema(&inst.effect.match_name) else {
        // No built-in schema (an OFX or placeholder instance) means no rules,
        // so nothing is greyed.
        return true;
    };
    s.enabled_when
        .iter()
        .filter(|rule| rule.param == id)
        .all(|rule| {
            // A rule naming a parameter the instance does not carry cannot be
            // judged, so it does not grey anything: an older instance that
            // predates the deciding parameter stays fully editable rather than
            // locking a row it can never unlock (the `fill_missing_params`
            // trap, from the other side).
            let Some(value) = inst.param(rule.on).filter(|_| param_visible(inst, rule.on)) else {
                return true;
            };
            holds(inst, rule.cond, value)
        })
}

fn holds(inst: &EffectInstance, cond: EnabledCond, value: &EffectValue) -> bool {
    match (cond, value) {
        (EnabledCond::Or(other, then), _) => {
            matches!(inst.param(other), Some(EffectValue::Bool(true))) || holds(inst, *then, value)
        }
        (EnabledCond::BoolIs(want), EffectValue::Bool(got)) => *got == want,
        (EnabledCond::ChoiceIs(want), EffectValue::Choice(got)) => *got == want,
        (EnabledCond::ChoiceIsNot(no), EffectValue::Choice(got)) => *got != no,
        (EnabledCond::LayerSet, EffectValue::Layer(layer)) => layer.is_some(),
        (EnabledCond::LayerUnset, EffectValue::Layer(layer)) => layer.is_none(),
        (EnabledCond::Nought, EffectValue::Float(p)) => {
            matches!(p.animation, crate::anim::Animation::Static(v) if v == 0.0)
        }
        (EnabledCond::NotNought, EffectValue::Float(p)) => {
            !matches!(p.animation, crate::anim::Animation::Static(v) if v == 0.0)
        }
        // A rule pointed at the wrong kind of parameter is a schema
        // mistake, not a reason to grey a row the owner can then never
        // reach. `every_enablement_rule_names_a_parameter_of_its_kind`
        // fails the build for it instead.
        _ => true,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::fx::builtins::instantiate;

    #[test]
    fn a_row_behind_a_switch_waits_for_it() {
        for (effect, switch, row) in [
            ("rgb_split", "wavelength", "samples"),
            ("chromatic_aberration", "wavelength", "samples"),
            ("glow", "chromatic_wavelength", "chromatic_samples"),
            ("shake", "motion_blur", "mb_samples"),
            ("shake", "motion_blur", "mb_even"),
            ("timewarp", "motion_blur", "shutter_angle"),
            ("jolt", "slide_on", "spread"),
        ] {
            let mut inst = instantiate(effect).unwrap();
            for on in [false, true] {
                let slot = inst.params.iter_mut().find(|p| p.id == switch).unwrap();
                slot.value = EffectValue::Bool(on);
                assert_eq!(param_enabled(&inst, row), on, "{effect} {row}");
            }
        }
    }
}

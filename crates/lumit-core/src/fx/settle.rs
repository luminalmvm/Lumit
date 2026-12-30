use crate::anim::{Animation, Property};
use crate::fx::{params::Value, registry::Pressed};
use crate::model::{EffectInstance, EffectValue};
use crate::time::Rational;

/// Let each effect in an edited list answer the edit, and keep what it wrote
/// on the list.
///
/// A plugin, and a preset choice, answers an edit by setting its other
/// controls. Only a new instance, or one whose values moved, is news to it.
/// Called before the commit and with no lock held, since the plugin is asked
/// in its own process and a render in flight is waited for.
pub fn settle(before: &[EffectInstance], after: &mut [EffectInstance]) {
    for fx in after {
        let was = before.iter().find(|held| held.id == fx.id);
        if was.is_some_and(|was| was.params == fx.params) {
            continue;
        }
        let answer = crate::fx::builtins::def(fx.effect.match_name.as_str())
            .and_then(|def| def.settle(was, fx));
        if let Some(answer) = answer {
            keep(fx, answer, Rational::ZERO);
        }
    }
}

pub fn fit(
    before: &[EffectInstance],
    after: &mut [EffectInstance],
    frame: &dyn Fn() -> (f64, f64),
) {
    for fx in after {
        let was = before.iter().find(|held| held.id == fx.id);
        let Some(was) = was.filter(|was| was.params != fx.params) else {
            continue;
        };
        if let Some(def) = crate::fx::builtins::def(fx.effect.match_name.as_str()) {
            def.fit_after(Some(was), fx, frame);
        }
    }
}

/// Put what a plugin wrote onto the document's copy of its instance.
pub fn keep(fx: &mut EffectInstance, pressed: Pressed, at: Rational) {
    for (row, value) in pressed.rows {
        if let Some(param) = fx.params.iter_mut().find(|p| p.id == row) {
            write_row(&mut param.value, value, at);
        }
    }
    fx.set_plugin_state(pressed.memory.as_deref().unwrap_or(&[]));
}

/// Put a value the plugin wrote onto the document's row at `at`, keeping the
/// row's animation: a static row takes the value, a keyed row gets a key
/// there, and a row an expression drives stays the expression's.
pub fn write_row(value: &mut EffectValue, written: Value, at: Rational) {
    fn set(property: &mut Property, v: f64, at: Rational) {
        if let Animation::Static(held) = property.animation.base_mut() {
            *held = v;
            return;
        }
        if matches!(property.animation.base(), Animation::Expression(_)) {
            return;
        }
        property.insert_key_preserving_shape(at);
        if let Animation::Keyframed(keys) = property.animation.base_mut() {
            let there = keys
                .iter_mut()
                .find(|key| (key.time.to_f64() - at.to_f64()).abs() < 1e-9);
            if let Some(key) = there {
                key.value = v;
            }
        }
    }
    match (value, written) {
        (EffectValue::Float(property), Value::Float(v)) => set(property, f64::from(v), at),
        (EffectValue::Float(property), Value::Int(v)) => set(property, f64::from(v), at),
        (EffectValue::Bool(held), Value::Bool(v)) => *held = v,
        (EffectValue::Choice(held), Value::Choice(v)) => *held = v,
        (EffectValue::Colour(channels), Value::Colour(colour)) => {
            for (property, v) in channels.iter_mut().zip(colour) {
                set(property, f64::from(v), at);
            }
        }
        _ => {}
    }
}

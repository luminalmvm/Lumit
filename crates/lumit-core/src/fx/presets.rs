//! Built-in presets: a few named settings an effect ships with, picked from
//! the effect's own menu. Each effect lists its own in its file
//! ([`EffectDef::presets`](crate::fx::registry::EffectDef::presets)), so a new
//! one is a line beside the controls it sets.
//!
//! Applying one sets the effect it is picked on. Every control goes back to
//! its default first, or only the ones in its scope, so it looks the same
//! whatever was there before, except the layers it reads. Keyframes are laid
//! from the playhead, so a reveal or a hide lands where it is wanted.

use crate::anim::{Animation, Keyframe, Property, SideInterp, EASY_EASE};
use crate::model::{EffectInstance, EffectValue};
use crate::time::Rational;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectPreset {
    /// What the menu says. An engine label, so it is translated.
    pub name: &'static str,
    /// The controls it sets, by id. Anything left out is at its default.
    pub values: &'static [(&'static str, PresetValue)],
    pub scope: Option<&'static [&'static str]>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PresetValue {
    Float(f64),
    Choice(u32),
    Bool(bool),
    /// Scene-linear RGBA.
    Colour([f64; 4]),
    /// Keyframes eased in and out, each a time in seconds after the playhead
    /// and a value: something moving from one state to another.
    Keys(&'static [(f64, f64)]),
    /// The same, eased out only: each step starts at once and settles, for
    /// something arriving or leaving.
    KeysOut(&'static [(f64, f64)]),
    /// Keyframes that say how each one is reached and left: a motion drawn
    /// key by key, as a hand-made animation has it.
    Curve(&'static [CurveKey]),
}

/// One key of a [`PresetValue::Curve`]: a time in seconds after the playhead,
/// a value, and how the motion arrives at it and leaves it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveKey {
    pub at: f64,
    pub value: f64,
    pub arrive: Side,
    pub leave: Side,
}

/// One side of a [`CurveKey`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Side {
    /// The value jumps at the next key.
    Hold,
    Linear,
    /// A speed in value units a second and an influence, a share of the span
    /// from 0 to 1, as the graph editor's handles have them.
    Ease(f64, f64),
}

impl Side {
    fn interp(self) -> SideInterp {
        match self {
            Side::Hold => SideInterp::Hold,
            Side::Linear => SideInterp::Linear,
            Side::Ease(speed, influence) => SideInterp::Bezier { speed, influence },
        }
    }
}

/// A [`CurveKey`], short enough for a table of them.
#[must_use]
pub const fn key(at: f64, value: f64, arrive: Side, leave: Side) -> CurveKey {
    CurveKey {
        at,
        value,
        arrive,
        leave,
    }
}

#[must_use]
pub fn presets(inst: &EffectInstance) -> &'static [EffectPreset] {
    let name = inst.effect.match_name.as_str();
    crate::fx::builtins::def(name).map_or(&[], |d| d.presets())
}

/// Set `inst` to `preset`, with any keyframes starting at layer time `at`, on
/// a comp `raster` (width, height) so positions start where a fresh effect's
/// would. The layers its rows read, those rows' own switches, and the seed are
/// kept.
pub fn apply(inst: &mut EffectInstance, preset: &EffectPreset, at: Rational, raster: (f64, f64)) {
    if let Some(fresh) =
        crate::fx::builtins::instantiate_for_raster(&inst.effect.match_name, raster.0, raster.1)
    {
        apply_over(inst, preset, at, &fresh);
    }
}

/// [`apply`] with every control first going back to `fresh` in place of a
/// new effect's: a 3D model's material starts from its file's own values.
pub fn apply_over(
    inst: &mut EffectInstance,
    preset: &EffectPreset,
    at: Rational,
    fresh: &EffectInstance,
) {
    // A transition's look leaves which clip it is on as it was.
    let kept = crate::sequence::transition::kept_rows(&inst.effect.match_name);
    let keeps = |id: &str, v: &EffectValue| {
        matches!(v, EffectValue::Layer(_) | EffectValue::Seed(_))
            || id.ends_with("_placement")
            || id == crate::fx::schema::MATTE_INVERT_PARAM
            || id == crate::fx::schema::MATTE_CHANNEL_PARAM
            || kept.contains(&id)
    };
    let owned = |id: &str| preset.scope.is_none_or(|rows| rows.contains(&id));
    for p in &mut inst.params {
        if keeps(&p.id, &p.value) || !owned(&p.id) {
            continue;
        }
        if let Some(d) = fresh.params.iter().find(|d| d.id == p.id) {
            p.value = d.value.clone();
        }
    }
    for (id, value) in preset.values {
        let Some(p) = inst.params.iter_mut().find(|p| p.id == *id) else {
            continue;
        };
        p.value = match *value {
            PresetValue::Float(v) => EffectValue::Float(Property::fixed(v)),
            PresetValue::Choice(c) => EffectValue::Choice(c),
            PresetValue::Bool(b) => EffectValue::Bool(b),
            PresetValue::Colour(c) => EffectValue::Colour(c.map(Property::fixed)),
            PresetValue::Keys(keys) | PresetValue::KeysOut(keys) => {
                let out = matches!(value, PresetValue::KeysOut(_));
                let mut keys: Vec<Keyframe> = keys
                    .iter()
                    .filter_map(|&(t, value)| {
                        let after = Rational::new((t * 1000.0).round() as i64, 1000).ok()?;
                        Some(Keyframe {
                            time: at.checked_add(after).ok()?,
                            value,
                            interp_in: EASY_EASE,
                            interp_out: EASY_EASE,
                        })
                    })
                    .collect();
                if out {
                    ease_out(&mut keys);
                }
                EffectValue::Float(Property {
                    animation: Animation::Keyframed(keys),
                    extra: serde_json::Map::new(),
                })
            }
            PresetValue::Curve(keys) => {
                let keys: Vec<Keyframe> = keys
                    .iter()
                    .filter_map(|k| {
                        let after = Rational::from_f64_on_grid(k.at, 100_000_000).ok()?;
                        Some(Keyframe {
                            time: at.checked_add(after).ok()?,
                            value: k.value,
                            interp_in: k.arrive.interp(),
                            interp_out: k.leave.interp(),
                        })
                    })
                    .collect();
                EffectValue::Float(Property {
                    animation: Animation::Keyframed(keys),
                    extra: serde_json::Map::new(),
                })
            }
        };
    }
}

/// An ease-out on every step, `cubic-bezier(0.33, 1, 0.68, 1)` in After
/// Effects' terms: the outgoing handle covers the whole step in its first
/// third, and the incoming one arrives flat over the last third. Gentler than
/// an interface's ease-out, so a one-second reveal still reads as one.
fn ease_out(keys: &mut [Keyframe]) {
    for i in 1..keys.len() {
        let span = (keys[i].time.to_f64() - keys[i - 1].time.to_f64()).max(1e-6);
        let step = keys[i].value - keys[i - 1].value;
        keys[i - 1].interp_out = SideInterp::Bezier {
            speed: step / (0.33 * span),
            influence: 0.33,
        };
        keys[i].interp_in = SideInterp::Bezier {
            speed: 0.0,
            influence: 0.32,
        };
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::fx::schema::ParamKind;

    /// A preset naming a row its effect hasn't got, or the wrong kind of value
    /// for it, would quietly do nothing.
    #[test]
    fn every_preset_sets_rows_its_effect_has() {
        let materials = crate::model_material::MATERIAL_DEFS.builtins();
        let looks = crate::sequence::transition::TABLE.iter().filter_map(|k| {
            let def = crate::fx::catalogue::BUILTIN_DEFS.get(k.name)?;
            Some((def, k.looks))
        });
        let defs = crate::fx::catalogue::BUILTIN_DEFS.iter().chain(materials);
        for (def, presets) in defs.map(|d| (d, d.presets())).chain(looks) {
            let schema = def.schema();
            for preset in presets {
                for id in preset.scope.unwrap_or_default() {
                    assert!(
                        schema.params.iter().any(|p| p.id == *id),
                        "{} preset {:?} owns {id}",
                        schema.match_name,
                        preset.name
                    );
                }
                for (id, value) in preset.values {
                    let row = schema.params.iter().find(|p| p.id == *id);
                    let fits = match (row.map(|r| &r.kind), value) {
                        (
                            Some(
                                ParamKind::Float { .. }
                                | ParamKind::Slider { .. }
                                | ParamKind::Int { .. }
                                | ParamKind::Angle { .. },
                            ),
                            PresetValue::Float(_)
                            | PresetValue::Keys(_)
                            | PresetValue::KeysOut(_)
                            | PresetValue::Curve(_),
                        ) => true,
                        (Some(ParamKind::Choice { options, .. }), PresetValue::Choice(c)) => {
                            (*c as usize) < options.len()
                        }
                        (Some(ParamKind::Bool { .. }), PresetValue::Bool(_)) => true,
                        (Some(ParamKind::Colour { .. }), PresetValue::Colour(_)) => true,
                        _ => false,
                    };
                    // And a number within the row's hard range.
                    let within = |v: f64, lo: Option<f64>, hi: Option<f64>| {
                        lo.is_none_or(|lo| v >= lo) && hi.is_none_or(|hi| v <= hi)
                    };
                    let in_range = match (row.map(|r| &r.kind), value) {
                        (Some(ParamKind::Float { hard, .. }), PresetValue::Float(v)) => {
                            within(*v, hard.0, hard.1)
                        }
                        (Some(ParamKind::Slider { range, .. }), PresetValue::Float(v)) => {
                            within(*v, Some(range.0), Some(range.1))
                        }
                        (Some(ParamKind::Int { hard, .. }), PresetValue::Float(v)) => {
                            within(*v, hard.0.map(|x| x as f64), hard.1.map(|x| x as f64))
                        }
                        (Some(ParamKind::Float { hard, .. }), PresetValue::Curve(keys)) => {
                            keys.iter().all(|k| within(k.value, hard.0, hard.1))
                        }
                        (Some(ParamKind::Int { hard, .. }), PresetValue::Curve(keys)) => {
                            keys.iter().all(|k| {
                                within(k.value, hard.0.map(|x| x as f64), hard.1.map(|x| x as f64))
                            })
                        }
                        _ => true,
                    };
                    assert!(
                        fits && in_range,
                        "{} preset {:?} sets {id} wrongly",
                        schema.match_name,
                        preset.name
                    );
                }
            }
        }
    }

    #[test]
    fn a_scoped_preset_leaves_other_rows_alone() {
        let set = |inst: &mut EffectInstance, id: &str, v: f64| {
            let p = inst.params.iter_mut().find(|p| p.id == id).unwrap();
            p.value = EffectValue::Float(Property::fixed(v));
        };
        let get = |inst: &EffectInstance, id: &str| match &inst
            .params
            .iter()
            .find(|p| p.id == id)
            .unwrap()
            .value
        {
            EffectValue::Float(p) => p.value_at(0.0),
            _ => f64::NAN,
        };
        let mut inst = crate::fx::builtins::instantiate("particulate").unwrap();
        for (id, v) in [
            ("emitter_position_x", 123.0),
            ("particle_size", 9.0),
            ("force_strength", 77.0),
            ("weight", 5.0),
        ] {
            set(&mut inst, id, v);
        }
        assert!(!presets(&inst).is_empty());
        let physical =
            crate::fx::builtins::instantiate_for_raster("particulate", 1.0, 1.0).unwrap();
        let pick = |name| *presets(&physical).iter().find(|p| p.name == name).unwrap();
        apply(&mut inst, &pick("Burst"), Rational::ZERO, (1920.0, 1080.0));
        apply(&mut inst, &pick("Float"), Rational::ZERO, (1920.0, 1080.0));
        assert_eq!(get(&inst, "emitter_position_x"), 123.0);
        assert_eq!(get(&inst, "particle_size"), 9.0);
        assert_eq!(get(&inst, "physical_rate"), 260_000.0);
        assert_eq!(get(&inst, "weight"), 25.0);
        assert_eq!(get(&inst, "force_strength"), 3000.0);
    }
}

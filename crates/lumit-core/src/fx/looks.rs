use crate::anim::Property;
use crate::model::{EffectInstance, EffectValue};

enum Set {
    Number(f64),
    Pick(u32),
    On(bool),
    Colour([f64; 3]),
    Curve(&'static [[f32; 2]]),
}

use Set::{Colour, Curve, Number, On, Pick};

type Step = (&'static str, &'static [(&'static str, Set)]);
type Stack = (&'static str, &'static [Step]);

const LOOKS: &[Stack] = &[
    (
        "Day for night",
        &[(
            "correction",
            &[
                ("exposure", Number(-1.1)),
                ("contrast", Number(105.0)),
                ("saturation", Number(50.0)),
                ("highlights", Number(-60.0)),
                ("gain", Colour([0.62, 0.86, 1.3])),
            ],
        )],
    ),
    (
        "Infrared colour",
        &[(
            "correction",
            &[
                ("mixer_red", Colour([0.2, 1.6, -0.8])),
                ("mixer_green", Colour([0.25, 0.05, 0.7])),
                ("mixer_blue", Colour([0.0, 0.1, 0.9])),
                ("contrast", Number(110.0)),
            ],
        )],
    ),
    (
        "Infrared black and white",
        &[(
            "black_and_white",
            &[
                ("reds", Number(60.0)),
                ("yellows", Number(140.0)),
                ("greens", Number(170.0)),
                ("cyans", Number(20.0)),
                ("blues", Number(-60.0)),
                ("magentas", Number(40.0)),
            ],
        )],
    ),
    (
        "Polarised sky",
        &[(
            "hue_saturation",
            &[
                ("blues_saturation", Number(35.0)),
                ("blues_lightness", Number(-30.0)),
                ("cyans_saturation", Number(25.0)),
                ("cyans_lightness", Number(-25.0)),
                ("greens_saturation", Number(15.0)),
            ],
        )],
    ),
    (
        "X-ray",
        &[(
            "tritone",
            &[
                ("shadows", Colour([0.8, 0.95, 1.0])),
                ("midtones", Colour([0.05, 0.17, 0.28])),
                ("highlights", Colour([0.0, 0.004, 0.012])),
            ],
        )],
    ),
    (
        "Solarised",
        &[
            ("black_and_white", &[]),
            (
                "curves",
                &[(
                    "master",
                    Curve(&[[0.0, 0.0], [0.1, 0.4], [0.35, 0.04], [1.0, 0.0]]),
                )],
            ),
        ],
    ),
];

const STYLISE: &[Stack] = &[
    (
        "Cartoon",
        &[
            ("median", &[("radius", Number(10.0))]),
            ("posterize", &[("levels", Number(9.0)), ("blend", Pick(25))]),
            ("saturation", &[("saturation", Number(140.0))]),
            ("find_edges", &[("blend", Pick(2))]),
        ],
    ),
    (
        "Colour edges",
        &[
            ("find_edges", &[("invert", On(true))]),
            ("rgb_split", &[("amount", Number(10.0))]),
        ],
    ),
    (
        "Dark glow",
        &[("blur", &[("radius", Number(40.0)), ("blend", Pick(1))])],
    ),
];

type Named = Vec<(&'static str, Vec<EffectInstance>)>;

fn built(stacks: &[Stack]) -> Named {
    let step = |(effect, sets): &Step| {
        let mut inst = crate::fx::builtins::instantiate(effect)?;
        for (id, value) in *sets {
            let param = inst.params.iter_mut().find(|p| p.id == *id)?;
            param.value = match value {
                Number(v) => EffectValue::Float(Property::fixed(*v)),
                Pick(v) => EffectValue::Choice(*v),
                On(v) => EffectValue::Bool(*v),
                Colour([r, g, b]) => EffectValue::Colour([*r, *g, *b, 1.0].map(Property::fixed)),
                Curve(points) => EffectValue::Curve(points.to_vec()),
            };
        }
        Some(inst)
    };
    stacks
        .iter()
        .filter_map(|(name, steps)| Some((*name, steps.iter().map(step).collect::<Option<_>>()?)))
        .collect()
}

#[must_use]
pub fn looks() -> Named {
    built(LOOKS)
}

#[must_use]
pub fn stylise() -> Named {
    built(STYLISE)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_grade_panel_can_wear_every_look() {
        for (name, effects) in looks() {
            for e in effects {
                assert!(
                    crate::grade::is_grade(&e),
                    "{name}: {}",
                    e.effect.match_name
                );
            }
        }
    }

    #[test]
    fn every_look_sets_rows_its_effects_have() {
        for (stacks, made) in [(LOOKS, looks()), (STYLISE, stylise())] {
            assert_eq!(
                stacks.len(),
                made.len(),
                "a look names a row that is not there"
            );
            for ((name, steps), (_, effects)) in stacks.iter().zip(&made) {
                for ((effect, sets), inst) in steps.iter().zip(effects) {
                    let fresh = crate::fx::builtins::instantiate(effect).unwrap();
                    for (id, _) in *sets {
                        let kind =
                            |e: &EffectInstance| std::mem::discriminant(e.param(id).unwrap());
                        assert_eq!(kind(inst), kind(&fresh), "{name}: {effect} {id}");
                    }
                }
            }
        }
    }
}

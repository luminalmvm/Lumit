//! The looks Film ships with, listed in the Effects & presets panel as the
//! Film group. Halation is one of them, so a search for it finds Film.

use crate::anim::Property;
use crate::model::{EffectInstance, EffectValue};

enum Set {
    Number(f32),
    On(bool),
    Pick(u32),
}

use Set::{Number, On, Pick};

pub fn presets() -> Vec<(&'static str, EffectInstance)> {
    let looks: [(&str, &[(&str, Set)]); 16] = [
        (
            "Halation",
            &[
                ("colour", On(false)),
                ("grain", On(false)),
                ("backing", Pick(3)),
            ],
        ),
        ("Cinema 500T", &[]),
        ("Cinema 250D", &[("stock", Pick(1))]),
        (
            "Night lights",
            &[
                ("backing", Pick(3)),
                ("halation_amount", Number(150.0)),
                ("bloom", On(true)),
                ("bloom_amount", Number(15.0)),
            ],
        ),
        (
            "Super 16",
            &[
                ("stock", Pick(1)),
                ("format", Pick(2)),
                ("weave", On(true)),
                ("weave_amount", Number(50.0)),
            ],
        ),
        (
            "Home movie",
            &[
                ("stock", Pick(14)),
                ("format", Pick(0)),
                ("backing", Pick(2)),
                ("weave", On(true)),
                ("weave_amount", Number(200.0)),
                ("flicker", On(true)),
            ],
        ),
        (
            "Portrait",
            &[
                ("stock", Pick(5)),
                ("format", Pick(4)),
                ("print_stock", Pick(2)),
            ],
        ),
        ("Slide", &[("stock", Pick(16)), ("format", Pick(4))]),
        (
            "Film grain",
            &[
                ("colour", On(false)),
                ("halation", On(false)),
                ("format", Pick(2)),
            ],
        ),
        ("Pushed one stop", &[("push", Number(1.0))]),
        (
            "Pushed two stops",
            &[("push", Number(2.0)), ("grain_amount", Number(150.0))],
        ),
        ("Pulled one stop", &[("push", Number(-1.0))]),
        (
            "Cross processed",
            &[
                ("push", Number(2.0)),
                ("interlayer", Number(250.0)),
                ("contrast", Number(140.0)),
                ("green", Number(3.0)),
                ("blue", Number(-4.0)),
            ],
        ),
        (
            "Expired",
            &[
                ("stock", Pick(8)),
                ("push", Number(-1.0)),
                ("interlayer", Number(40.0)),
                ("contrast", Number(85.0)),
                ("red", Number(2.0)),
                ("green", Number(-3.0)),
                ("grain_amount", Number(200.0)),
                ("dust", Number(30.0)),
            ],
        ),
        (
            "Warm print",
            &[("red", Number(3.0)), ("blue", Number(-3.0))],
        ),
        (
            "Cool print",
            &[("red", Number(-3.0)), ("blue", Number(3.0))],
        ),
    ];
    looks
        .into_iter()
        .filter_map(|(name, sets)| {
            let mut inst = crate::fx::builtins::instantiate("film")?;
            for (id, value) in sets {
                if let Some(param) = inst.params.iter_mut().find(|p| p.id == *id) {
                    param.value = match value {
                        Number(v) => EffectValue::Float(Property::fixed(f64::from(*v))),
                        On(v) => EffectValue::Bool(*v),
                        Pick(v) => EffectValue::Choice(*v),
                    };
                }
            }
            Some((name, inst))
        })
        .collect()
}

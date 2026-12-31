use crate::fx::presets::EffectPreset;
use crate::fx::presets::PresetValue::{Bool, Choice, Float};

pub(super) const PRESETS: &[EffectPreset] = &[
    EffectPreset {
        name: "Print",
        scope: None,
        values: &[("view", Float(1.62))],
    },
    EffectPreset {
        name: "Light table",
        scope: None,
        values: &[
            ("stock", Choice(1)),
            ("direction", Choice(1)),
            ("view", Float(1.95)),
            ("speed", Float(0.2)),
            ("step", Float(6.0)),
            ("soundtrack", Bool(false)),
            ("curl", Float(14.0)),
            ("wear", Float(6.0)),
        ],
    },
    EffectPreset {
        name: "Negative",
        scope: None,
        values: &[
            ("stock", Choice(2)),
            ("direction", Choice(1)),
            ("view", Float(2.5)),
            ("speed", Float(0.3)),
            ("step", Float(6.0)),
            ("soundtrack", Bool(false)),
            ("curl", Float(26.0)),
            ("wear", Float(14.0)),
        ],
    },
    EffectPreset {
        name: "Projector",
        scope: None,
        values: &[
            ("format", Choice(1)),
            ("view", Float(1.62)),
            ("speed", Float(3.0)),
            ("movement", Choice(1)),
            ("step", Float(2.0)),
            ("curl", Float(0.0)),
            ("backlight", Float(110.0)),
            ("wear", Float(42.0)),
            ("weave", Float(45.0)),
        ],
    },
    EffectPreset {
        name: "Home movie",
        scope: None,
        values: &[
            ("format", Choice(0)),
            ("stock", Choice(1)),
            ("view", Float(1.7)),
            ("speed", Float(3.0)),
            ("movement", Choice(1)),
            ("step", Float(2.0)),
            ("soundtrack", Bool(false)),
            ("curl", Float(10.0)),
            ("backlight", Float(105.0)),
            ("wear", Float(75.0)),
            ("weave", Float(80.0)),
        ],
    },
    EffectPreset {
        name: "70 mm",
        scope: None,
        values: &[
            ("format", Choice(3)),
            ("direction", Choice(1)),
            ("view", Float(1.95)),
            ("speed", Float(0.25)),
            ("step", Float(6.0)),
            ("soundtrack", Bool(false)),
            ("curl", Float(22.0)),
            ("wear", Float(8.0)),
        ],
    },
];

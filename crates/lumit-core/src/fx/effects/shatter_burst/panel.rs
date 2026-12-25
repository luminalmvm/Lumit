use crate::fx::presets::{EffectPreset, PresetValue};
use crate::fx::schema::{EnabledCond, EnabledWhen, ParamGroup};

pub(super) const SHATTER_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "colour",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "colour_2",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "body_opacity",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "clarity",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "refraction",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
    EnabledWhen {
        param: "density",
        on: "layer_texture",
        cond: EnabledCond::BoolIs(false),
    },
];

pub(super) const SHATTER_BURST_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "Shards",
        params: &[
            "shard_size",
            "density",
            "gap",
            "stretch",
            "jagged",
            "tumble",
            "tumble_variation",
            "tilt_range",
            "spin",
            "thickness",
        ],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Glass",
        params: &[
            "colour",
            "colour_2",
            "edge_colour",
            "edge_width",
            "body_opacity",
            "clarity",
            "refraction",
            "facets",
        ],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Light",
        params: &[
            "light_direction",
            "shine",
            "heat",
            "highlight",
            "highlight_width",
            "bevel",
            "bevel_inset",
            "reflection",
        ],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
];

const SHATTER_HIT: &[(&str, PresetValue)] = &[
    (
        "disperse",
        PresetValue::KeysOut(&[(0.0, 0.0), (0.8, 100.0)]),
    ),
    ("mix", PresetValue::Keys(&[(0.0, 0.0), (0.04, 100.0)])),
];

pub(super) const SHATTER_PRESETS: &[EffectPreset] = &[
    EffectPreset {
        name: "Hit",
        scope: None,
        values: SHATTER_HIT,
    },
    EffectPreset {
        name: "Amber hit",
        scope: None,
        values: &[
            SHATTER_HIT[0],
            SHATTER_HIT[1],
            ("colour", PresetValue::Colour([0.55, 0.03, 0.0, 1.0])),
            ("colour_2", PresetValue::Colour([1.0, 0.45, 0.02, 1.0])),
            ("edge_colour", PresetValue::Colour([1.0, 0.8, 0.25, 1.0])),
            ("heat", PresetValue::Float(70.0)),
        ],
    },
    EffectPreset {
        name: "Break apart",
        scope: None,
        values: &[
            ("layer_texture", PresetValue::Bool(true)),
            (
                "disperse",
                PresetValue::KeysOut(&[(0.0, 0.0), (1.2, 100.0)]),
            ),
            ("start_radius", PresetValue::Float(4000.0)),
            ("speed", PresetValue::Float(1.5)),
            ("shard_size", PresetValue::Float(110.0)),
            ("gap", PresetValue::Float(6.0)),
            ("stretch", PresetValue::Float(20.0)),
            ("jagged", PresetValue::Float(60.0)),
            ("tumble", PresetValue::Float(0.6)),
            ("edge_width", PresetValue::Float(2.0)),
            ("shine", PresetValue::Float(60.0)),
            ("highlight", PresetValue::Float(20.0)),
            ("bevel", PresetValue::Float(0.0)),
            ("reflection", PresetValue::Float(15.0)),
            ("facets", PresetValue::Float(0.0)),
        ],
    },
];

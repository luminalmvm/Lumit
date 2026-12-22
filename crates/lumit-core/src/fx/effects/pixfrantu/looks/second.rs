use super::Colour;
use super::{key, Bool, Choice, Curve, EffectPreset, Float, E, H, L};

pub(super) const MELTDOWN: EffectPreset = EffectPreset {
    name: "Meltdown",
    scope: None,
    values: &[
        ("preset", Choice(14)),
        ("shift_count", Float(50.0)),
        (
            "shift_across",
            Curve(&[
                key(0.24707031, 0.0, L, L),
                key(0.28125, 330.0, L, L),
                key(0.31445312, 0.0, L, L),
                key(0.60644531, 0.0, L, L),
                key(0.625, 400.0, E(20190.3158, 0.1667), E(-7672.32, 0.1667)),
                key(0.67382812, 0.0, E(-7672.32, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(255.6)),
        ("shift_width_vary", Float(0.0)),
        (
            "shift_height",
            Curve(&[
                key(0.5390625, 25.0, L, L),
                key(0.58398438, 279.0, L, L),
                key(
                    0.62890625,
                    769.0,
                    E(10215.8609, 0.1667),
                    E(-10215.8609, 0.1667),
                ),
                key(0.67382812, 279.0, E(-10215.8609, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_height_vary", Float(25.0)),
        (
            "s1_count",
            Curve(&[
                key(0.3125, 1.0, E(0.0, 0.1667), E(329.67, 0.1667)),
                key(0.34375, 12.0, E(329.67, 0.1667), E(-27.4725, 0.1667)),
                key(0.71875, 1.0, E(-27.4725, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        ("s1_line", Float(390.0)),
        ("s1_size", Float(310.0)),
        ("time_on", Bool(true)),
        ("time_rate", Float(30.0)),
        (
            "s1_opacity",
            Curve(&[
                key(0.11230469, 0.0, H, H),
                key(0.1796875, 100.0, H, H),
                key(0.42675781, 0.0, H, H),
            ]),
        ),
        ("s1_colour", Colour([1.0, 0.0, 0.0, 1.0])),
        ("s1_blend", Choice(24)),
        ("s1_on", Bool(true)),
        ("s2_kind", Choice(3)),
        ("s2_count", Float(10.0)),
        ("s2_size", Float(50.0)),
        (
            "s2_opacity",
            Curve(&[
                key(0.42675781, 0.0, H, H),
                key(0.47167969, 50.0, H, H),
                key(0.51660156, 0.0, H, H),
            ]),
        ),
        ("s2_on", Bool(true)),
        ("s3_kind", Choice(4)),
        ("s3_count", Float(10.0)),
        ("s3_line", Float(7.0)),
        ("s3_size", Float(170.0)),
        (
            "s3_opacity",
            Curve(&[
                key(0.38183594, 0.0, H, H),
                key(0.42675781, 98.0, H, H),
                key(0.47167969, 98.0, H, H),
            ]),
        ),
        ("s3_colour", Colour([0.2369, 1.0, 0.0, 1.0])),
        ("s3_on", Bool(true)),
        ("split_on", Bool(true)),
        ("pulse", Choice(5)),
        (
            "pulse_gate",
            Curve(&[
                key(0.13476562, 0.0, H, H),
                key(0.15722656, 1.0, H, H),
                key(0.1796875, 0.0, H, H),
                key(0.44921875, 0.0, H, H),
                key(0.48292969, 1.0, H, H),
                key(0.51660156, 0.0, H, H),
            ]),
        ),
        ("red_across", Float(0.0)),
        ("blue_across", Float(0.0)),
        (
            "blue_down",
            Curve(&[
                key(0.13476562, 0.0, E(0.0, 0.1667), E(0.0, 1.0)),
                key(0.26953125, 300.0, L, L),
                key(0.29199219, -1226.0, L, L),
                key(0.42675781, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
    ],
};

pub(super) const MIRROR_CRASH: EffectPreset = EffectPreset {
    name: "Mirror crash",
    scope: None,
    values: &[
        ("preset", Choice(15)),
        ("shift_on", Bool(false)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(1.7143)),
        (
            "warp_distance",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.04, 50.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.08, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.2, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.28, 300.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.36, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.04, 5.0, L, L),
                key(0.2, 5.0, L, L),
                key(0.28, -82.5, L, L),
                key(0.36, 0.0, L, L),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.04, -5.0, L, L),
                key(0.2, -5.0, L, L),
                key(0.28, 122.5, L, L),
                key(0.36, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const NEON_TEAR: EffectPreset = EffectPreset {
    name: "Neon tear",
    scope: None,
    values: &[
        ("preset", Choice(16)),
        ("shift_count", Float(1000.0)),
        ("shift_across", Float(0.0)),
        (
            "shift_down",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9245)),
                key(0.36, 500.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(0.72, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(11.0)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(200.0)),
        ("shift_height_vary", Float(0.0)),
    ],
};

pub(super) const NIGHT_SHIFT: EffectPreset = EffectPreset {
    name: "Night shift",
    scope: None,
    values: &[
        ("preset", Choice(17)),
        ("shift_blend", Choice(super::super::CUSTOM_BLEND)),
        (
            "shift_blend_index",
            Curve(&[
                key(0.0984375, 2.0, H, H),
                key(0.1125, 0.0, H, H),
                key(0.140625, 9.0, H, H),
                key(0.1546875, 17.0, H, H),
                key(0.16875, 0.0, H, H),
            ]),
        ),
        (
            "shift_mix",
            Curve(&[
                key(0.0, 0.0, H, H),
                key(0.0421875, 100.0, H, H),
                key(0.1875, 100.0, H, H),
                key(0.253125, 100.0, H, H),
                key(0.2671875, 0.0, H, H),
            ]),
        ),
        (
            "shift_count",
            Curve(&[
                key(0.16875, 5.0, L, L),
                key(0.1828125, 30.6, L, L),
                key(0.2109375, 39.7, L, L),
            ]),
        ),
        (
            "shift_across",
            Curve(&[key(0.225, 310.0, L, L), key(0.2390625, 0.0, L, L)]),
        ),
        (
            "shift_width",
            Curve(&[
                key(0.1125, 48.7, L, L),
                key(0.1265625, 1.0, L, L),
                key(0.140625, 597.0, L, L),
                key(0.1546875, 271.0, L, L),
                key(0.2109375, 81.0, L, L),
            ]),
        ),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(1025.0)),
        ("shift_height_vary", Float(0.0)),
        ("s1_count", Float(10.0)),
        ("s1_line", Float(170.0)),
        ("s1_size", Float(220.0)),
        ("time_on", Bool(true)),
        ("time_rate", Float(30.0)),
        (
            "s1_opacity",
            Curve(&[
                key(0.1125, 0.0, H, H),
                key(0.1265625, 100.0, H, H),
                key(0.2109375, 0.0, H, H),
            ]),
        ),
        ("s1_colour", Colour([0.0, 1.0, 1.0, 1.0])),
        ("s1_blend", Choice(9)),
        ("s1_on", Bool(true)),
    ],
};

pub(super) const OVERDRIVE: EffectPreset = EffectPreset {
    name: "Overdrive",
    scope: None,
    values: &[
        ("preset", Choice(18)),
        ("shift_count", Float(62.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 0.9318)),
                key(0.05582031, 4960.0, L, L),
                key(0.06695312, -5620.0, L, L),
                key(0.15625, 0.0, E(0.0, 0.7915), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(50.0)),
        ("shift_width_vary", Float(1160.0)),
        ("shift_height", Float(760.0)),
        ("shift_height_vary", Float(500.0)),
        ("warp_on", Bool(true)),
        (
            "warp_mix",
            Curve(&[
                key(0.0, 0.0, H, H),
                key(0.05582031, 100.0, H, H),
                key(0.06695312, 0.0, H, H),
                key(0.10042969, 0.0, H, H),
                key(0.11160156, 100.0, H, H),
                key(0.12277344, 0.0, H, H),
            ]),
        ),
        ("warp_distance", Float(50.0)),
        ("split_on", Bool(true)),
        ("pulse", Choice(3)),
        (
            "pulse_gate",
            Curve(&[
                key(0.03125, 0.0, H, H),
                key(0.0625, 1.0, H, H),
                key(0.125, 0.0, H, H),
            ]),
        ),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.03125, 5.0, L, L),
                key(0.1875, 5.0, L, L),
                key(0.25, 0.0, L, L),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.03125, -5.0, L, L),
                key(0.1875, -5.0, L, L),
                key(0.25, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const PHASE_DRIFT: EffectPreset = EffectPreset {
    name: "Phase drift",
    scope: None,
    values: &[
        ("preset", Choice(19)),
        ("shift_count", Float(50.0)),
        ("shift_across", Float(0.0)),
        (
            "shift_down",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9245)),
                key(0.36, 2020.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(1.0, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(500.0)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(500.0)),
        ("shift_height_vary", Float(2070.0)),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        (
            "red_down",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 1.0)),
                key(0.36, 148.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(1.0, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const PIXEL_STORM: EffectPreset = EffectPreset {
    name: "Pixel storm",
    scope: None,
    values: &[
        ("preset", Choice(20)),
        (
            "shift_count",
            Curve(&[
                key(0.0, 1.0, L, L),
                key(0.12, 102.0, L, L),
                key(0.24, 1.0, L, L),
            ]),
        ),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.12, 560.0, L, L),
                key(0.24, 0.0, L, L),
            ]),
        ),
        (
            "shift_down",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.12, 220.0, L, L),
                key(0.24, 0.0, L, L),
            ]),
        ),
        ("shift_width", Float(50.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(25.0)),
        ("shift_height_vary", Float(25.0)),
        ("time_on", Bool(true)),
        ("time_rate", Float(30.0)),
        ("grain_on", Bool(true)),
        (
            "grain_strength",
            Curve(&[
                key(0.0, 0.0, H, H),
                key(0.08, 25.0, H, H),
                key(0.24, 0.0, H, H),
            ]),
        ),
        ("grain_layers", Float(1.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.0)),
        ("warp_distance", Float(0.0)),
        ("split_on", Bool(true)),
        (
            "split_mix",
            Curve(&[
                key(0.0, 0.0, H, H),
                key(0.12, 100.0, H, H),
                key(0.28, 0.0, H, H),
            ]),
        ),
        ("red_across", Float(5.0)),
        ("green_across", Float(-5.0)),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const SCAN_BURN: EffectPreset = EffectPreset {
    name: "Scan burn",
    scope: None,
    values: &[
        ("preset", Choice(21)),
        (
            "shift_count",
            Curve(&[
                key(0.0, 34.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.16, 355.7, L, L),
                key(0.28, 34.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.44, 34.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.48, 355.7, L, L),
                key(0.52, 34.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.16, 1320.0, L, L),
                key(0.28, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.44, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.48, 50.0, L, L),
                key(0.52, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        (
            "shift_down",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.16, 0.0, L, L),
                key(0.28, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.44, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.48, 0.0, L, L),
                key(0.52, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(1116.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(25.0)),
        ("shift_height_vary", Float(25.0)),
        ("time_on", Bool(true)),
        ("time_rate", Float(30.0)),
    ],
};

pub(super) const SHARD_RAIN: EffectPreset = EffectPreset {
    name: "Shard rain",
    scope: None,
    values: &[
        ("preset", Choice(22)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_tie", Choice(3)),
        (
            "sort_lower",
            Curve(&[
                key(0.0, 25.0, E(0.0, 0.2967), E(0.0, 0.1667)),
                key(0.08, 0.0, E(0.0, 0.1667), E(0.0, 0.3406)),
                key(0.16, 25.0, L, L),
                key(0.64, 0.0, L, L),
                key(0.84, 25.0, E(0.0, 0.3333), E(0.0, 0.185)),
                key(0.88, 24.0, E(0.0, 0.4247), E(0.0, 0.3406)),
                key(0.96, 100.0, E(0.0, 0.2967), E(0.0, 0.1667)),
            ]),
        ),
        (
            "sort_upper",
            Curve(&[
                key(0.0, 100.0, E(0.0, 0.2967), E(0.0, 0.1667)),
                key(0.08, 81.0, E(0.0, 0.1667), E(0.0, 0.3406)),
                key(0.16, 100.0, L, L),
                key(0.64, 17.0, L, L),
                key(0.84, 100.0, E(0.0, 0.3333), E(0.0, 0.185)),
                key(0.88, 94.0, E(0.0, 0.4247), E(0.0, 0.3406)),
                key(0.96, 100.0, E(0.0, 0.2967), E(0.0, 0.1667)),
            ]),
        ),
        ("sort_edge", Float(25.0)),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.84, 0.0, L, L),
                key(0.92, 30.0, L, L),
                key(0.96, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const SIGNAL_DROP: EffectPreset = EffectPreset {
    name: "Signal drop",
    scope: None,
    values: &[
        ("preset", Choice(23)),
        ("shift_count", Float(453.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.7332)),
                key(0.32, 1350.0, E(0.0, 0.0312), E(0.0, 0.05)),
                key(0.52, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(389.2)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(9.0)),
        ("shift_height_vary", Float(0.0)),
    ],
};

pub(super) const SPIN_SORT: EffectPreset = EffectPreset {
    name: "Spin sort",
    scope: None,
    values: &[
        ("preset", Choice(24)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        (
            "sort_angle",
            Curve(&[key(0.44, 0.0, L, L), key(0.48, 360.0, L, L)]),
        ),
        ("sort_tie", Choice(3)),
        (
            "sort_lower",
            Curve(&[
                key(0.0, 100.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.48, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.88, 100.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("sort_upper", Float(55.0)),
        ("sort_edge", Float(25.0)),
    ],
};

pub(super) const STATIC_WAVE: EffectPreset = EffectPreset {
    name: "Static wave",
    scope: None,
    values: &[
        ("preset", Choice(25)),
        ("shift_count", Float(38.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9245)),
                key(0.32, 660.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(0.68, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(1336.5)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(1.0)),
        ("shift_height_vary", Float(260.0)),
        ("split_on", Bool(true)),
        ("red_across", Float(5.0)),
        ("green_across", Float(-5.0)),
        (
            "blue_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 1.0)),
                key(0.32, 148.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(0.68, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
    ],
};

pub(super) const TORN_TAPE: EffectPreset = EffectPreset {
    name: "Torn tape",
    scope: None,
    values: &[
        ("preset", Choice(26)),
        ("shift_count", Float(89.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.7332)),
                key(0.32, 1350.0, E(0.0, 0.0312), E(0.0, 0.05)),
                key(0.52, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
                key(0.68, 10.0, E(0.0, 0.3333), E(0.0, 0.1667)),
                key(0.84, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(511.4)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(223.0)),
        ("shift_height_vary", Float(0.0)),
    ],
};

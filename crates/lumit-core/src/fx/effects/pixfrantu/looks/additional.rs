use super::super::{BURSTS, CENTRE_LINE, PATH_CIRCLES, PATH_RAYS};
use super::{key, Bool, Choice, Colour, Curve, EffectPreset, Float, Keys, H, L};

pub(super) const SINGULARITY: EffectPreset = EffectPreset {
    name: "Singularity",
    scope: None,
    values: &[
        ("preset", Choice(33)),
        (
            "split_mix",
            Keys(&[(0.0, 0.0), (0.05, 100.0), (0.60, 100.0), (0.65, 0.0)]),
        ),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_path", Choice(PATH_RAYS)),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
        ("sort_order", Choice(1)),
        (
            "sort_progress",
            Keys(&[(0.0, 0.0), (0.37, 100.0), (0.46, 100.0), (0.65, 0.0)]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Keys(&[(0.0, 0.0), (0.38, 15.0), (0.53, -3.0), (0.65, 0.0)]),
        ),
        (
            "blue_across",
            Keys(&[(0.0, 0.0), (0.38, -15.0), (0.53, 3.0), (0.65, 0.0)]),
        ),
    ],
};

pub(super) const EVENT_HORIZON: EffectPreset = EffectPreset {
    name: "Event horizon",
    scope: None,
    values: &[
        ("preset", Choice(34)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_path", Choice(PATH_CIRCLES)),
        ("sort_order", Choice(0)),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
        (
            "sort_progress",
            Keys(&[(0.0, 0.0), (0.50, 100.0), (0.70, 74.0), (0.85, 0.0)]),
        ),
        (
            "sort_mix",
            Keys(&[(0.0, 0.0), (0.24, 100.0), (0.63, 100.0), (0.85, 0.0)]),
        ),
    ],
};

pub(super) const CYBERPUNK: EffectPreset = EffectPreset {
    name: "Cyberpunk",
    scope: None,
    values: &[
        ("preset", Choice(35)),
        ("time_on", Bool(true)),
        ("time_rate", Float(18.0)),
        (
            "amount",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.07, 100.0, L, H),
                key(0.17, 20.0, H, L),
                key(0.32, 88.0, L, L),
                key(0.55, 0.0, L, L),
            ]),
        ),
        ("shift_count", Float(60.0)),
        ("shift_height", Float(5.0)),
        ("shift_height_vary", Float(16.0)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(5)),
        ("s1_count", Float(22.0)),
        ("s1_size", Float(15.0)),
        ("s1_line", Float(4.0)),
        ("s1_colour", Colour([0.0, 0.85, 1.0, 1.0])),
        ("s1_blend", Choice(8)),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(2)),
        ("s2_count", Float(35.0)),
        ("s2_size", Float(12.0)),
        ("s2_vary", Float(35.0)),
        ("s2_line", Float(4.0)),
        ("s2_colour", Colour([1.0, 0.0, 0.48, 1.0])),
        ("s2_blend", Choice(8)),
        ("split_on", Bool(true)),
        ("red_across", Float(28.0)),
        ("green_across", Float(-18.0)),
        ("blue_across", Float(21.0)),
    ],
};

pub(super) const CRT_SHUTDOWN: EffectPreset = EffectPreset {
    name: "CRT shutdown",
    scope: None,
    values: &[
        ("preset", Choice(36)),
        ("shift_on", Bool(false)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(26.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.09, 26.0), (0.2, 0.0)]),
        ),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_count", Float(1.0)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        ("s1_colour", Colour([0.0, 0.0, 0.0, 1.0])),
        (
            "s1_opacity",
            Keys(&[(0.0, 0.0), (0.08, 4.0), (0.19, 100.0)]),
        ),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(CENTRE_LINE)),
        ("s2_count", Float(1.0)),
        (
            "s2_size",
            Keys(&[
                (0.0, 30000.0),
                (0.17, 2500.0),
                (0.24, 1600.0),
                (0.36, 12.0),
                (0.45, 1.0),
            ]),
        ),
        (
            "s2_line",
            Keys(&[
                (0.0, 1200.0),
                (0.12, 360.0),
                (0.2, 7.0),
                (0.29, 3.0),
                (0.36, 12.0),
                (0.45, 1.0),
            ]),
        ),
        ("s2_colour", Colour([0.74, 0.96, 1.0, 1.0])),
        (
            "s2_opacity",
            Keys(&[
                (0.0, 0.0),
                (0.08, 0.0),
                (0.19, 100.0),
                (0.37, 100.0),
                (0.45, 0.0),
            ]),
        ),
    ],
};

pub(super) const BARCODE: EffectPreset = EffectPreset {
    name: "Barcode",
    scope: None,
    values: &[
        ("preset", Choice(37)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Float(90.0)),
        ("sort_cell", Float(5.0)),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
        (
            "sort_progress",
            Keys(&[(0.0, 0.0), (0.15, 100.0), (0.43, 100.0), (0.65, 0.0)]),
        ),
        (
            "sort_mix",
            Keys(&[(0.0, 0.0), (0.11, 100.0), (0.46, 100.0), (0.65, 0.0)]),
        ),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_count", Float(1.0)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        (
            "s1_opacity",
            Keys(&[(0.0, 0.0), (0.23, 74.0), (0.4, 74.0), (0.57, 0.0)]),
        ),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(5)),
        ("s2_count", Float(128.0)),
        ("s2_dashes", Float(1.0)),
        ("s2_extra", Float(0.0)),
        ("s2_size", Float(3.0)),
        ("s2_vary", Float(14.0)),
        ("s2_line", Float(30000.0)),
        ("s2_colour", Colour([0.0, 0.0, 0.0, 1.0])),
        (
            "s2_opacity",
            Keys(&[(0.0, 0.0), (0.21, 96.0), (0.42, 96.0), (0.58, 0.0)]),
        ),
    ],
};

pub(super) const GHOST_TRANSMISSION: EffectPreset = EffectPreset {
    name: "Ghost transmission",
    scope: None,
    values: &[
        ("preset", Choice(38)),
        ("time_on", Bool(true)),
        ("time_mode", Choice(BURSTS)),
        ("time_rate", Float(12.0)),
        ("burst_chance", Float(9.0)),
        ("burst_length", Float(2.0)),
        ("burst_rest", Float(14.0)),
        ("shift_count", Float(12.0)),
        ("shift_across", Float(68.0)),
        ("shift_height", Float(2.0)),
        ("shift_height_vary", Float(8.0)),
        ("shift_mix", Float(35.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(18.0)),
        ("warp_distance", Float(12.0)),
        ("warp_speed", Float(0.65)),
        ("split_on", Bool(true)),
        ("red_across", Float(23.0)),
        ("blue_across", Float(-14.0)),
        ("split_mix", Float(25.0)),
        ("grain_on", Bool(true)),
        ("grain_strength", Float(12.0)),
        ("grain_size", Float(1.7)),
    ],
};

pub(super) const WHITEOUT: EffectPreset = EffectPreset {
    name: "Whiteout",
    scope: None,
    values: &[
        ("preset", Choice(39)),
        (
            "warp_mix",
            Keys(&[(0.0, 0.0), (0.05, 100.0), (0.30, 100.0), (0.35, 0.0)]),
        ),
        ("shift_on", Bool(false)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_count", Float(1.0)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        (
            "s1_opacity",
            Keys(&[(0.0, 0.0), (0.08, 100.0), (0.12, 100.0), (0.35, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(10.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.06, 56.0), (0.18, 30.0), (0.35, 0.0)]),
        ),
        ("jpeg_on", Bool(true)),
        ("jpeg_size", Float(24.0)),
        ("jpeg_levels", Float(5.0)),
        ("jpeg_amount", Float(80.0)),
        (
            "jpeg_mix",
            Keys(&[(0.0, 0.0), (0.12, 0.0), (0.19, 72.0), (0.35, 0.0)]),
        ),
    ],
};

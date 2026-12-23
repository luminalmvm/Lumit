use super::super::rows::{
    BURSTS, CENTRE_LINE, DASHES, EITHER_WAY, PATH_CIRCLES, PATH_RAYS, PLUS_SIGNS,
};
use crate::fx::presets::EffectPreset;
use crate::fx::presets::PresetValue::{Bool, Choice, Colour, Float, Keys, KeysHold, KeysLinear};

pub const STANDARD: EffectPreset = EffectPreset {
    name: "Standard",
    scope: None,
    values: &[],
};

pub const HIT: EffectPreset = EffectPreset {
    name: "Hit",
    scope: None,
    values: &[("amount", Keys(&[(0.0, 0.0), (0.08, 100.0), (0.4, 0.0)]))],
};

pub const VHS: EffectPreset = EffectPreset {
    name: "VHS",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(40.0)),
        ("warp_distance", Float(10.0)),
        ("warp_speed", Float(1.5)),
        ("split_on", Bool(true)),
        ("red_across", Float(4.0)),
        ("blue_across", Float(-4.0)),
        ("grain_on", Bool(true)),
        ("grain_size", Float(1.5)),
        ("grain_strength", Float(15.0)),
    ],
};

pub const PIXEL_MELT: EffectPreset = EffectPreset {
    name: "Pixel melt",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Float(90.0)),
        ("sort_lower", Float(3.0)),
        ("sort_upper", Float(90.0)),
        ("sort_progress", Keys(&[(0.0, 0.0), (2.0, 100.0)])),
    ],
};

pub const BROKEN_SIGNAL: EffectPreset = EffectPreset {
    name: "Broken signal",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_mode", Choice(BURSTS)),
        ("burst_chance", Float(20.0)),
        ("burst_length", Float(3.0)),
        ("burst_rest", Float(10.0)),
        ("warp_on", Bool(true)),
        ("warp_distance", Float(60.0)),
        ("split_on", Bool(true)),
        ("jpeg_on", Bool(true)),
    ],
};

pub const DATA_ERROR: EffectPreset = EffectPreset {
    name: "Data error",
    scope: None,
    values: &[
        ("shift_count", Float(20.0)),
        ("jpeg_on", Bool(true)),
        ("jpeg_size", Float(16.0)),
        ("jpeg_amount", Float(35.0)),
        ("jpeg_levels", Float(5.0)),
        ("s3_on", Bool(true)),
        ("split_on", Bool(true)),
        ("red_across", Float(3.0)),
        ("blue_across", Float(-3.0)),
    ],
};

pub const XELOV: EffectPreset = EffectPreset {
    name: "Xelov",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(30.0)),
        (
            "shift_count",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 36.0),
                (0.3, 90.0),
                (0.43, 20.0),
                (0.45, 110.0),
                (0.6, 150.0),
                (0.77, 0.0),
            ]),
        ),
        (
            "shift_across",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 420.0),
                (0.3, 900.0),
                (0.43, 1450.0),
                (0.6, 1100.0),
                (0.77, 0.0),
            ]),
        ),
        (
            "shift_down",
            KeysLinear(&[(0.57, 0.0), (0.6, 130.0), (0.65, 0.0)]),
        ),
        ("shift_direction", Choice(EITHER_WAY)),
        ("shift_width", Float(420.0)),
        ("shift_width_vary", Float(1500.0)),
        ("shift_height", Float(1.0)),
        ("shift_height_vary", Float(80.0)),
        ("shift_blend", Choice(18)),
        ("sort_on", Bool(true)),
        (
            "sort_angle",
            KeysLinear(&[(0.57, 0.0), (0.6, -14.0), (0.65, 0.0)]),
        ),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
        ("sort_shortest", Float(4.0)),
        (
            "sort_progress",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 18.0),
                (0.3, 65.0),
                (0.43, 25.0),
                (0.45, 90.0),
                (0.6, 100.0),
                (0.77, 0.0),
            ]),
        ),
        (
            "sort_mix",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 35.0),
                (0.3, 45.0),
                (0.43, 0.0),
                (0.45, 55.0),
                (0.6, 65.0),
                (0.7, 65.0),
                (0.77, 0.0),
            ]),
        ),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        ("s1_colour", Colour([1.0, 0.008, 0.14, 1.0])),
        (
            "s1_opacity",
            KeysHold(&[
                (0.0, 100.0),
                (0.03, 0.0),
                (0.07, 100.0),
                (0.1, 0.0),
                (0.43, 100.0),
                (0.45, 0.0),
            ]),
        ),
        ("s1_blend", Choice(8)),
        ("s3_on", Bool(true)),
        ("s3_kind", Choice(CENTRE_LINE)),
        ("s3_size", Float(30000.0)),
        ("s3_line", Float(30000.0)),
        ("s3_colour", Colour([0.16, 0.025, 0.045, 1.0])),
        (
            "s3_opacity",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 100.0),
                (0.42, 100.0),
                (0.43, 0.0),
                (0.45, 100.0),
                (0.7, 100.0),
                (0.77, 0.0),
            ]),
        ),
        ("s3_blend", Choice(2)),
        ("grain_on", Bool(true)),
        ("grain_size", Float(0.8)),
        (
            "grain_strength",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 35.0),
                (0.43, 55.0),
                (0.6, 40.0),
                (0.77, 0.0),
            ]),
        ),
        ("grain_colour", Colour([0.7, 0.3, 0.4, 1.0])),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(2.0)),
        (
            "warp_distance",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 5.0),
                (0.5, 12.0),
                (0.57, 12.0),
                (0.6, 90.0),
                (0.65, 0.0),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, 2.0),
                (0.43, 7.0),
                (0.6, -9.0),
                (0.77, 0.0),
            ]),
        ),
        (
            "green_across",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, -1.0),
                (0.43, -3.0),
                (0.6, 5.0),
                (0.77, 0.0),
            ]),
        ),
        (
            "blue_across",
            KeysLinear(&[
                (0.08, 0.0),
                (0.1, -3.0),
                (0.43, -8.0),
                (0.6, 11.0),
                (0.77, 0.0),
            ]),
        ),
        ("pulse", Choice(3)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.57, 1.0), (0.58, 0.0)]),
        ),
        (
            "split_mix",
            KeysHold(&[(0.0, 100.0), (0.57, 6.0), (0.58, 100.0)]),
        ),
    ],
};

pub const SINGULARITY: EffectPreset = EffectPreset {
    name: "Singularity",
    scope: None,
    values: &[
        (
            "split_mix",
            Keys(&[(0.0, 0.0), (0.05, 100.0), (0.6, 100.0), (0.65, 0.0)]),
        ),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_path", Choice(PATH_RAYS)),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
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

pub const EVENT_HORIZON: EffectPreset = EffectPreset {
    name: "Event horizon",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_path", Choice(PATH_CIRCLES)),
        ("sort_order", Choice(0)),
        ("sort_lower", Float(0.0)),
        ("sort_upper", Float(100.0)),
        (
            "sort_progress",
            Keys(&[(0.0, 0.0), (0.5, 100.0), (0.7, 74.0), (0.85, 0.0)]),
        ),
        (
            "sort_mix",
            Keys(&[(0.0, 0.0), (0.24, 100.0), (0.63, 100.0), (0.85, 0.0)]),
        ),
    ],
};

pub const CYBERPUNK: EffectPreset = EffectPreset {
    name: "Cyberpunk",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(18.0)),
        (
            "amount",
            KeysLinear(&[
                (0.0, 0.0),
                (0.07, 100.0),
                (0.15, 100.0),
                (0.17, 20.0),
                (0.32, 88.0),
                (0.55, 0.0),
            ]),
        ),
        ("shift_count", Float(60.0)),
        ("shift_height", Float(5.0)),
        ("shift_height_vary", Float(16.0)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(DASHES)),
        ("s1_count", Float(22.0)),
        ("s1_size", Float(15.0)),
        ("s1_line", Float(4.0)),
        ("s1_colour", Colour([0.0, 0.85, 1.0, 1.0])),
        ("s1_blend", Choice(8)),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(PLUS_SIGNS)),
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

pub const CRT_SHUTDOWN: EffectPreset = EffectPreset {
    name: "CRT shutdown",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(26.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.09, 26.0), (0.2, 0.0)]),
        ),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        ("s1_colour", Colour([0.0, 0.0, 0.0, 1.0])),
        (
            "s1_opacity",
            Keys(&[(0.0, 0.0), (0.08, 4.0), (0.19, 100.0)]),
        ),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(CENTRE_LINE)),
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

pub const BARCODE: EffectPreset = EffectPreset {
    name: "Barcode",
    scope: None,
    values: &[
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
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        (
            "s1_opacity",
            Keys(&[(0.0, 0.0), (0.23, 74.0), (0.4, 74.0), (0.57, 0.0)]),
        ),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(DASHES)),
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

pub const GHOST_TRANSMISSION: EffectPreset = EffectPreset {
    name: "Ghost transmission",
    scope: None,
    values: &[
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

pub const WHITEOUT: EffectPreset = EffectPreset {
    name: "Whiteout",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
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
        (
            "warp_mix",
            Keys(&[(0.0, 0.0), (0.05, 100.0), (0.3, 100.0), (0.35, 0.0)]),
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

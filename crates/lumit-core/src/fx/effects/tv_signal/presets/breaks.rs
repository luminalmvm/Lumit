use super::super::rows::{BOXED_CROSSES, BOXES, CENTRE_LINE, CROSSES, EITHER_WAY};
use crate::fx::presets::EffectPreset;
use crate::fx::presets::PresetValue::{Bool, Choice, Colour, Float, Keys, KeysHold, KeysLinear};

pub const BAD_SECTOR: EffectPreset = EffectPreset {
    name: "Bad sector",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("blur_on", Bool(true)),
        ("blur_size", Float(60.0)),
        ("blur_count", Float(9.0)),
        ("blur_width", Float(380.0)),
        ("blur_width_vary", Float(260.0)),
        ("blur_height", Float(110.0)),
        ("blur_height_vary", Float(90.0)),
        (
            "blur_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.45, 100.0), (0.6, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.4)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.15, 70.0), (0.6, 0.0)]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Keys(&[(0.0, 0.0), (0.15, 110.0), (0.25, -90.0), (0.45, 0.0)]),
        ),
        (
            "green_across",
            Keys(&[(0.0, 0.0), (0.15, 380.0), (0.25, -320.0), (0.45, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub const BLACK_FRAME: EffectPreset = EffectPreset {
    name: "Black frame",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        ("s1_colour", Colour([0.0, 0.0, 0.0, 1.0])),
        (
            "s1_opacity",
            KeysHold(&[
                (0.0, 0.0),
                (0.1, 100.0),
                (0.15, 0.0),
                (0.2, 60.0),
                (0.25, 0.0),
            ]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(14.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.1, 24.0), (0.3, 0.0)]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[(0.0, 0.0), (0.1, -26.0), (0.3, 0.0)]),
        ),
        (
            "red_down",
            KeysLinear(&[(0.0, 0.0), (0.1, 38.0), (0.3, 0.0)]),
        ),
        (
            "green_across",
            KeysLinear(&[(0.05, 0.0), (0.15, 20.0), (0.35, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub const COLD_START: EffectPreset = EffectPreset {
    name: "Cold start",
    scope: None,
    values: &[
        ("shift_count", Float(80.0)),
        (
            "shift_across",
            Keys(&[
                (0.0, 0.0),
                (0.05, 35.0),
                (0.15, 0.0),
                (0.25, 0.0),
                (0.35, 180.0),
                (0.5, 0.0),
                (0.6, 25.0),
                (0.7, 0.0),
            ]),
        ),
        ("shift_width", Float(120.0)),
        ("shift_width_vary", Float(3000.0)),
        ("shift_height", Float(2.0)),
        ("shift_height_vary", Float(20.0)),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[(0.2, 0.0), (0.35, -70.0), (0.5, 0.0)]),
        ),
        (
            "green_across",
            KeysLinear(&[(0.2, 0.0), (0.35, 36.0), (0.5, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub const CRUSHED_BITS: EffectPreset = EffectPreset {
    name: "Crushed bits",
    scope: None,
    values: &[
        ("shift_count", Keys(&[(0.3, 1.0), (0.5, 70.0), (0.9, 1.0)])),
        (
            "shift_across",
            Keys(&[(0.3, 0.0), (0.5, 260.0), (0.9, 0.0)]),
        ),
        ("shift_width", Float(40.0)),
        ("shift_width_vary", Float(260.0)),
        ("shift_height", Float(20.0)),
        ("shift_height_vary", Float(30.0)),
        ("shift_blend", Choice(8)),
        (
            "shift_mix",
            KeysLinear(&[(0.3, 0.0), (0.35, 100.0), (0.85, 100.0), (0.9, 0.0)]),
        ),
        ("sort_on", Bool(true)),
        ("sort_upper", Float(90.0)),
        (
            "sort_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.3, 100.0), (0.45, 0.0)]),
        ),
        ("jpeg_on", Bool(true)),
        ("jpeg_size", Float(16.0)),
        ("jpeg_levels", Float(4.0)),
        ("jpeg_detail", Float(30.0)),
        ("jpeg_amount", Keys(&[(0.3, 0.0), (0.5, 60.0), (0.9, 0.0)])),
        ("warp_on", Bool(true)),
        (
            "warp_distance",
            KeysLinear(&[(0.85, 0.0), (0.95, 45.0), (1.05, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.5, 0.0), (0.85, 32.0), (1.0, 0.0)])),
        ("green_across", Float(0.0)),
        (
            "green_down",
            KeysLinear(&[(0.85, 0.0), (0.95, 90.0), (1.05, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
        ("sort_lower", Float(4.0)),
    ],
};

pub const DATA_ROT: EffectPreset = EffectPreset {
    name: "Data rot",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("jpeg_on", Bool(true)),
        ("jpeg_size", Float(12.0)),
        ("jpeg_levels", Float(6.0)),
        ("jpeg_detail", Float(40.0)),
        ("jpeg_amount", Keys(&[(0.0, 0.0), (0.55, 30.0), (1.0, 0.0)])),
        ("grain_on", Bool(true)),
        ("grain_size", Float(4.0)),
        ("grain_layers", Float(5.0)),
        (
            "grain_strength",
            Keys(&[(0.0, 0.0), (0.2, 30.0), (0.8, 30.0), (1.0, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        (
            "warp_distance",
            Keys(&[(0.4, 0.0), (0.5, 130.0), (0.65, 0.0)]),
        ),
    ],
};

pub const ECHO_SPLIT: EffectPreset = EffectPreset {
    name: "Echo split",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        (
            "sort_angle",
            Keys(&[(0.0, -40.0), (0.35, 25.0), (0.7, 200.0)]),
        ),
        ("sort_order", Choice(0)),
        (
            "sort_lower",
            KeysLinear(&[(0.0, 15.0), (0.15, 0.0), (0.45, 0.0), (0.7, 15.0)]),
        ),
        ("sort_upper", Float(80.0)),
        (
            "sort_shortest",
            Keys(&[(0.0, 0.0), (0.35, 45.0), (0.7, 0.0)]),
        ),
        (
            "sort_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.6, 100.0), (0.7, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(4.0)),
        (
            "warp_distance",
            Keys(&[(0.3, 0.0), (0.4, 140.0), (0.55, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.3, 0.0), (0.4, 40.0), (0.6, 0.0)])),
        ("blue_across", Keys(&[(0.3, 0.0), (0.4, -40.0), (0.6, 0.0)])),
    ],
};

pub const FEEDBACK: EffectPreset = EffectPreset {
    name: "Feedback",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        (
            "green_across",
            KeysLinear(&[(0.0, 0.0), (0.2, 900.0), (0.25, -900.0), (0.45, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
        ("pulse", Choice(4)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.35, 1.0), (0.45, 0.0)]),
        ),
    ],
};

pub const FLICKER: EffectPreset = EffectPreset {
    name: "Flicker",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CENTRE_LINE)),
        ("s1_size", Float(30000.0)),
        ("s1_line", Float(30000.0)),
        ("s1_colour", Colour([0.0, 0.0, 0.0, 1.0])),
        (
            "s1_opacity",
            KeysHold(&[
                (0.0, 0.0),
                (0.1, 45.0),
                (0.15, 0.0),
                (0.3, 30.0),
                (0.35, 0.0),
                (0.5, 45.0),
                (0.55, 0.0),
            ]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.6)),
        (
            "warp_distance",
            KeysLinear(&[
                (0.0, 0.0),
                (0.2, 700.0),
                (0.25, 0.0),
                (0.45, 0.0),
                (0.5, 90.0),
                (0.65, 0.0),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[
                (0.0, 0.0),
                (0.2, -160.0),
                (0.25, 0.0),
                (0.5, 0.0),
                (0.7, -160.0),
                (0.75, 0.0),
            ]),
        ),
        (
            "green_down",
            KeysLinear(&[
                (0.0, 0.0),
                (0.2, 26.0),
                (0.25, 0.0),
                (0.5, 0.0),
                (0.7, 26.0),
                (0.75, 0.0),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub const FROST_SCAN: EffectPreset = EffectPreset {
    name: "Frost scan",
    scope: None,
    values: &[
        ("shift_count", Float(160.0)),
        ("shift_across", Float(0.0)),
        ("shift_down", Keys(&[(0.0, 0.0), (0.4, 420.0), (0.8, 0.0)])),
        ("shift_width", Float(160.0)),
        ("shift_width_vary", Float(60.0)),
        ("shift_height", Float(160.0)),
        ("shift_height_vary", Float(60.0)),
        ("shift_blend", Choice(7)),
        (
            "shift_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.7, 100.0), (0.8, 0.0)]),
        ),
        ("grain_on", Bool(true)),
        ("grain_size", Float(3.0)),
        ("grain_colour", Colour([0.5, 0.8, 1.0, 1.0])),
        (
            "grain_strength",
            Keys(&[(0.0, 0.0), (0.4, 60.0), (0.8, 0.0)]),
        ),
    ],
};

pub const GHOST_LINE: EffectPreset = EffectPreset {
    name: "Ghost line",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Float(90.0)),
        (
            "sort_lower",
            Keys(&[(0.0, 100.0), (1.2, 0.0), (2.2, 100.0)]),
        ),
        (
            "sort_upper",
            Keys(&[(0.0, 100.0), (1.2, 15.0), (2.2, 100.0)]),
        ),
        (
            "sort_mix",
            KeysLinear(&[(0.0, 0.0), (0.2, 100.0), (2.0, 100.0), (2.2, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        ("red_down", Keys(&[(0.0, 0.0), (1.2, 18.0), (2.2, 0.0)])),
        ("blue_across", Float(0.0)),
        ("blue_down", Keys(&[(0.0, 0.0), (1.2, -8.0), (2.2, 0.0)])),
    ],
};

pub const GLASS_BREAK: EffectPreset = EffectPreset {
    name: "Glass break",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(CROSSES)),
        ("s1_count", Float(24.0)),
        ("s1_size", Float(60.0)),
        ("s1_vary", Float(140.0)),
        (
            "s1_opacity",
            KeysHold(&[
                (0.0, 0.0),
                (0.05, 90.0),
                (0.15, 0.0),
                (0.2, 90.0),
                (0.3, 0.0),
                (0.4, 50.0),
                (0.5, 0.0),
            ]),
        ),
        ("grain_on", Bool(true)),
        (
            "grain_strength",
            KeysHold(&[
                (0.0, 0.0),
                (0.05, 50.0),
                (0.15, 0.0),
                (0.2, 50.0),
                (0.3, 0.0),
            ]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(9.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.1, 45.0), (0.2, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        (
            "green_across",
            Keys(&[
                (0.05, 0.0),
                (0.1, 140.0),
                (0.2, 0.0),
                (0.3, -150.0),
                (0.45, 0.0),
            ]),
        ),
        ("blue_across", Float(0.0)),
        ("s1_line", Float(3.0)),
    ],
};

pub const INK_BLEED: EffectPreset = EffectPreset {
    name: "Ink bleed",
    scope: None,
    values: &[
        (
            "shift_count",
            Keys(&[(0.0, 1.0), (0.1, 3500.0), (0.3, 1.0)]),
        ),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.1, 900.0), (0.3, 0.0)]),
        ),
        ("shift_width", Float(14.0)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(14.0)),
        ("shift_height_vary", Float(0.0)),
        ("shift_blend", Choice(2)),
        (
            "shift_mix",
            KeysLinear(&[(0.0, 0.0), (0.05, 100.0), (0.25, 100.0), (0.3, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.5)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.1, 220.0), (0.2, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.0, 0.0), (0.1, 28.0), (0.4, 0.0)])),
        (
            "green_across",
            Keys(&[(0.0, 0.0), (0.1, -42.0), (0.25, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub const LOST_PACKET: EffectPreset = EffectPreset {
    name: "Lost packet",
    scope: None,
    values: &[
        ("shift_count", Float(140.0)),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.5, 180.0), (0.6, -180.0), (1.1, 0.0)]),
        ),
        ("shift_width", Float(900.0)),
        ("shift_width_vary", Float(500.0)),
        ("shift_height", Float(20.0)),
        ("shift_height_vary", Float(40.0)),
        ("split_on", Bool(true)),
        (
            "red_across",
            Keys(&[(0.0, 0.0), (0.5, 150.0), (0.6, -150.0), (1.1, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
        ("pulse", Choice(1)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.5, 1.0), (0.6, 0.0)]),
        ),
    ],
};

pub const MELTDOWN: EffectPreset = EffectPreset {
    name: "Meltdown",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(24.0)),
        ("shift_count", Float(40.0)),
        (
            "shift_across",
            Keys(&[
                (0.2, 0.0),
                (0.3, 280.0),
                (0.4, 0.0),
                (0.6, 0.0),
                (0.65, 340.0),
                (0.7, 0.0),
            ]),
        ),
        ("shift_width", Float(220.0)),
        ("shift_width_vary", Float(120.0)),
        ("shift_height", Float(60.0)),
        ("shift_height_vary", Float(240.0)),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(BOXES)),
        ("s1_count", Float(8.0)),
        ("s1_size", Float(260.0)),
        ("s1_vary", Float(80.0)),
        ("s1_line", Float(260.0)),
        ("s1_colour", Colour([1.0, 0.04, 0.0, 1.0])),
        ("s1_blend", Choice(24)),
        (
            "s1_opacity",
            KeysHold(&[(0.0, 0.0), (0.15, 90.0), (0.4, 0.0)]),
        ),
        ("s2_on", Bool(true)),
        ("s2_kind", Choice(CROSSES)),
        ("s2_count", Float(12.0)),
        ("s2_size", Float(60.0)),
        (
            "s2_opacity",
            KeysHold(&[(0.0, 0.0), (0.4, 60.0), (0.5, 0.0)]),
        ),
        ("s3_on", Bool(true)),
        ("s3_kind", Choice(BOXED_CROSSES)),
        ("s3_count", Float(8.0)),
        ("s3_size", Float(140.0)),
        ("s3_line", Float(6.0)),
        ("s3_colour", Colour([1.0, 0.35, 0.0, 1.0])),
        (
            "s3_opacity",
            KeysHold(&[(0.0, 0.0), (0.35, 90.0), (0.5, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        ("blue_across", Float(0.0)),
        (
            "blue_down",
            Keys(&[(0.1, 0.0), (0.3, 240.0), (0.35, -700.0), (0.5, 0.0)]),
        ),
        ("pulse", Choice(5)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.15, 1.0), (0.2, 0.0), (0.45, 1.0), (0.5, 0.0)]),
        ),
    ],
};

pub const MIRROR_CRASH: EffectPreset = EffectPreset {
    name: "Mirror crash",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(2.2)),
        (
            "warp_distance",
            Keys(&[
                (0.0, 0.0),
                (0.05, 40.0),
                (0.1, 0.0),
                (0.2, 0.0),
                (0.3, 240.0),
                (0.4, 0.0),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[
                (0.0, 0.0),
                (0.05, 8.0),
                (0.2, 8.0),
                (0.3, -70.0),
                (0.4, 0.0),
            ]),
        ),
        (
            "green_across",
            KeysLinear(&[
                (0.0, 0.0),
                (0.05, -8.0),
                (0.2, -8.0),
                (0.3, 100.0),
                (0.4, 0.0),
            ]),
        ),
        ("blue_across", Float(0.0)),
        ("pulse", Choice(4)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.25, 1.0), (0.35, 0.0)]),
        ),
    ],
};

pub const NEON_TEAR: EffectPreset = EffectPreset {
    name: "Neon tear",
    scope: None,
    values: &[
        ("shift_count", Float(700.0)),
        ("shift_across", Float(0.0)),
        ("shift_down", Keys(&[(0.0, 0.0), (0.4, 380.0), (0.8, 0.0)])),
        ("shift_width", Float(10.0)),
        ("shift_width_vary", Float(8.0)),
        ("shift_height", Float(160.0)),
        ("shift_height_vary", Float(120.0)),
        ("shift_blend", Choice(9)),
        (
            "shift_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.7, 100.0), (0.8, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.0, 0.0), (0.4, 16.0), (0.8, 0.0)])),
        ("blue_across", Keys(&[(0.0, 0.0), (0.4, -16.0), (0.8, 0.0)])),
    ],
};

pub const NIGHT_SHIFT: EffectPreset = EffectPreset {
    name: "Night shift",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(24.0)),
        ("shift_count", KeysHold(&[(0.0, 6.0), (0.15, 28.0)])),
        ("shift_across", Float(240.0)),
        (
            "shift_width",
            KeysHold(&[(0.0, 60.0), (0.1, 420.0), (0.15, 220.0), (0.2, 90.0)]),
        ),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(900.0)),
        ("shift_height_vary", Float(0.0)),
        ("shift_blend", Choice(17)),
        (
            "shift_mix",
            KeysHold(&[(0.0, 0.0), (0.05, 100.0), (0.25, 0.0)]),
        ),
        ("s1_on", Bool(true)),
        ("s1_kind", Choice(BOXES)),
        ("s1_count", Float(8.0)),
        ("s1_size", Float(180.0)),
        ("s1_line", Float(180.0)),
        ("s1_colour", Colour([0.05, 0.25, 1.0, 1.0])),
        ("s1_blend", Choice(9)),
        (
            "s1_opacity",
            KeysHold(&[(0.0, 0.0), (0.1, 90.0), (0.2, 0.0)]),
        ),
    ],
};

pub const OVERDRIVE: EffectPreset = EffectPreset {
    name: "Overdrive",
    scope: None,
    values: &[
        ("shift_count", Float(50.0)),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.05, 3800.0), (0.1, -4200.0), (0.2, 0.0)]),
        ),
        ("shift_width", Float(80.0)),
        ("shift_width_vary", Float(900.0)),
        ("shift_height", Float(500.0)),
        ("shift_height_vary", Float(600.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(8.0)),
        (
            "warp_distance",
            KeysHold(&[
                (0.0, 0.0),
                (0.05, 60.0),
                (0.1, 0.0),
                (0.15, 60.0),
                (0.2, 0.0),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            KeysLinear(&[(0.0, 0.0), (0.05, 10.0), (0.2, 10.0), (0.3, 0.0)]),
        ),
        (
            "green_across",
            KeysLinear(&[(0.0, 0.0), (0.05, -10.0), (0.2, -10.0), (0.3, 0.0)]),
        ),
        ("blue_across", Float(0.0)),
        ("pulse", Choice(3)),
        (
            "pulse_gate",
            KeysHold(&[(0.0, 0.0), (0.05, 1.0), (0.15, 0.0)]),
        ),
    ],
};

pub const PHASE_DRIFT: EffectPreset = EffectPreset {
    name: "Phase drift",
    scope: None,
    values: &[
        ("shift_count", Float(36.0)),
        ("shift_across", Float(0.0)),
        ("shift_down", Keys(&[(0.0, 0.0), (0.4, 1400.0), (1.1, 0.0)])),
        ("shift_width", Float(420.0)),
        ("shift_width_vary", Float(160.0)),
        ("shift_height", Float(420.0)),
        ("shift_height_vary", Float(1200.0)),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        ("red_down", Keys(&[(0.0, 0.0), (0.4, 110.0), (1.1, 0.0)])),
        ("blue_across", Float(0.0)),
        ("blue_down", Keys(&[(0.0, 0.0), (0.45, -60.0), (1.1, 0.0)])),
    ],
};

pub const PIXEL_STORM: EffectPreset = EffectPreset {
    name: "Pixel storm",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(24.0)),
        (
            "shift_count",
            Keys(&[(0.0, 1.0), (0.15, 420.0), (0.3, 1.0)]),
        ),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.15, 480.0), (0.3, 0.0)]),
        ),
        ("shift_down", Keys(&[(0.0, 0.0), (0.15, 260.0), (0.3, 0.0)])),
        ("shift_direction", Choice(EITHER_WAY)),
        ("shift_width", Float(24.0)),
        ("shift_width_vary", Float(160.0)),
        ("shift_height", Float(16.0)),
        ("shift_height_vary", Float(24.0)),
        ("grain_on", Bool(true)),
        (
            "grain_strength",
            KeysHold(&[(0.0, 0.0), (0.05, 45.0), (0.3, 0.0)]),
        ),
        ("split_on", Bool(true)),
        (
            "split_mix",
            KeysHold(&[(0.0, 0.0), (0.1, 100.0), (0.3, 0.0)]),
        ),
    ],
};

pub const SCAN_BURN: EffectPreset = EffectPreset {
    name: "Scan burn",
    scope: None,
    values: &[
        ("time_on", Bool(true)),
        ("time_rate", Float(24.0)),
        (
            "shift_count",
            Keys(&[
                (0.0, 30.0),
                (0.15, 300.0),
                (0.3, 30.0),
                (0.4, 30.0),
                (0.5, 300.0),
                (0.6, 30.0),
            ]),
        ),
        (
            "shift_across",
            Keys(&[
                (0.0, 0.0),
                (0.15, 1050.0),
                (0.3, 0.0),
                (0.4, 0.0),
                (0.5, 70.0),
                (0.6, 0.0),
            ]),
        ),
        ("shift_width", Float(900.0)),
        ("shift_width_vary", Float(400.0)),
        ("shift_height", Float(18.0)),
        ("shift_height_vary", Float(30.0)),
        ("shift_blend", Choice(3)),
        (
            "shift_mix",
            KeysLinear(&[(0.0, 0.0), (0.05, 100.0), (0.55, 100.0), (0.6, 0.0)]),
        ),
    ],
};

pub const SHARD_RAIN: EffectPreset = EffectPreset {
    name: "Shard rain",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Float(75.0)),
        ("sort_lower", Float(5.0)),
        (
            "sort_upper",
            Keys(&[
                (0.0, 100.0),
                (0.1, 80.0),
                (0.2, 100.0),
                (0.6, 20.0),
                (0.9, 100.0),
            ]),
        ),
        ("sort_cap", Bool(true)),
        ("sort_longest", Float(180.0)),
        (
            "sort_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.8, 100.0), (0.9, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.7, 0.0), (0.8, 24.0), (0.9, 0.0)])),
        ("blue_across", Float(0.0)),
    ],
};

pub const SIGNAL_DROP: EffectPreset = EffectPreset {
    name: "Signal drop",
    scope: None,
    values: &[
        ("shift_count", Float(360.0)),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.3, 1100.0), (0.55, 0.0)]),
        ),
        ("shift_width", Float(340.0)),
        ("shift_width_vary", Float(120.0)),
        ("shift_height", Float(8.0)),
        ("shift_height_vary", Float(6.0)),
    ],
};

pub const SPIN_SORT: EffectPreset = EffectPreset {
    name: "Spin sort",
    scope: None,
    values: &[
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Keys(&[(0.0, 0.0), (0.9, 360.0)])),
        ("sort_lower", Keys(&[(0.0, 4.0), (0.45, 0.0), (0.9, 4.0)])),
        ("sort_upper", Float(85.0)),
        (
            "sort_mix",
            KeysLinear(&[(0.0, 0.0), (0.1, 100.0), (0.75, 100.0), (0.9, 0.0)]),
        ),
    ],
};

pub const STATIC_WAVE: EffectPreset = EffectPreset {
    name: "Static wave",
    scope: None,
    values: &[
        ("shift_count", Float(30.0)),
        (
            "shift_across",
            Keys(&[(0.0, 0.0), (0.3, 540.0), (0.7, 0.0)]),
        ),
        ("shift_width", Float(1100.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(4.0)),
        ("shift_height_vary", Float(200.0)),
        ("grain_on", Bool(true)),
        ("grain_size", Float(2.0)),
        (
            "grain_strength",
            Keys(&[(0.0, 0.0), (0.3, 18.0), (0.7, 0.0)]),
        ),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(3.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.3, 30.0), (0.7, 0.0)]),
        ),
        ("split_on", Bool(true)),
        ("red_across", Keys(&[(0.0, 0.0), (0.3, 6.0), (0.7, 0.0)])),
        ("green_across", Keys(&[(0.0, 0.0), (0.3, -6.0), (0.7, 0.0)])),
        ("blue_across", Keys(&[(0.0, 0.0), (0.3, 120.0), (0.7, 0.0)])),
    ],
};

pub const TORN_TAPE: EffectPreset = EffectPreset {
    name: "Torn tape",
    scope: None,
    values: &[
        ("shift_count", Float(70.0)),
        (
            "shift_across",
            Keys(&[
                (0.0, 0.0),
                (0.3, 1100.0),
                (0.55, 0.0),
                (0.65, 30.0),
                (0.8, 0.0),
            ]),
        ),
        ("shift_width", Float(460.0)),
        ("shift_width_vary", Float(140.0)),
        ("shift_height", Float(180.0)),
        ("shift_height_vary", Float(90.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(30.0)),
        (
            "warp_distance",
            Keys(&[(0.0, 0.0), (0.3, 10.0), (0.8, 0.0)]),
        ),
    ],
};

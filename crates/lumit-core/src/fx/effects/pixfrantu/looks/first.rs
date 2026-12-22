use super::{key, Bool, Choice, Curve, EffectPreset, Float, E, H, L};

pub(super) const BAD_SECTOR: EffectPreset = EffectPreset {
    name: "Bad sector",
    scope: None,
    values: &[
        ("preset", Choice(1)),
        ("shift_on", Bool(false)),
        ("blur_on", Bool(true)),
        ("blur_size", Float(90.0)),
        ("blur_count", Float(0.0)),
        ("blur_width", Float(550.0)),
        ("blur_width_vary", Float(50.0)),
        ("blur_height", Float(140.0)),
        ("blur_height_vary", Float(20.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.1714)),
        (
            "warp_distance",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 0.95)),
                key(0.2, 80.0, L, L),
                key(0.55171875, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9001)),
                key(0.16, 152.0, L, L),
                key(0.2, -138.0757, L, L),
                key(0.36, 0.0, E(0.0, 0.761), E(0.0, 0.1667)),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9001)),
                key(0.16, 624.0, L, L),
                key(0.2, -566.8371, L, L),
                key(0.36, 0.0, E(0.0, 0.761), E(0.0, 0.1667)),
            ]),
        ),
        (
            "blue_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9001)),
                key(0.16, 0.0, L, L),
                key(0.2, 0.0, L, L),
                key(0.36, 0.0, E(0.0, 0.761), E(0.0, 0.1667)),
            ]),
        ),
    ],
};

pub(super) const BLACK_FRAME: EffectPreset = EffectPreset {
    name: "Black frame",
    scope: None,
    values: &[
        ("preset", Choice(2)),
        (
            "shift_count",
            Curve(&[key(1.36, 1.0, E(0.0, 0.1667), E(0.0, 0.1667))]),
        ),
        (
            "shift_across",
            Curve(&[key(1.36, 0.0, E(0.0, 0.1667), E(0.0, 0.1667))]),
        ),
        ("shift_width", Float(50.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(25.0)),
        ("shift_height_vary", Float(25.0)),
        ("warp_on", Bool(true)),
        (
            "warp_mix",
            Curve(&[
                key(0.0, 0.0, H, H),
                key(0.08, 100.0, H, H),
                key(0.2, 100.0, H, H),
            ]),
        ),
        (
            "warp_waves",
            Curve(&[
                key(0.04, 0.0, E(0.0, 0.1667), E(285.0, 0.1667)),
                key(0.12, 22.8, E(285.0, 0.1667), E(-190.0, 0.1667)),
                key(0.24, 0.0, E(-190.0, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        (
            "warp_distance",
            Curve(&[
                key(0.04, 0.0, E(0.0, 0.1667), E(250.0, 0.1667)),
                key(0.12, 20.0, E(250.0, 0.1667), E(-166.6667, 0.1667)),
                key(0.24, 0.0, E(-166.6667, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        (
            "warp_phase",
            Curve(&[
                key(0.04, 0.0, E(0.0, 0.1667), E(153.75, 0.1667)),
                key(0.12, 12.3, E(153.75, 0.1667), E(-102.5, 0.1667)),
                key(0.24, 0.0, E(-102.5, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.08, -22.0, L, L),
                key(0.2, 0.0, L, L),
            ]),
        ),
        (
            "red_down",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.08, 49.0, L, L),
                key(0.2, 0.0, L, L),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.04, 0.0, L, L),
                key(0.12, 23.0, L, L),
                key(0.24, 0.0, L, L),
            ]),
        ),
        (
            "green_down",
            Curve(&[
                key(0.04, 0.0, L, L),
                key(0.12, -5.0, L, L),
                key(0.24, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const COLD_START: EffectPreset = EffectPreset {
    name: "Cold start",
    scope: None,
    values: &[
        ("preset", Choice(3)),
        ("shift_count", Float(97.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.04, 20.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.16, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
                key(0.2, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.32, 210.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.44, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
                key(0.48, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.52, 20.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.64, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(78.0)),
        ("shift_width_vary", Float(8500.0)),
        ("shift_height", Float(1.0)),
        ("shift_height_vary", Float(25.0)),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.12, 0.0, L, L),
                key(0.32, -101.0, L, L),
                key(0.4, 0.0, L, L),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.12, 0.0, L, L),
                key(0.32, 49.0, L, L),
                key(0.4, 0.0, L, L),
            ]),
        ),
        (
            "blue_across",
            Curve(&[
                key(0.12, 0.0, L, L),
                key(0.32, 0.0, L, L),
                key(0.4, 0.0, L, L),
            ]),
        ),
    ],
};

pub(super) const CRUSHED_BITS: EffectPreset = EffectPreset {
    name: "Crushed bits",
    scope: None,
    values: &[
        ("preset", Choice(4)),
        (
            "shift_count",
            Curve(&[
                key(0.36, 1.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.48, 100.0, L, L),
                key(0.88, 1.0, E(0.0, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_across", Float(300.0)),
        ("shift_width", Float(50.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(25.0)),
        ("shift_height_vary", Float(25.0)),
        ("shift_blend", Choice(8)),
        ("sort_on", Bool(true)),
        ("sort_tie", Choice(3)),
        (
            "sort_upper",
            Curve(&[
                key(0.0, 100.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.48, 0.0, L, L),
                key(0.68, 100.0, L, L),
            ]),
        ),
        ("sort_edge", Float(25.0)),
        ("warp_on", Bool(true)),
        (
            "warp_distance",
            Curve(&[
                key(0.88, 0.0, L, L),
                key(0.96, 50.0, L, L),
                key(1.04, 0.0, L, L),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.6, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.88, 40.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.96, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.6, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.88, -5.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.96, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
            ]),
        ),
        (
            "green_down",
            Curve(&[
                key(0.32, 0.0, L, L),
                key(0.36, 117.0, L, L),
                key(0.4, 0.0, L, L),
                key(0.92, 0.0, L, L),
                key(0.96, 117.0, L, L),
                key(1.0, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const DATA_ROT: EffectPreset = EffectPreset {
    name: "Data rot",
    scope: None,
    values: &[
        ("preset", Choice(5)),
        ("shift_on", Bool(false)),
        ("grain_on", Bool(true)),
        ("grain_layers", Float(6.0)),
        ("warp_on", Bool(true)),
        (
            "warp_distance",
            Curve(&[
                key(0.44, 0.0, L, L),
                key(0.52, 160.0, L, L),
                key(0.6, 0.0, L, L),
            ]),
        ),
    ],
};

pub(super) const ECHO_SPLIT: EffectPreset = EffectPreset {
    name: "Echo split",
    scope: None,
    values: &[
        ("preset", Choice(6)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_order", Choice(0)),
        (
            "sort_angle",
            Curve(&[
                key(0.0, 513.0, L, L),
                key(0.1725, 491.1138, L, L),
                key(0.36082031, 576.0, L, L),
                key(0.72, 761.0, L, L),
            ]),
        ),
        ("sort_tie", Choice(3)),
        (
            "sort_cell",
            Curve(&[
                key(0.0, 1.0, L, L),
                key(0.36082031, 1.0, L, L),
                key(0.72, 1.0, L, L),
            ]),
        ),
        (
            "sort_shortest",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.36082031, 60.0, L, L),
                key(0.72, 0.0, L, L),
            ]),
        ),
        (
            "sort_lower",
            Curve(&[
                key(0.00824219, 100.0, L, L),
                key(0.1725, 0.0, L, L),
                key(0.36082031, 0.0, L, L),
                key(0.72, 100.0, L, L),
            ]),
        ),
        ("sort_upper", Float(75.0)),
        ("sort_edge", Float(25.0)),
        ("warp_on", Bool(true)),
        (
            "warp_waves",
            Curve(&[
                key(0.360625, 0.0, L, L),
                key(0.40746094, 3.6, L, L),
                key(0.50097656, 0.0, L, L),
            ]),
        ),
        (
            "warp_distance",
            Curve(&[
                key(0.360625, 0.0, L, L),
                key(0.40746094, 160.0, L, L),
                key(0.50097656, 0.0, L, L),
            ]),
        ),
        (
            "warp_phase",
            Curve(&[
                key(0.360625, 0.0, L, L),
                key(0.40746094, 13.6, L, L),
                key(0.50097656, 0.0, L, L),
            ]),
        ),
    ],
};

pub(super) const FEEDBACK: EffectPreset = EffectPreset {
    name: "Feedback",
    scope: None,
    values: &[
        ("preset", Choice(7)),
        ("shift_on", Bool(false)),
        ("split_on", Bool(true)),
        ("pulse", Choice(4)),
        (
            "pulse_gate",
            Curve(&[
                key(0.34375, 0.0, H, H),
                key(0.375, 1.0, H, H),
                key(0.46875, 0.0, H, H),
            ]),
        ),
        ("red_across", Float(0.0)),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 1.0)),
                key(0.1875, 1226.0, L, L),
                key(0.21875, -1226.0, L, L),
                key(0.40625, 0.0, E(0.0, 1.0), E(0.0, 0.3333)),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const FLICKER: EffectPreset = EffectPreset {
    name: "Flicker",
    scope: None,
    values: &[
        ("preset", Choice(8)),
        ("shift_on", Bool(false)),
        ("s1_count", Float(109.0)),
        ("s1_line", Float(702.0)),
        ("s1_size", Float(6000.0)),
        ("s1_opacity", Float(50.0)),
        ("s1_on", Bool(true)),
        ("warp_on", Bool(true)),
        (
            "warp_waves",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.2, 0.5143, L, L),
                key(0.24, 0.0, L, L),
                key(0.44, 0.0, L, L),
                key(0.48, 0.5143, L, L),
                key(0.6, 0.0, L, L),
            ]),
        ),
        (
            "warp_distance",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.2, 1110.0, L, L),
                key(0.24, 0.0, L, L),
                key(0.44, 0.0, L, L),
                key(0.48, 100.0, L, L),
                key(0.6, 0.0, L, L),
            ]),
        ),
        ("warp_phase", Float(90.3)),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.2, -212.0, L, L),
                key(0.24, 0.0, L, L),
                key(0.48, 0.0, L, L),
                key(0.68, -212.0, L, L),
                key(0.72, 0.0, L, L),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.2, -5.0, L, L),
                key(0.24, 0.0, L, L),
                key(0.48, 0.0, L, L),
                key(0.68, -5.0, L, L),
                key(0.72, 0.0, L, L),
            ]),
        ),
        (
            "green_down",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(0.2, 34.0, L, L),
                key(0.24, 0.0, L, L),
                key(0.48, 0.0, L, L),
                key(0.68, 34.0, L, L),
                key(0.72, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const FROST_SCAN: EffectPreset = EffectPreset {
    name: "Frost scan",
    scope: None,
    values: &[
        ("preset", Choice(9)),
        ("shift_count", Float(77.0)),
        ("shift_across", Float(0.0)),
        (
            "shift_down",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9245)),
                key(0.36, 500.0, E(0.0, 0.0278), E(0.0, 0.0278)),
                key(0.72, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(200.0)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(200.0)),
        ("shift_height_vary", Float(0.0)),
    ],
};

pub(super) const GHOST_LINE: EffectPreset = EffectPreset {
    name: "Ghost line",
    scope: None,
    values: &[
        ("preset", Choice(10)),
        ("shift_on", Bool(false)),
        ("sort_on", Bool(true)),
        ("sort_angle", Float(90.0)),
        ("sort_tie", Choice(3)),
        (
            "sort_lower",
            Curve(&[
                key(0.0, 100.0, E(0.0, 0.1667), E(0.0, 0.8)),
                key(1.32, 0.0, L, L),
                key(2.24, 100.0, E(0.0, 0.1667), E(0.0, 0.8)),
            ]),
        ),
        (
            "sort_upper",
            Curve(&[
                key(0.0, 100.0, E(0.0, 0.1667), E(0.0, 0.8)),
                key(1.32, 10.0, L, L),
                key(2.24, 100.0, E(0.0, 0.1667), E(0.0, 0.8)),
            ]),
        ),
        ("sort_edge", Float(25.0)),
        ("split_on", Bool(true)),
        ("red_across", Float(0.0)),
        (
            "red_down",
            Curve(&[
                key(0.0, 0.0, L, L),
                key(1.32, 15.0, L, L),
                key(2.24, 0.0, L, L),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const GLASS_BREAK: EffectPreset = EffectPreset {
    name: "Glass break",
    scope: None,
    values: &[
        ("preset", Choice(11)),
        ("shift_on", Bool(false)),
        ("s1_count", Float(10.0)),
        ("s1_size", Float(50.0)),
        (
            "s1_opacity",
            Curve(&[
                key(0.1875, 0.0, H, H),
                key(0.21875, 50.0, H, H),
                key(0.28125, 0.0, H, H),
                key(0.375, 0.0, H, H),
                key(0.40625, 50.0, H, H),
                key(0.46875, 0.0, H, H),
            ]),
        ),
        ("s1_on", Bool(true)),
        ("grain_on", Bool(true)),
        (
            "grain_strength",
            Curve(&[
                key(0.03125, 0.0, H, H),
                key(0.0625, 25.0, H, H),
                key(0.09375, 0.0, H, H),
                key(0.125, 25.0, H, H),
                key(0.15625, 0.0, H, H),
                key(0.28125, 0.0, H, H),
                key(0.3125, 25.0, H, H),
                key(0.34375, 0.0, H, H),
            ]),
        ),
        ("grain_layers", Float(1.0)),
        ("warp_on", Bool(true)),
        (
            "warp_waves",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.09375, 12.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.125, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
            ]),
        ),
        ("warp_distance", Float(50.0)),
        ("split_on", Bool(true)),
        ("pulse", Choice(2)),
        (
            "pulse_gate",
            Curve(&[
                key(0.09375, 0.0, H, H),
                key(0.125, 1.0, H, H),
                key(0.15625, 0.0, H, H),
            ]),
        ),
        ("red_across", Float(0.0)),
        (
            "green_across",
            Curve(&[
                key(0.0625, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.09375, 167.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.15625, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.1875, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.21875, 167.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.28125, 0.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.3125, -199.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.34375, -32.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.40625, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const INK_BLEED: EffectPreset = EffectPreset {
    name: "Ink bleed",
    scope: None,
    values: &[
        ("preset", Choice(12)),
        (
            "shift_count",
            Curve(&[
                key(0.00332031, 1.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.08332031, 5000.0, L, L),
                key(0.25, 1.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_across", Float(1210.0)),
        ("shift_width", Float(10.0)),
        ("shift_width_vary", Float(0.0)),
        ("shift_height", Float(10.0)),
        ("shift_height_vary", Float(0.0)),
        ("warp_on", Bool(true)),
        ("warp_waves", Float(0.3429)),
        (
            "warp_distance",
            Curve(&[
                key(0.05, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.08332031, 290.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.15, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("split_on", Bool(true)),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.08332031, 31.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.18335938, 26.0, E(0.0, 0.3333), E(0.0, 0.1667)),
                key(0.36332031, 0.0, E(0.0, 0.1667), E(0.0, 0.1667)),
            ]),
        ),
        (
            "green_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.3333)),
                key(0.08332031, -55.0, E(0.0, 0.3333), E(0.0, 0.3333)),
                key(0.18335938, 0.0, E(0.0, 0.3333), E(0.0, 0.1667)),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

pub(super) const LOST_PACKET: EffectPreset = EffectPreset {
    name: "Lost packet",
    scope: None,
    values: &[
        ("preset", Choice(13)),
        ("shift_count", Float(174.0)),
        (
            "shift_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.999)),
                key(0.6, 200.0, L, L),
                key(0.64, -200.0, L, L),
                key(1.2, 0.0, E(0.0, 1.0), E(0.0, 0.1667)),
            ]),
        ),
        ("shift_width", Float(1290.0)),
        ("shift_width_vary", Float(300.0)),
        ("shift_height", Float(25.0)),
        ("shift_height_vary", Float(25.0)),
        ("split_on", Bool(true)),
        ("pulse", Choice(1)),
        (
            "pulse_gate",
            Curve(&[
                key(0.44, 0.0, H, H),
                key(0.6, 1.0, H, H),
                key(0.64, 0.0, H, H),
            ]),
        ),
        (
            "red_across",
            Curve(&[
                key(0.0, 0.0, E(0.0, 0.1667), E(0.0, 0.9342)),
                key(0.56, 200.0, L, L),
                key(0.6, -200.0, L, L),
                key(1.2, 0.0, E(0.0, 0.9725), E(0.0, 0.3333)),
            ]),
        ),
        ("blue_across", Float(0.0)),
    ],
};

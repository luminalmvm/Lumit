use crate::fx::schema::{EnabledCond, EnabledWhen};

const NOT_NONE: EnabledCond = EnabledCond::ChoiceIsNot(0);
const SET: EnabledCond = EnabledCond::NotNought;

const fn each<const N: usize>(
    rows: &[&'static str],
    skip: usize,
    on: &'static str,
    cond: EnabledCond,
) -> [EnabledWhen; N] {
    let mut out = [EnabledWhen {
        param: "",
        on,
        cond,
    }; N];
    let mut i = 0;
    while i < N {
        out[i].param = rows[i + skip];
        i += 1;
    }
    out
}

const fn one(param: &'static str, on: &'static str, cond: EnabledCond) -> EnabledWhen {
    EnabledWhen { param, on, cond }
}

const FORCE: [EnabledWhen; 11] = each(
    &[
        "force_offset_x",
        "force_offset_y",
        "force_offset_z",
        "force_direction",
        "force_tilt",
        "force_strength",
        "force_radius",
        "force_length",
        "force_falloff",
        "force_hold",
        "force_jitter",
    ],
    0,
    "force_kind",
    NOT_NONE,
);

const WIND: [EnabledWhen; 4] = each(
    &["breeze_direction", "breeze_tilt", "gusts", "gust_rate"],
    0,
    "breeze_speed",
    SET,
);

const TURBULENCE: [EnabledWhen; 7] = each(
    &[
        "turbulence_size",
        "turbulence_evolve",
        "turbulence_detail",
        "turbulence_curl",
        "turbulence_ramp",
        "turbulence_roughness",
        "turbulence_vertical",
    ],
    0,
    "turbulence",
    SET,
);

const RIBBONS: [EnabledWhen; 3] = each(
    &["ribbon_brightness", "ribbon_breadth", "ribbon_narrowing"],
    0,
    "ribbon_length",
    EnabledCond::Or("ribbon_seconds", &SET),
);

const RAGGED: [EnabledWhen; 3] = each(
    &["ragged_size", "ragged_lines", "ragged_drift"],
    0,
    "ragged_emission",
    SET,
);

const FLOOR_GLOW: [EnabledWhen; 4] = each(
    &[
        "floor_albedo",
        "floor_glow_size",
        "floor_glow_softness",
        "floor_glow_smoothing",
    ],
    0,
    "floor_glow",
    SET,
);

const TRAIL_GRAINS: [EnabledWhen; 5] = each(
    &[
        "trail_grain_speed",
        "trail_grain_size",
        "trail_grain_inherit",
        "trail_grain_life",
        "trail_grain_burn",
    ],
    0,
    "trail_grain_rate",
    SET,
);

const ARC: [EnabledWhen; super::rows_arc::ARC_ROWS.len() - 1] =
    each(super::rows_arc::ARC_ROWS, 1, "arc", NOT_NONE);

const STRANDS: [EnabledWhen; super::rows_strands::ROWS.len() - 1] =
    each(super::rows_strands::ROWS, 1, "strand_count", SET);
const SINGLES: &[EnabledWhen] = &[
    one(
        "ribbon_seconds",
        "ribbon_length",
        EnabledCond::Or("ribbon_seconds", &SET),
    ),
    one(
        "ribbon_duration",
        "ribbon_seconds",
        EnabledCond::BoolIs(true),
    ),
    one(
        "ribbon_length",
        "ribbon_seconds",
        EnabledCond::BoolIs(false),
    ),
    one("gust_rate", "gusts", SET),
    one("rising_air_width", "rising_air", SET),
    one("ragged_fade_size", "ragged_fade", SET),
    one("ragged_fade_start", "ragged_fade", SET),
    one("speed_fan_count", "speed_fans", SET),
    one("emitter_orbit_speed", "emitter_orbit_radius", SET),
    one("twinkle_rate", "twinkle", SET),
    one("tumble_rate", "tumble_flash", SET),
    one("slow_colour", "speed_tint_amount", SET),
    one("fast_colour", "speed_tint_amount", SET),
    one("disc_rotation", "disc_blades", SET),
    one("wear_softness", "show_layer", EnabledCond::ChoiceIs(2)),
    one("sweep_width", "sweep_from", NOT_NONE),
];

const PARTS: &[&[EnabledWhen]] = &[
    &FORCE,
    &WIND,
    &TURBULENCE,
    &RIBBONS,
    &RAGGED,
    &FLOOR_GLOW,
    &TRAIL_GRAINS,
    &ARC,
    &STRANDS,
    SINGLES,
];

pub const SHOWN: &[EnabledWhen] =
    &super::rows_enabled_emitter::join::<{ super::rows_enabled_emitter::total(PARTS) }>(PARTS);

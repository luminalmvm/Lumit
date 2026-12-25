use crate::fx::schema::{EnabledCond, EnabledWhen, ParamGroup};
use crate::model::BlendMode;

pub const BLEND_NAMES: &[&str] = BlendMode::NAMES;

pub const RHYTHM_OPTIONS: &[&str] = &["Steady", "Bursts"];
pub const STEADY: u32 = 0;
pub const BURSTS: u32 = 1;

pub const PULSE_OPTIONS: &[&str] = &[
    "Off",
    "Invert red",
    "Invert green",
    "Invert blue",
    "Mirror red across",
    "Mirror green across",
    "Mirror blue across",
];

pub const DIRECTION_OPTIONS: &[&str] =
    &["Towards the middle", "Away from the middle", "Either way"];
pub const TOWARD: u32 = 0;
pub const AWAY: u32 = 1;
pub const EITHER_WAY: u32 = 2;

pub const PATH_OPTIONS: &[&str] = &["Straight lines", "Rays", "Circles"];
pub const PATH_LINES: u32 = 0;
pub const PATH_RAYS: u32 = 1;
pub const PATH_CIRCLES: u32 = 2;

pub const MEASURE_OPTIONS: &[&str] = &[
    "Brightness",
    "Average",
    "Darkest channel",
    "Brightest channel",
    "Red",
    "Green",
    "Blue",
    "Opacity",
];

pub const FINDER_OPTIONS: &[&str] = &["Bounds", "Edges"];
pub const FINDER_BOUNDS: u32 = 0;
pub const FINDER_EDGES: u32 = 1;

pub const ORDER_OPTIONS: &[&str] = &["Dark to light", "Light to dark"];

pub const SHOW_OPTIONS: &[&str] = &[
    "Result",
    "Sorted runs only",
    "Start map",
    "Sorted start map",
    "Run mask",
];
pub const SHOW_RESULT: u32 = 0;
pub const SHOW_RUNS: u32 = 1;
pub const SHOW_MAP: u32 = 2;
pub const SHOW_SORTED_MAP: u32 = 3;
pub const SHOW_MASK: u32 = 4;

pub const KIND_OPTIONS: &[&str] = &[
    "Rings",
    "Boxes",
    "Plus signs",
    "Crosses",
    "Boxed crosses",
    "Dashes",
    "Centre line",
];
pub const RINGS: u32 = 0;
pub const BOXES: u32 = 1;
pub const PLUS_SIGNS: u32 = 2;
pub const CROSSES: u32 = 3;
pub const BOXED_CROSSES: u32 = 4;
pub const DASHES: u32 = 5;
pub const CENTRE_LINE: u32 = 6;

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

macro_rules! shape_rows {
    ($set:literal) => {
        &[
            concat!($set, "_on"),
            concat!($set, "_kind"),
            concat!($set, "_count"),
            concat!($set, "_seed"),
            concat!($set, "_size"),
            concat!($set, "_vary"),
            concat!($set, "_line"),
            concat!($set, "_gap"),
            concat!($set, "_gap_vary"),
            concat!($set, "_dashes"),
            concat!($set, "_extra"),
            concat!($set, "_colour"),
            concat!($set, "_opacity"),
            concat!($set, "_blend"),
        ]
    };
}

pub const GROUPS: &[ParamGroup] = &[
    group(
        "Over time",
        &[
            "time_on",
            "time_rate",
            "time_mode",
            "time_calm",
            "burst_chance",
            "burst_length",
            "burst_rest",
        ],
    ),
    group(
        "Block shift",
        &[
            "shift_on",
            "shift_count",
            "shift_across",
            "shift_down",
            "shift_direction",
            "shift_width",
            "shift_width_vary",
            "shift_height",
            "shift_height_vary",
            "shift_seed",
            "shift_blend",
            "shift_mix",
        ],
    ),
    group(
        "Pixel sort",
        &[
            "sort_on",
            "sort_path",
            "sort_angle",
            "sort_centre_x",
            "sort_centre_y",
            "sort_finder",
            "sort_trigger",
            "sort_lower",
            "sort_upper",
            "sort_edge",
            "sort_key",
            "sort_tie",
            "sort_order",
            "sort_cell",
            "sort_shortest",
            "sort_cap",
            "sort_longest",
            "sort_progress",
            "sort_show",
            "sort_mix",
        ],
    ),
    group("Shapes 1", shape_rows!("s1")),
    group("Shapes 2", shape_rows!("s2")),
    group("Shapes 3", shape_rows!("s3")),
    group(
        "Block blur",
        &[
            "blur_on",
            "blur_size",
            "blur_count",
            "blur_width",
            "blur_width_vary",
            "blur_height",
            "blur_height_vary",
            "blur_seed",
            "blur_mix",
        ],
    ),
    group(
        "Compression",
        &[
            "jpeg_on",
            "jpeg_size",
            "jpeg_amount",
            "jpeg_detail",
            "jpeg_levels",
            "jpeg_seed",
            "jpeg_mix",
        ],
    ),
    group(
        "Grain",
        &[
            "grain_on",
            "grain_size",
            "grain_strength",
            "grain_layers",
            "grain_roughness",
            "grain_colour",
            "grain_seed",
        ],
    ),
    group(
        "Line warp",
        &[
            "warp_on",
            "warp_waves",
            "warp_distance",
            "warp_phase",
            "warp_speed",
            "warp_seed",
            "warp_mix",
        ],
    ),
    group(
        "Channel split",
        &[
            "split_on",
            "red_across",
            "red_down",
            "red_invert",
            "red_hide",
            "red_mirror_across",
            "red_mirror_down",
            "green_across",
            "green_down",
            "green_invert",
            "green_hide",
            "green_mirror_across",
            "green_mirror_down",
            "blue_across",
            "blue_down",
            "blue_invert",
            "blue_hide",
            "blue_mirror_across",
            "blue_mirror_down",
            "pulse",
            "pulse_gate",
            "split_mix",
        ],
    ),
];

const fn when(param: &'static str, on: &'static str, cond: EnabledCond) -> EnabledWhen {
    EnabledWhen { param, on, cond }
}

const fn is(param: &'static str, on: &'static str, v: u32) -> EnabledWhen {
    when(param, on, EnabledCond::ChoiceIs(v))
}

const fn is_not(param: &'static str, on: &'static str, v: u32) -> EnabledWhen {
    when(param, on, EnabledCond::ChoiceIsNot(v))
}

macro_rules! shape_rules {
    ($set:literal) => {
        [
            is_not(concat!($set, "_count"), concat!($set, "_kind"), CENTRE_LINE),
            is_not(concat!($set, "_seed"), concat!($set, "_kind"), CENTRE_LINE),
            is_not(concat!($set, "_vary"), concat!($set, "_kind"), CENTRE_LINE),
            is(concat!($set, "_gap"), concat!($set, "_kind"), DASHES),
            is(concat!($set, "_gap_vary"), concat!($set, "_kind"), DASHES),
            is(concat!($set, "_dashes"), concat!($set, "_kind"), DASHES),
            is(concat!($set, "_extra"), concat!($set, "_kind"), DASHES),
        ]
    };
}

const BY_CHOICE: &[&[EnabledWhen]] = &[
    &[
        is("time_calm", "time_mode", STEADY),
        is("burst_chance", "time_mode", BURSTS),
        is("burst_length", "time_mode", BURSTS),
        is("burst_rest", "time_mode", BURSTS),
        is("sort_angle", "sort_path", PATH_LINES),
        is_not("sort_centre_x", "sort_path", PATH_LINES),
        is_not("sort_centre_y", "sort_path", PATH_LINES),
        is("sort_trigger", "sort_finder", FINDER_BOUNDS),
        is("sort_lower", "sort_finder", FINDER_BOUNDS),
        is("sort_upper", "sort_finder", FINDER_BOUNDS),
        is("sort_edge", "sort_finder", FINDER_EDGES),
        when("sort_longest", "sort_cap", EnabledCond::BoolIs(true)),
        is_not("pulse_gate", "pulse", 0),
    ],
    &shape_rules!("s1"),
    &shape_rules!("s2"),
    &shape_rules!("s3"),
];

const fn rule_count() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < GROUPS.len() {
        n += GROUPS[i].params.len() - 1;
        i += 1;
    }
    i = 0;
    while i < BY_CHOICE.len() {
        n += BY_CHOICE[i].len();
        i += 1;
    }
    n
}

const fn rules() -> [EnabledWhen; rule_count()] {
    let mut out = [is("", "", 0); rule_count()];
    let mut n = 0;
    let mut i = 0;
    while i < GROUPS.len() {
        let rows = GROUPS[i].params;
        let mut k = 1;
        while k < rows.len() {
            out[n] = when(rows[k], rows[0], EnabledCond::BoolIs(true));
            n += 1;
            k += 1;
        }
        i += 1;
    }
    i = 0;
    while i < BY_CHOICE.len() {
        let mut k = 0;
        while k < BY_CHOICE[i].len() {
            out[n] = BY_CHOICE[i][k];
            n += 1;
            k += 1;
        }
        i += 1;
    }
    out
}

pub const ENABLED_WHEN: &[EnabledWhen] = &rules();

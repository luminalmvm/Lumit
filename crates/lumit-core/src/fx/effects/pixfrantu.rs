//! Pixfrantu: a glitch built from eight stages, run in a fixed order, each
//! one only when its group is switched on — block shift, pixel sort, shapes,
//! block blur, compression, grain, line warp and channel split. Glitch amount
//! scales them all at once, so one key animates the whole glitch, and most
//! stages have a Mix of their own.
//!
//! Every random number comes from Lumit's lattice hash, keyed by the effect's
//! Seed, the stage's own Seed, what is being chosen and, with Change by
//! itself on, the current step in time. Nothing is drawn from a running
//! sequence, so changing one stage never moves another, and a frame is the same
//! every time it is drawn.
//!
//! The CPU code here is the oracle; `fx_pixfrantu.wgsl` mirrors it stage by
//! stage. What both paths share — the blocks, the shapes and the tiles that
//! find them, the blur's rectangles, the warp's row offsets — is worked out
//! once by [`Pixfrantu::plan`].

use crate::fx::{
    cpu,
    maths::lattice_hash,
    noise::{hash01, perlin3, value3},
    params::{ParamId, Params, Value},
    registry::{EffectDef, EffectMetadata, ResolveCx},
    schema::{EffectSchema, EnabledCond, EnabledWhen, ParamGroup},
};
use crate::model::{BlendMode, EffectInstance, EffectValue};
use lumit_fx_macros::Effect;

pub const BLEND_NAMES: &[&str] = BlendMode::NAMES;

pub const RHYTHM_OPTIONS: &[&str] = &["Steady", "Bursts"];
pub const STEADY: u32 = 0;
pub const BURSTS: u32 = 1;

const CUSTOM_BLEND: u32 = BLEND_NAMES.len() as u32;
const SHIFT_BLENDS: &[&str] = &{
    let mut names = ["Custom"; BLEND_NAMES.len() + 1];
    let mut i = 0;
    while i < BLEND_NAMES.len() {
        names[i] = BLEND_NAMES[i];
        i += 1;
    }
    names
};

const PULSE_OPTIONS: &[&str] = &[
    "Off",
    "Invert red",
    "Invert green",
    "Invert blue",
    "Mirror red across",
    "Mirror green across",
    "Mirror blue across",
];
pub const DIRECTION_OPTIONS: &[&str] = &["Toward the middle", "Away from the middle", "Either way"];
pub const TOWARD: u32 = 0;
pub const AWAY: u32 = 1;

pub const PATH_OPTIONS: &[&str] = &["Straight lines", "Rays", "Circles"];
pub const PATH_LINES: u32 = 0;
pub const PATH_RAYS: u32 = 1;
pub const PATH_CIRCLES: u32 = 2;

/// What a pixel can be judged or sorted by.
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
pub const RING: i32 = 0;
pub const BOX: i32 = 1;
pub const PLUS: i32 = 2;
pub const CROSS: i32 = 3;
pub const BOXED: i32 = 4;
pub const DASH: i32 = 5;
pub const CENTRE_LINE: u32 = 6;

/// A line-order entry: the cell index, with [`IN_RUN`] set inside a run.
pub const IN_RUN: u32 = 1 << 31;
pub const INDEX: u32 = (1 << 24) - 1;

/// How big a shape may be, so a squared distance stays inside an `i32` on the
/// card.
pub const SHAPE_LIMIT: i32 = 30_000;
/// The most tile entries the shape lists may take before the tiles grow.
pub const TILE_ENTRY_LIMIT: usize = 4 << 20;
/// The tile size the shape lists start from, in pixels.
pub const TILE_START: u32 = 32;

// The streams the hash is keyed by: one a thing chosen.
const S_X: u32 = 1;
const S_Y: u32 = 2;
const S_W: u32 = 3;
const S_H: u32 = 4;
const S_DX: u32 = 5;
const S_DY: u32 = 6;
const S_SIDE: u32 = 7;
const S_SIZE: u32 = 8;
const S_GAP: u32 = 9;
const S_COUNT: u32 = 10;
const S_CALM: u32 = 11;
const S_BURST: u32 = 12;
/// Which compression blocks are damaged; the card hashes the same stream.
pub const S_DAMAGE: u32 = 13;

// The stages, so two stages on one seed still choose differently.
const STAGE_SHIFT: i32 = 1;
const STAGE_SHAPES: i32 = 2;
const STAGE_BLUR: i32 = 3;
const STAGE_GRAIN: i32 = 4;
const STAGE_WARP: i32 = 5;
const STAGE_CALM: i32 = 6;
const STAGE_BURST: i32 = 7;
const STAGE_JPEG: i32 = 8;

/// The compression stage's threads a block: 8 × 8, as the card's workgroup.
pub const JPEG_THREADS: u32 = 8;

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const fn when(param: &'static str, on: &'static str) -> EnabledWhen {
    EnabledWhen {
        param,
        on,
        cond: EnabledCond::BoolIs(true),
    }
}

const fn choice(param: &'static str, on: &'static str, v: u32) -> EnabledWhen {
    EnabledWhen {
        param,
        on,
        cond: EnabledCond::ChoiceIs(v),
    }
}

const fn choice_not(param: &'static str, on: &'static str, v: u32) -> EnabledWhen {
    EnabledWhen {
        param,
        on,
        cond: EnabledCond::ChoiceIsNot(v),
    }
}

macro_rules! shape_set {
    ($label:literal, $on:literal, $kind:literal, $count:literal, $seed:literal, $size:literal,
     $vary:literal, $line:literal, $gap:literal, $gap_vary:literal, $dashes:literal,
     $extra:literal, $colour:literal, $opacity:literal, $blend:literal) => {
        group(
            $label,
            &[
                $on, $kind, $count, $seed, $size, $vary, $line, $gap, $gap_vary, $dashes, $extra,
                $colour, $opacity, $blend,
            ],
        )
    };
}

pub const GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "Preset",
        params: &["preset"],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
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
            "shift_blend_index",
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
    shape_set!(
        "Shapes 1", "s1_on", "s1_kind", "s1_count", "s1_seed", "s1_size", "s1_vary", "s1_line",
        "s1_gap", "s1_gap_vary", "s1_dashes", "s1_extra", "s1_colour", "s1_opacity", "s1_blend"
    ),
    shape_set!(
        "Shapes 2", "s2_on", "s2_kind", "s2_count", "s2_seed", "s2_size", "s2_vary", "s2_line",
        "s2_gap", "s2_gap_vary", "s2_dashes", "s2_extra", "s2_colour", "s2_opacity", "s2_blend"
    ),
    shape_set!(
        "Shapes 3", "s3_on", "s3_kind", "s3_count", "s3_seed", "s3_size", "s3_vary", "s3_line",
        "s3_gap", "s3_gap_vary", "s3_dashes", "s3_extra", "s3_colour", "s3_opacity", "s3_blend"
    ),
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

macro_rules! shape_rules {
    ($on:literal, $kind:literal, $count:literal, $seed:literal, $size:literal, $vary:literal,
     $line:literal, $gap:literal, $gap_vary:literal, $dashes:literal, $extra:literal,
     $colour:literal, $opacity:literal, $blend:literal) => {
        [
            when($kind, $on),
            when($count, $on),
            when($seed, $on),
            when($size, $on),
            when($vary, $on),
            when($line, $on),
            when($gap, $on),
            choice($gap, $kind, DASH as u32),
            when($gap_vary, $on),
            choice($gap_vary, $kind, DASH as u32),
            when($dashes, $on),
            choice($dashes, $kind, DASH as u32),
            when($extra, $on),
            choice($extra, $kind, DASH as u32),
            when($colour, $on),
            when($opacity, $on),
            when($blend, $on),
        ]
    };
}

const S1: [EnabledWhen; 17] = shape_rules!(
    "s1_on", "s1_kind", "s1_count", "s1_seed", "s1_size", "s1_vary", "s1_line", "s1_gap",
    "s1_gap_vary", "s1_dashes", "s1_extra", "s1_colour", "s1_opacity", "s1_blend"
);
const S2: [EnabledWhen; 17] = shape_rules!(
    "s2_on", "s2_kind", "s2_count", "s2_seed", "s2_size", "s2_vary", "s2_line", "s2_gap",
    "s2_gap_vary", "s2_dashes", "s2_extra", "s2_colour", "s2_opacity", "s2_blend"
);
const S3: [EnabledWhen; 17] = shape_rules!(
    "s3_on", "s3_kind", "s3_count", "s3_seed", "s3_size", "s3_vary", "s3_line", "s3_gap",
    "s3_gap_vary", "s3_dashes", "s3_extra", "s3_colour", "s3_opacity", "s3_blend"
);

const REST: &[EnabledWhen] = &[
    when("time_rate", "time_on"),
    when("time_mode", "time_on"),
    when("time_calm", "time_on"),
    choice("time_calm", "time_mode", STEADY),
    when("burst_chance", "time_on"),
    choice("burst_chance", "time_mode", BURSTS),
    when("burst_length", "time_on"),
    choice("burst_length", "time_mode", BURSTS),
    when("burst_rest", "time_on"),
    choice("burst_rest", "time_mode", BURSTS),
    when("shift_mix", "shift_on"),
    when("sort_progress", "sort_on"),
    when("sort_mix", "sort_on"),
    when("blur_mix", "blur_on"),
    when("jpeg_size", "jpeg_on"),
    when("jpeg_amount", "jpeg_on"),
    when("jpeg_detail", "jpeg_on"),
    when("jpeg_levels", "jpeg_on"),
    when("jpeg_seed", "jpeg_on"),
    when("jpeg_mix", "jpeg_on"),
    when("warp_mix", "warp_on"),
    when("pulse", "split_on"),
    choice_not("pulse_gate", "pulse", 0),
    when("pulse_gate", "split_on"),
    when("split_mix", "split_on"),
    when("shift_count", "shift_on"),
    when("shift_across", "shift_on"),
    when("shift_down", "shift_on"),
    when("shift_direction", "shift_on"),
    when("shift_width", "shift_on"),
    when("shift_width_vary", "shift_on"),
    when("shift_height", "shift_on"),
    when("shift_height_vary", "shift_on"),
    when("shift_seed", "shift_on"),
    when("shift_blend", "shift_on"),
    when("shift_blend_index", "shift_on"),
    choice("shift_blend_index", "shift_blend", CUSTOM_BLEND),
    when("sort_path", "sort_on"),
    when("sort_angle", "sort_on"),
    choice("sort_angle", "sort_path", PATH_LINES),
    when("sort_centre_x", "sort_on"),
    choice_not("sort_centre_x", "sort_path", PATH_LINES),
    when("sort_centre_y", "sort_on"),
    choice_not("sort_centre_y", "sort_path", PATH_LINES),
    when("sort_finder", "sort_on"),
    when("sort_trigger", "sort_on"),
    choice("sort_trigger", "sort_finder", FINDER_BOUNDS),
    when("sort_lower", "sort_on"),
    choice("sort_lower", "sort_finder", FINDER_BOUNDS),
    when("sort_upper", "sort_on"),
    choice("sort_upper", "sort_finder", FINDER_BOUNDS),
    when("sort_edge", "sort_on"),
    choice("sort_edge", "sort_finder", FINDER_EDGES),
    when("sort_key", "sort_on"),
    when("sort_tie", "sort_on"),
    when("sort_order", "sort_on"),
    when("sort_cell", "sort_on"),
    when("sort_shortest", "sort_on"),
    when("sort_cap", "sort_on"),
    when("sort_longest", "sort_on"),
    when("sort_longest", "sort_cap"),
    when("sort_show", "sort_on"),
    when("blur_size", "blur_on"),
    when("blur_count", "blur_on"),
    when("blur_width", "blur_on"),
    when("blur_width_vary", "blur_on"),
    when("blur_height", "blur_on"),
    when("blur_height_vary", "blur_on"),
    when("blur_seed", "blur_on"),
    when("grain_size", "grain_on"),
    when("grain_strength", "grain_on"),
    when("grain_layers", "grain_on"),
    when("grain_roughness", "grain_on"),
    when("grain_colour", "grain_on"),
    when("grain_seed", "grain_on"),
    when("warp_waves", "warp_on"),
    when("warp_distance", "warp_on"),
    when("warp_phase", "warp_on"),
    when("warp_speed", "warp_on"),
    when("warp_seed", "warp_on"),
    when("red_across", "split_on"),
    when("red_down", "split_on"),
    when("red_invert", "split_on"),
    when("red_hide", "split_on"),
    when("red_mirror_across", "split_on"),
    when("red_mirror_down", "split_on"),
    when("green_across", "split_on"),
    when("green_down", "split_on"),
    when("green_invert", "split_on"),
    when("green_hide", "split_on"),
    when("green_mirror_across", "split_on"),
    when("green_mirror_down", "split_on"),
    when("blue_across", "split_on"),
    when("blue_down", "split_on"),
    when("blue_invert", "split_on"),
    when("blue_hide", "split_on"),
    when("blue_mirror_across", "split_on"),
    when("blue_mirror_down", "split_on"),
];

const fn join() -> [EnabledWhen; REST.len() + 51] {
    let mut out = [when("", ""); REST.len() + 51];
    let mut i = 0;
    while i < REST.len() {
        out[i] = REST[i];
        i += 1;
    }
    let sets = [S1, S2, S3];
    let mut s = 0;
    while s < 3 {
        let mut k = 0;
        while k < 17 {
            out[i] = sets[s][k];
            i += 1;
            k += 1;
        }
        s += 1;
    }
    out
}

const RULES: [EnabledWhen; REST.len() + 51] = join();
pub const ENABLED_WHEN: &[EnabledWhen] = &RULES;

/// Pixfrantu's controls.
#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "pixfrantu",
    label = "Pixfrantu",
    version = 1,
    category = Distortion,
    cost = Heavy,
    roi = FullFrame,
    groups = GROUPS,
    enabled_when = ENABLED_WHEN,
)]
pub struct Pixfrantu {
    /// Which of [`LOOKS`] the rows were last set to. Picking one sets them;
    /// the picture is drawn from the rows, never from this.
    #[choice(label = "Preset", options = *LOOK_NAMES, default = 0)]
    pub preset: u32,
    /// Keys every stage, so one change gives a whole new glitch.
    #[seed(label = "Seed")]
    pub seed: u32,
    /// Scales every stage at once: block counts and distances, the sort's
    /// progress, shapes, blur, damaged blocks, grain, warp and split.
    #[slider(label = "Glitch amount", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub amount: f32,

    #[toggle(label = "Change by itself", default = false)]
    pub time_on: bool,
    #[slider(label = "Changes per second", min = 0.5, max = 30.0, default = 8.0, hard_min = 0.01, hard_max = 240.0, unit = Raw)]
    pub time_rate: f32,
    #[choice(label = "Rhythm", options = *RHYTHM_OPTIONS, default = 0)]
    pub time_mode: u32,
    #[slider(label = "Clean moments", min = 0.0, max = 100.0, default = 0.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub time_calm: f32,
    #[slider(label = "Burst chance", min = 0.0, max = 100.0, default = 15.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub burst_chance: f32,
    #[counter(label = "Burst length", min = 1, max = 30, default = 3, hard_min = 1, hard_max = 240, unit = Raw)]
    pub burst_length: i32,
    #[slider(label = "Between bursts", min = 0.0, max = 100.0, default = 0.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub burst_rest: f32,

    #[toggle(label = "Enabled", default = true)]
    pub shift_on: bool,
    #[counter(label = "Block count", min = 1, max = 100, default = 40, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub shift_count: i32,
    #[slider(label = "Shift across", min = -1000.0, max = 1000.0, default = 240.0, unit = Px)]
    pub shift_across: f32,
    #[slider(label = "Shift down", min = -1000.0, max = 1000.0, default = 0.0, unit = Px)]
    pub shift_down: f32,
    #[choice(label = "Direction", options = *DIRECTION_OPTIONS, default = 0)]
    pub shift_direction: u32,
    #[slider(label = "Base width", min = 1.0, max = 1000.0, default = 60.0, hard_min = 1.0, unit = Px)]
    pub shift_width: f32,
    #[slider(label = "Width variation", min = 0.0, max = 1000.0, default = 240.0, hard_min = 0.0, unit = Px)]
    pub shift_width_vary: f32,
    #[slider(label = "Base height", min = 1.0, max = 1000.0, default = 20.0, hard_min = 1.0, unit = Px)]
    pub shift_height: f32,
    #[slider(label = "Height variation", min = 0.0, max = 1000.0, default = 30.0, hard_min = 0.0, unit = Px)]
    pub shift_height_vary: f32,
    #[seed(label = "Seed")]
    pub shift_seed: u32,
    #[choice(label = "Blend", options = *SHIFT_BLENDS, default = 0)]
    pub shift_blend: u32,
    #[counter(label = "Index", min = 0, max = 25, default = 0, hard_min = 0, hard_max = 25, unit = Raw)]
    pub shift_blend_index: i32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub shift_mix: f32,

    #[toggle(label = "Enabled", default = false)]
    pub sort_on: bool,
    #[choice(label = "Path", options = *PATH_OPTIONS, default = 0)]
    pub sort_path: u32,
    #[dial(label = "Angle", default = 0.0, step = 15.0)]
    pub sort_angle: f32,
    #[slider(label = "Sort centre X", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub sort_centre_x: f32,
    #[slider(label = "Sort centre Y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub sort_centre_y: f32,
    #[choice(label = "Run finder", options = *FINDER_OPTIONS, default = 0)]
    pub sort_finder: u32,
    #[choice(label = "Runs follow", options = *MEASURE_OPTIONS, default = 0)]
    pub sort_trigger: u32,
    #[slider(label = "Lower bound", min = 0.0, max = 100.0, default = 25.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub sort_lower: f32,
    #[slider(label = "Upper bound", min = 0.0, max = 100.0, default = 80.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub sort_upper: f32,
    #[slider(label = "Edge sensitivity", min = 0.0, max = 100.0, default = 60.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub sort_edge: f32,
    #[choice(label = "Sort by", options = *MEASURE_OPTIONS, default = 0)]
    pub sort_key: u32,
    #[choice(label = "Ties by", options = *MEASURE_OPTIONS, default = 1)]
    pub sort_tie: u32,
    #[choice(label = "Order", options = *ORDER_OPTIONS, default = 1)]
    pub sort_order: u32,
    #[slider(label = "Cell size", min = 1.0, max = 100.0, default = 1.0, hard_min = 1.0, hard_max = 1000.0, unit = Px)]
    pub sort_cell: f32,
    #[counter(label = "Shortest run", min = 0, max = 100, default = 0, hard_min = 0, hard_max = 100000, unit = Raw)]
    pub sort_shortest: i32,
    #[toggle(label = "Cap run length", default = false)]
    pub sort_cap: bool,
    #[counter(label = "Longest run", min = 1, max = 500, default = 60, hard_min = 1, hard_max = 100000, unit = Raw)]
    pub sort_longest: i32,
    /// How far the cells have moved toward their sorted places: keyed from
    /// 0 to 100, the runs melt into order.
    #[slider(label = "Sort progress", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub sort_progress: f32,
    #[choice(label = "Show", options = *SHOW_OPTIONS, default = 0)]
    pub sort_show: u32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub sort_mix: f32,

    #[toggle(label = "Enabled", default = false)]
    pub s1_on: bool,
    #[choice(label = "Shape", options = *KIND_OPTIONS, default = 1)]
    pub s1_kind: u32,
    #[counter(label = "Count", min = 1, max = 1000, default = 12, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s1_count: i32,
    #[seed(label = "Seed")]
    pub s1_seed: u32,
    #[slider(label = "Size", min = 0.0, max = 1000.0, default = 40.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s1_size: f32,
    #[slider(label = "Size variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s1_vary: f32,
    #[slider(label = "Line width", min = 0.0, max = 100.0, default = 2.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s1_line: f32,
    #[slider(label = "Gap", min = 0.0, max = 1000.0, default = 8.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s1_gap: f32,
    #[slider(label = "Gap variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s1_gap_vary: f32,
    #[counter(label = "Dashes per line", min = 1, max = 200, default = 16, hard_min = 1, hard_max = 10000, unit = Raw)]
    pub s1_dashes: i32,
    #[counter(label = "Extra dashes", min = 0, max = 200, default = 8, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s1_extra: i32,
    #[colour(label = "Colour", default = [1.0, 1.0, 1.0, 1.0])]
    pub s1_colour: [f32; 4],
    #[slider(label = "Opacity", min = 0.0, max = 100.0, default = 60.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub s1_opacity: f32,
    #[choice(label = "Blend", options = *BLEND_NAMES, default = 0)]
    pub s1_blend: u32,

    #[toggle(label = "Enabled", default = false)]
    pub s2_on: bool,
    #[choice(label = "Shape", options = *KIND_OPTIONS, default = 0)]
    pub s2_kind: u32,
    #[counter(label = "Count", min = 1, max = 1000, default = 12, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s2_count: i32,
    #[seed(label = "Seed")]
    pub s2_seed: u32,
    #[slider(label = "Size", min = 0.0, max = 1000.0, default = 24.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s2_size: f32,
    #[slider(label = "Size variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s2_vary: f32,
    #[slider(label = "Line width", min = 0.0, max = 100.0, default = 2.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s2_line: f32,
    #[slider(label = "Gap", min = 0.0, max = 1000.0, default = 8.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s2_gap: f32,
    #[slider(label = "Gap variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s2_gap_vary: f32,
    #[counter(label = "Dashes per line", min = 1, max = 200, default = 16, hard_min = 1, hard_max = 10000, unit = Raw)]
    pub s2_dashes: i32,
    #[counter(label = "Extra dashes", min = 0, max = 200, default = 8, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s2_extra: i32,
    #[colour(label = "Colour", default = [1.0, 1.0, 1.0, 1.0])]
    pub s2_colour: [f32; 4],
    #[slider(label = "Opacity", min = 0.0, max = 100.0, default = 60.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub s2_opacity: f32,
    #[choice(label = "Blend", options = *BLEND_NAMES, default = 0)]
    pub s2_blend: u32,

    #[toggle(label = "Enabled", default = false)]
    pub s3_on: bool,
    #[choice(label = "Shape", options = *KIND_OPTIONS, default = 5)]
    pub s3_kind: u32,
    #[counter(label = "Count", min = 1, max = 1000, default = 6, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s3_count: i32,
    #[seed(label = "Seed")]
    pub s3_seed: u32,
    #[slider(label = "Size", min = 0.0, max = 1000.0, default = 10.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s3_size: f32,
    #[slider(label = "Size variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s3_vary: f32,
    #[slider(label = "Line width", min = 0.0, max = 100.0, default = 4.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s3_line: f32,
    #[slider(label = "Gap", min = 0.0, max = 1000.0, default = 8.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s3_gap: f32,
    #[slider(label = "Gap variation", min = 0.0, max = 1000.0, default = 0.0, hard_min = 0.0, hard_max = 30000.0, unit = Px)]
    pub s3_gap_vary: f32,
    #[counter(label = "Dashes per line", min = 1, max = 200, default = 16, hard_min = 1, hard_max = 10000, unit = Raw)]
    pub s3_dashes: i32,
    #[counter(label = "Extra dashes", min = 0, max = 200, default = 8, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub s3_extra: i32,
    #[colour(label = "Colour", default = [1.0, 1.0, 1.0, 1.0])]
    pub s3_colour: [f32; 4],
    #[slider(label = "Opacity", min = 0.0, max = 100.0, default = 60.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub s3_opacity: f32,
    #[choice(label = "Blend", options = *BLEND_NAMES, default = 0)]
    pub s3_blend: u32,

    #[toggle(label = "Enabled", default = false)]
    pub blur_on: bool,
    #[slider(label = "Blur size", min = 0.0, max = 100.0, default = 12.0, hard_min = 0.0, hard_max = 500.0, unit = Px)]
    pub blur_size: f32,
    #[counter(label = "Block count", min = 1, max = 100, default = 8, hard_min = 0, hard_max = 10000, unit = Raw)]
    pub blur_count: i32,
    #[slider(label = "Base width", min = 1.0, max = 1000.0, default = 120.0, hard_min = 0.0, unit = Px)]
    pub blur_width: f32,
    #[slider(label = "Width variation", min = 0.0, max = 1000.0, default = 80.0, hard_min = 0.0, unit = Px)]
    pub blur_width_vary: f32,
    #[slider(label = "Base height", min = 1.0, max = 1000.0, default = 40.0, hard_min = 0.0, unit = Px)]
    pub blur_height: f32,
    #[slider(label = "Height variation", min = 0.0, max = 1000.0, default = 40.0, hard_min = 0.0, unit = Px)]
    pub blur_height_vary: f32,
    #[seed(label = "Seed")]
    pub blur_seed: u32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub blur_mix: f32,

    #[toggle(label = "Enabled", default = false)]
    pub jpeg_on: bool,
    #[slider(label = "Block size", min = 4.0, max = 64.0, default = 8.0, hard_min = 4.0, hard_max = 256.0, unit = Px)]
    pub jpeg_size: f32,
    #[slider(label = "Damaged blocks", min = 0.0, max = 100.0, default = 40.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub jpeg_amount: f32,
    #[slider(label = "Detail kept", min = 0.0, max = 100.0, default = 0.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub jpeg_detail: f32,
    #[counter(label = "Colour levels", min = 2, max = 64, default = 8, hard_min = 2, hard_max = 256, unit = Raw)]
    pub jpeg_levels: i32,
    #[seed(label = "Seed")]
    pub jpeg_seed: u32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub jpeg_mix: f32,

    #[toggle(label = "Enabled", default = false)]
    pub grain_on: bool,
    #[slider(label = "Grain size", min = 0.5, max = 50.0, default = 3.0, hard_min = 0.1, hard_max = 2000.0, unit = Px)]
    pub grain_size: f32,
    #[slider(label = "Strength", min = 0.0, max = 100.0, default = 25.0, hard_min = 0.0, hard_max = 400.0, unit = Percent)]
    pub grain_strength: f32,
    #[counter(label = "Detail layers", min = 1, max = 6, default = 2, hard_min = 1, hard_max = 8, unit = Raw)]
    pub grain_layers: i32,
    #[slider(label = "Roughness", min = 0.0, max = 100.0, default = 50.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub grain_roughness: f32,
    #[colour(label = "Colour", default = [1.0, 1.0, 1.0, 1.0])]
    pub grain_colour: [f32; 4],
    #[seed(label = "Seed")]
    pub grain_seed: u32,

    #[toggle(label = "Enabled", default = false)]
    pub warp_on: bool,
    #[slider(label = "Waves", min = 0.0, max = 100.0, default = 12.0, hard_min = 0.0, hard_max = 10000.0, unit = Raw)]
    pub warp_waves: f32,
    #[slider(label = "Distance", min = 0.0, max = 500.0, default = 40.0, hard_min = 0.0, unit = Px)]
    pub warp_distance: f32,
    #[slider(label = "Phase", min = -100.0, max = 100.0, default = 0.0, unit = Raw)]
    pub warp_phase: f32,
    #[slider(label = "Speed", min = -10.0, max = 10.0, default = 0.0, hard_min = -1000.0, hard_max = 1000.0, unit = Raw)]
    pub warp_speed: f32,
    #[seed(label = "Seed")]
    pub warp_seed: u32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub warp_mix: f32,

    #[toggle(label = "Enabled", default = false)]
    pub split_on: bool,
    #[slider(label = "Red across", min = -100.0, max = 100.0, default = 6.0, unit = Px)]
    pub red_across: f32,
    #[slider(label = "Red down", min = -100.0, max = 100.0, default = 0.0, unit = Px)]
    pub red_down: f32,
    #[toggle(label = "Invert red", default = false)]
    pub red_invert: bool,
    #[toggle(label = "Hide red", default = false)]
    pub red_hide: bool,
    #[toggle(label = "Mirror red across", default = false)]
    pub red_mirror_across: bool,
    #[toggle(label = "Mirror red down", default = false)]
    pub red_mirror_down: bool,
    #[slider(label = "Green across", min = -100.0, max = 100.0, default = 0.0, unit = Px)]
    pub green_across: f32,
    #[slider(label = "Green down", min = -100.0, max = 100.0, default = 0.0, unit = Px)]
    pub green_down: f32,
    #[toggle(label = "Invert green", default = false)]
    pub green_invert: bool,
    #[toggle(label = "Hide green", default = false)]
    pub green_hide: bool,
    #[toggle(label = "Mirror green across", default = false)]
    pub green_mirror_across: bool,
    #[toggle(label = "Mirror green down", default = false)]
    pub green_mirror_down: bool,
    #[slider(label = "Blue across", min = -100.0, max = 100.0, default = -6.0, unit = Px)]
    pub blue_across: f32,
    #[slider(label = "Blue down", min = -100.0, max = 100.0, default = 0.0, unit = Px)]
    pub blue_down: f32,
    #[toggle(label = "Invert blue", default = false)]
    pub blue_invert: bool,
    #[toggle(label = "Hide blue", default = false)]
    pub blue_hide: bool,
    #[toggle(label = "Mirror blue across", default = false)]
    pub blue_mirror_across: bool,
    #[toggle(label = "Mirror blue down", default = false)]
    pub blue_mirror_down: bool,
    #[choice(label = "Pulse", options = *PULSE_OPTIONS, default = 0)]
    pub pulse: u32,
    #[counter(label = "Gate", min = 0, max = 1, default = 0, hard_min = 0, hard_max = 1, unit = Raw)]
    pub pulse_gate: i32,
    #[slider(label = "Mix", min = 0.0, max = 100.0, default = 100.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub split_mix: f32,
}

// ------------------------------------------------------------------ the plan

/// One shifted block: the rectangle copied and how far it moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub dx: i32,
    pub dy: i32,
}

/// One set of shapes, drawn in its own colour over the picture.
#[derive(Debug, Clone, PartialEq)]
pub struct ShapeLayer {
    /// Premultiplied linear colour.
    pub colour: [f32; 4],
    pub blend: u32,
    /// `[kind, …]` eight numbers a shape, as [`hit`] reads them.
    pub shapes: Vec<[i32; 8]>,
}

/// The shapes of every set, with the tiles that say which shapes can touch
/// which part of the picture.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ShapePlan {
    pub layers: Vec<ShapeLayer>,
    /// The tile's side, pixels.
    pub tile: u32,
    pub tiles_x: u32,
    pub tiles_y: u32,
    /// Per set, per tile: `[first, count]` into [`Self::entries`].
    pub spans: Vec<[i32; 2]>,
    /// Shape indices within their set.
    pub entries: Vec<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SortPlan {
    pub path: u32,
    pub cos: f32,
    pub sin: f32,
    pub centre: [f32; 2],
    /// The line space: how long a line is and how many there are, in pixels.
    pub line_w: u32,
    pub line_h: u32,
    pub cell: u32,
    pub cells_w: u32,
    pub cells_h: u32,
    pub trigger: u32,
    pub key: u32,
    pub tie: u32,
    /// `Some(level)` for Edges: a run stops at an edge this strong.
    pub edge: Option<f32>,
    pub lower: f32,
    pub upper: f32,
    pub shortest: u32,
    pub longest: u32,
    pub falling: bool,
    pub show: u32,
    /// Steps around a full turn, for Rays and Circles.
    pub turn: u32,
    /// How far a cell has gone toward its sorted place, `0..=1`.
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GrainPlan {
    pub seed: u32,
    /// Grain cells per pixel.
    pub scale: f32,
    pub layers: u32,
    pub roughness: f32,
    /// Grain colour times strength.
    pub colour: [f32; 3],
    pub depth: f32,
}

/// The block blur: its size, its rectangles, and the part of the picture the
/// blur has to cover, `[left, top, right, bottom)`.
#[derive(Debug, Clone, PartialEq)]
pub struct BlurPlan {
    pub size: f32,
    pub rects: Vec<[i32; 4]>,
    pub area: [u32; 4],
}

/// Compression: blocks of `size` pixels, the share of them damaged (picked by
/// [`S_DAMAGE`] under `key` at `step`), the detail they keep and the colour
/// levels they fall to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JpegPlan {
    pub size: u32,
    pub key: u32,
    pub step: i32,
    pub damaged: f32,
    pub detail: f32,
    pub levels: u32,
}

/// What each stage keeps of the picture it was handed: 0 shows the stage
/// whole (Mix 100%), 1 would leave the picture as it came.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Keeps {
    pub shift: f32,
    pub sort: f32,
    pub blur: f32,
    pub jpeg: f32,
    pub warp: f32,
    pub split: f32,
}

/// One channel of the split: its offset and its four switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channel {
    pub dx: i32,
    pub dy: i32,
    pub invert: bool,
    pub hide: bool,
    pub mirror_x: bool,
    pub mirror_y: bool,
}

impl Channel {
    #[must_use]
    pub fn flags(self) -> i32 {
        i32::from(self.invert)
            | (i32::from(self.hide) << 1)
            | (i32::from(self.mirror_x) << 2)
            | (i32::from(self.mirror_y) << 3)
    }
}

/// Everything a frame needs, worked out once and read by both paths.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Plan {
    pub blocks: Option<(Vec<Block>, u32)>,
    pub sort: Option<SortPlan>,
    pub shapes: Option<ShapePlan>,
    pub blur: Option<BlurPlan>,
    pub jpeg: Option<JpegPlan>,
    pub grain: Option<GrainPlan>,
    pub warp: Option<Vec<i32>>,
    pub split: Option<[Channel; 3]>,
    pub keep: Keeps,
}

impl Plan {
    #[must_use]
    pub fn is_identity(&self) -> bool {
        self.blocks.is_none()
            && self.sort.is_none()
            && self.shapes.is_none()
            && self.blur.is_none()
            && self.jpeg.is_none()
            && self.grain.is_none()
            && self.warp.is_none()
            && self.split.is_none()
    }
}

/// When the frame is drawn: the step Change by itself is on (0 with it off)
/// and the layer time, seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    pub step: i32,
    pub time: f32,
}

/// A number in `0..1` for thing `i` of stream `stream`, under `key` at `step`.
fn pick(key: u32, stream: u32, i: usize, step: i32) -> f32 {
    hash01(key, stream, i as i32, step, 0)
}

/// A stage's key: the effect's Seed and the stage's own, kept apart per stage.
fn key(seed: u32, own: u32, stage: i32) -> u32 {
    lattice_hash(seed, own, stage, 0, 0)
}

fn px_whole(v: f32) -> i32 {
    v.max(0.0).round().min(SHAPE_LIMIT as f32) as i32
}

struct SetRows {
    on: bool,
    kind: u32,
    count: i32,
    seed: u32,
    size: f32,
    vary: f32,
    line: f32,
    gap: f32,
    gap_vary: f32,
    dashes: i32,
    extra: i32,
    colour: [f32; 4],
    opacity: f32,
    blend: u32,
}

impl Pixfrantu {
    /// The step and layer time the derivation pushed.
    pub const DERIVED_STEP: ParamId = ParamId::new("derived.step");
    pub const DERIVED_TIME: ParamId = ParamId::new("derived.time");

    #[must_use]
    pub fn moment(p: Params<'_>) -> Moment {
        Moment {
            step: p.float(Self::DERIVED_STEP, 0.0) as i32,
            time: p.float(Self::DERIVED_TIME, 0.0),
        }
    }

    fn blend(v: u32) -> u32 {
        v.min(BLEND_NAMES.len() as u32 - 1)
    }

    #[must_use]
    pub fn plan(self, w: u32, h: u32, at: Moment) -> Plan {
        if w == 0 || h == 0 {
            return Plan::default();
        }
        let step = if self.time_on { at.step } else { 0 };
        let a = self.strength(step);
        if a <= 0.0 {
            return Plan::default();
        }
        let sets = self.sets();
        let mix = |on: bool, m: f32| on && m > 0.0;
        let keep = |m: f32| 1.0 - (m / 100.0).clamp(0.0, 1.0);
        Plan {
            blocks: mix(self.shift_on, self.shift_mix)
                .then(|| {
                    let blend = if self.shift_blend == CUSTOM_BLEND {
                        self.shift_blend_index.max(0) as u32
                    } else {
                        self.shift_blend
                    };
                    (self.blocks_at(w, h, step, a), Self::blend(blend))
                })
                .filter(|(b, _)| !b.is_empty()),
            sort: mix(self.sort_on, self.sort_mix)
                .then(|| self.sorting(w, h, a))
                .filter(|s| s.progress > 0.0 || s.show != SHOW_RESULT),
            shapes: shape_plan(self.seed, &sets, w, h, step, a),
            blur: mix(self.blur_on, self.blur_mix)
                .then(|| self.blurred(w, h, step, a))
                .flatten(),
            jpeg: mix(self.jpeg_on, self.jpeg_mix)
                .then(|| JpegPlan {
                    size: (self.jpeg_size.round() as u32).clamp(4, 256),
                    key: key(self.seed, self.jpeg_seed, STAGE_JPEG),
                    step,
                    damaged: (self.jpeg_amount / 100.0).clamp(0.0, 1.0) * a,
                    detail: (self.jpeg_detail / 100.0).clamp(0.0, 1.0),
                    levels: self.jpeg_levels.clamp(2, 256) as u32,
                })
                .filter(|j| j.damaged > 0.0),
            grain: self.grain_on.then(|| GrainPlan {
                seed: key(self.seed, self.grain_seed, STAGE_GRAIN),
                scale: 1.0 / self.grain_size.max(0.01),
                layers: self.grain_layers.clamp(1, 8) as u32,
                roughness: (self.grain_roughness / 100.0).clamp(0.0, 1.0),
                colour: {
                    let k = self.grain_strength.max(0.0) / 100.0 * a;
                    [
                        self.grain_colour[0] * k,
                        self.grain_colour[1] * k,
                        self.grain_colour[2] * k,
                    ]
                },
                depth: step as f32,
            }),
            warp: mix(self.warp_on, self.warp_mix).then(|| self.warp(h, step, at.time, a)),
            split: mix(self.split_on, self.split_mix).then(|| {
                let pulse = if self.pulse_gate > 0 { self.pulse } else { 0 };
                let ch = |x: f32, y: f32, invert, hide, mirror_x, mirror_y| Channel {
                    dx: (-x * a).round() as i32,
                    dy: (-y * a).round() as i32,
                    invert,
                    hide,
                    mirror_x,
                    mirror_y,
                };
                [
                    ch(
                        self.red_across,
                        self.red_down,
                        self.red_invert ^ (pulse == 1),
                        self.red_hide,
                        self.red_mirror_across ^ (pulse == 4),
                        self.red_mirror_down,
                    ),
                    ch(
                        self.green_across,
                        self.green_down,
                        self.green_invert ^ (pulse == 2),
                        self.green_hide,
                        self.green_mirror_across ^ (pulse == 5),
                        self.green_mirror_down,
                    ),
                    ch(
                        self.blue_across,
                        self.blue_down,
                        self.blue_invert ^ (pulse == 3),
                        self.blue_hide,
                        self.blue_mirror_across ^ (pulse == 6),
                        self.blue_mirror_down,
                    ),
                ]
            }),
            keep: Keeps {
                shift: keep(self.shift_mix),
                sort: keep(self.sort_mix),
                blur: keep(self.blur_mix),
                jpeg: keep(self.jpeg_mix),
                warp: keep(self.warp_mix),
                split: keep(self.split_mix),
            },
        }
    }

    /// How much of the glitch shows at `step`, `0..=1`: Glitch amount, times
    /// what Change by itself leaves — nothing at a clean moment, Between
    /// bursts outside a burst.
    #[must_use]
    pub fn strength(self, step: i32) -> f32 {
        let a = (self.amount / 100.0).clamp(0.0, 1.0);
        if !self.time_on {
            return a;
        }
        if self.time_mode == BURSTS {
            if self.in_burst(step) {
                a
            } else {
                a * (self.burst_rest / 100.0).clamp(0.0, 1.0)
            }
        } else if self.time_calm > 0.0
            && pick(key(self.seed, 0, STAGE_CALM), S_CALM, 0, step) < self.time_calm / 100.0
        {
            0.0
        } else {
            a
        }
    }

    /// Whether `step` falls in a burst: one starts at a step with Burst
    /// chance, and lasts Burst length steps.
    #[must_use]
    pub fn in_burst(self, step: i32) -> bool {
        let chance = (self.burst_chance / 100.0).clamp(0.0, 1.0);
        let k = key(self.seed, 0, STAGE_BURST);
        let len = self.burst_length.clamp(1, 240);
        (0..len).any(|back| pick(k, S_BURST, 0, step.saturating_sub(back)) < chance)
    }

    /// The blocks: placed anywhere, sized from a base plus a share of the
    /// variation, and moved by up to the shift in the chosen direction.
    #[must_use]
    pub fn blocks(self, w: u32, h: u32, step: i32) -> Vec<Block> {
        self.blocks_at(w, h, step, 1.0)
    }

    /// The blocks at glitch strength `a`: the first `a` of them, moved `a` as
    /// far.
    #[must_use]
    pub fn blocks_at(self, w: u32, h: u32, step: i32, a: f32) -> Vec<Block> {
        let n = scaled(self.shift_count.clamp(0, 10_000), a);
        let k = key(self.seed, self.shift_seed, STAGE_SHIFT);
        let (wf, hf) = (w as f32, h as f32);
        (0..n)
            .map(|i| {
                let r = |s: u32| pick(k, s, i, step);
                let bw = (self.shift_width.max(1.0) + r(S_W) * self.shift_width_vary.max(0.0))
                    .round()
                    .max(1.0);
                let bh = (self.shift_height.max(1.0) + r(S_H) * self.shift_height_vary.max(0.0))
                    .round()
                    .max(1.0);
                let cx = r(S_X) * wf;
                let cy = r(S_Y) * hf;
                let side = |centre: f32, middle: f32| -> f32 {
                    let toward = if centre > middle { -1.0 } else { 1.0 };
                    match self.shift_direction {
                        TOWARD => toward,
                        AWAY => -toward,
                        _ => {
                            if r(S_SIDE) < 0.5 {
                                -1.0
                            } else {
                                1.0
                            }
                        }
                    }
                };
                let dx = (r(S_DX) * self.shift_across * a * side(cx, wf * 0.5)).round();
                let dy = (r(S_DY) * self.shift_down * a * side(cy, hf * 0.5)).round();
                Block {
                    x: (cx - bw * 0.5).round() as i32,
                    y: (cy - bh * 0.5).round() as i32,
                    w: bw.min(1e6) as i32,
                    h: bh.min(1e6) as i32,
                    dx: dx.clamp(-1e6, 1e6) as i32,
                    dy: dy.clamp(-1e6, 1e6) as i32,
                }
            })
            .collect()
    }

    fn sorting(self, w: u32, h: u32, amount: f32) -> SortPlan {
        let path = self.sort_path.min(PATH_CIRCLES);
        let a = self.sort_angle.to_radians();
        let (sin, cos) = (a.sin(), a.cos());
        let (wf, hf) = (w as f32, h as f32);
        let centre = [self.sort_centre_x, self.sort_centre_y];
        let turn = (2 * (w + h)).max(4);
        let (line_w, line_h) = if path == PATH_LINES {
            (
                ((wf * cos).abs() + (hf * sin).abs()).ceil().max(1.0) as u32,
                ((wf * sin).abs() + (hf * cos).abs()).ceil().max(1.0) as u32,
            )
        } else {
            // From the centre to the farthest corner.
            let mx = centre[0].abs().max((wf - centre[0]).abs());
            let my = centre[1].abs().max((hf - centre[1]).abs());
            let reach = mx.hypot(my).ceil().clamp(1.0, 65_536.0) as u32;
            if path == PATH_RAYS {
                (reach, turn)
            } else {
                // Each circle is as long as it is round; the outermost is the longest.
                (
                    circle_steps(
                        reach.div_ceil(cell_of(self.sort_cell)) - 1,
                        cell_of(self.sort_cell),
                    ),
                    reach,
                )
            }
        };
        let cell = cell_of(self.sort_cell);
        let (cells_w, cells_h) = (line_w.div_ceil(cell).min(INDEX), line_h.div_ceil(cell));
        let edges = self.sort_finder == FINDER_EDGES;
        let (lower, upper) = (self.sort_lower / 100.0, self.sort_upper / 100.0);
        SortPlan {
            path,
            cos,
            sin,
            centre,
            line_w,
            line_h,
            cell,
            cells_w,
            cells_h,
            trigger: self.sort_trigger.min(7),
            key: self.sort_key.min(7),
            tie: self.sort_tie.min(7),
            edge: edges.then(|| {
                let s = (self.sort_edge / 100.0).clamp(0.0, 1.0);
                0.002 + 0.25 * (1.0 - s) * (1.0 - s)
            }),
            lower: lower.min(upper),
            upper: upper.max(lower),
            shortest: self.sort_shortest.max(0) as u32,
            longest: if self.sort_cap {
                self.sort_longest.max(1) as u32
            } else {
                u32::MAX
            },
            falling: self.sort_order == 1,
            show: self.sort_show.min(SHOW_MASK),
            turn,
            progress: (self.sort_progress / 100.0).clamp(0.0, 1.0) * amount,
        }
    }

    fn sets(self) -> [SetRows; 3] {
        [
            SetRows {
                on: self.s1_on,
                kind: self.s1_kind,
                count: self.s1_count,
                seed: self.s1_seed,
                size: self.s1_size,
                vary: self.s1_vary,
                line: self.s1_line,
                gap: self.s1_gap,
                gap_vary: self.s1_gap_vary,
                dashes: self.s1_dashes,
                extra: self.s1_extra,
                colour: self.s1_colour,
                opacity: self.s1_opacity,
                blend: self.s1_blend,
            },
            SetRows {
                on: self.s2_on,
                kind: self.s2_kind,
                count: self.s2_count,
                seed: self.s2_seed,
                size: self.s2_size,
                vary: self.s2_vary,
                line: self.s2_line,
                gap: self.s2_gap,
                gap_vary: self.s2_gap_vary,
                dashes: self.s2_dashes,
                extra: self.s2_extra,
                colour: self.s2_colour,
                opacity: self.s2_opacity,
                blend: self.s2_blend,
            },
            SetRows {
                on: self.s3_on,
                kind: self.s3_kind,
                count: self.s3_count,
                seed: self.s3_seed,
                size: self.s3_size,
                vary: self.s3_vary,
                line: self.s3_line,
                gap: self.s3_gap,
                gap_vary: self.s3_gap_vary,
                dashes: self.s3_dashes,
                extra: self.s3_extra,
                colour: self.s3_colour,
                opacity: self.s3_opacity,
                blend: self.s3_blend,
            },
        ]
    }

    fn blurred(self, w: u32, h: u32, step: i32, a: f32) -> Option<BlurPlan> {
        let n = scaled(self.blur_count.clamp(0, 10_000), a);
        let k = key(self.seed, self.blur_seed, STAGE_BLUR);
        let (wf, hf) = (w as f32, h as f32);
        let rects: Vec<[i32; 4]> = (0..n)
            .map(|i| {
                let r = |s: u32| pick(k, s, i, step);
                let bw = self.blur_width.max(0.0) + r(S_W) * self.blur_width_vary.max(0.0);
                let bh = self.blur_height.max(0.0) + r(S_H) * self.blur_height_vary.max(0.0);
                let (cx, cy) = (r(S_X) * wf, r(S_Y) * hf);
                let c = |v: f32| v.round().clamp(-1e6, 1e6) as i32;
                [
                    c(cx - bw * 0.5),
                    c(cy - bh * 0.5),
                    c(cx + bw * 0.5),
                    c(cy + bh * 0.5),
                ]
            })
            .filter(|r| r[2] > r[0] && r[3] > r[1])
            .collect();
        // What the rectangles cover on the picture, and the blur's reach round it.
        let mut cover = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for r in &rects {
            cover = [
                cover[0].min(r[0]),
                cover[1].min(r[1]),
                cover[2].max(r[2]),
                cover[3].max(r[3]),
            ];
        }
        let (wi, hi) = (w as i32, h as i32);
        let cover = [
            cover[0].max(0),
            cover[1].max(0),
            cover[2].min(wi),
            cover[3].min(hi),
        ];
        if cover[2] <= cover[0] || cover[3] <= cover[1] {
            return None;
        }
        let size = self.blur_size.max(0.0) * a;
        let reach = size.ceil() as i32 + 1;
        let area = [
            (cover[0] - reach).max(0) as u32,
            (cover[1] - reach).max(0) as u32,
            (cover[2] + reach).min(wi) as u32,
            (cover[3] + reach).min(hi) as u32,
        ];
        Some(BlurPlan { size, rects, area })
    }

    fn warp(self, h: u32, step: i32, time: f32, a: f32) -> Vec<i32> {
        let k = key(self.seed, self.warp_seed, STAGE_WARP);
        let hf = h as f32;
        let travel = self.warp_phase + self.warp_speed * time;
        let distance = self.warp_distance.max(0.0) * a;
        (0..h)
            .map(|y| {
                let t = (y as f32 + 0.5) / hf * self.warp_waves.max(0.0) + travel;
                (value3(k, 0, t, 0.5, step as f32, 0) * distance)
                    .round()
                    .clamp(-1e6, 1e6) as i32
            })
            .collect()
    }
}

/// `n` things at strength `a`: the first share of them, rounded.
fn scaled(n: i32, a: f32) -> usize {
    (n.max(0) as f32 * a.clamp(0.0, 1.0)).round() as usize
}

/// The shapes of the sets that are on, and their tiles.
fn shape_plan(
    seed: u32,
    sets: &[SetRows; 3],
    w: u32,
    h: u32,
    step: i32,
    a: f32,
) -> Option<ShapePlan> {
    let (wf, hf) = (w as f32, h as f32);
    let mut layers = Vec::new();
    for (n, r) in sets.iter().enumerate() {
        if !r.on || r.count <= 0 || r.opacity <= 0.0 {
            continue;
        }
        if r.kind == CENTRE_LINE {
            let width = px_whole(r.size);
            let height = px_whole(r.line);
            if width > 0 && height > 0 {
                let x = w as i32 / 2 - width / 2;
                let y = h as i32 / 2 - height / 2;
                layers.push(ShapeLayer {
                    colour: paint(r.colour, r.opacity * a),
                    blend: Pixfrantu::blend(r.blend),
                    shapes: vec![[DASH, x, y, x + width, y + height, width, width, 0]],
                });
            }
            continue;
        }
        let k = key(seed, r.seed, STAGE_SHAPES + 16 * n as i32);
        let kind = (r.kind as i32).clamp(RING, DASH);
        let line = px_whole(r.line).max(1);
        let count = scaled(r.count.min(10_000), a);
        if count == 0 {
            continue;
        }
        let shapes = (0..count)
            .map(|i| {
                let p = |s: u32| pick(k, s, i, step);
                let x = (p(S_X) * wf) as i32;
                let y = (p(S_Y) * hf) as i32;
                let size = px_whole(r.size + p(S_SIZE) * r.vary.max(0.0));
                let half = size / 2;
                if kind == DASH {
                    let dash = size.max(1);
                    let gap = px_whole(r.gap + p(S_GAP) * r.gap_vary.max(0.0));
                    let count = r.dashes.max(1)
                        + (p(S_COUNT) * (r.extra.max(0) as f32 + 1.0)).floor() as i32;
                    let period = dash + gap;
                    let len = (i64::from(period) * i64::from(count) - i64::from(gap))
                        .clamp(1, i64::from(SHAPE_LIMIT) * 4) as i32;
                    let (l, t) = (x - len / 2, y - line / 2);
                    return [DASH, l, t, l + len, t + line, period, dash, 0];
                }
                let inner = (half - line).max(0);
                match kind {
                    RING => [RING, x, y, half, inner, 0, 0, 0],
                    BOX => [BOX, x, y, half, inner, 0, 0, 0],
                    PLUS => [PLUS, x, y, half, line, 0, 0, 0],
                    CROSS => [CROSS, x, y, half, line, 0, 0, 0],
                    _ => [BOXED, x, y, half, inner, line, 0, 0],
                }
            })
            .collect();
        layers.push(ShapeLayer {
            colour: paint(r.colour, r.opacity),
            blend: Pixfrantu::blend(r.blend),
            shapes,
        });
    }
    if layers.is_empty() {
        return None;
    }
    Some(bin(layers, w, h))
}

/// The pixel rectangle `[l, t, r, b)` a shape can touch.
#[must_use]
pub fn reach(s: &[i32; 8]) -> [i32; 4] {
    match s[0] {
        DASH => [s[1], s[2], s[3], s[4]],
        _ => [s[1] - s[3], s[2] - s[3], s[1] + s[3] + 1, s[2] + s[3] + 1],
    }
}

/// Sorts each set's shapes into square tiles. The tiles start at
/// [`TILE_START`] pixels and double until the lists fit [`TILE_ENTRY_LIMIT`].
fn bin(layers: Vec<ShapeLayer>, w: u32, h: u32) -> ShapePlan {
    let mut tile = TILE_START;
    loop {
        let (tx, ty) = (w.div_ceil(tile), h.div_ceil(tile));
        let covered = |s: &[i32; 8]| {
            let r = reach(s);
            let t = tile as i32;
            let x0 = r[0].max(0) / t;
            let y0 = r[1].max(0) / t;
            let x1 = (r[2].min(w as i32) - 1).max(-1) / t;
            let y1 = (r[3].min(h as i32) - 1).max(-1) / t;
            if r[2] <= 0 || r[3] <= 0 || r[0] >= w as i32 || r[1] >= h as i32 {
                (0, 0, -1, -1)
            } else {
                (x0, y0, x1, y1)
            }
        };
        let total: usize = layers
            .iter()
            .flat_map(|l| l.shapes.iter())
            .map(|s| {
                let (x0, y0, x1, y1) = covered(s);
                ((x1 - x0 + 1).max(0) * (y1 - y0 + 1).max(0)) as usize
            })
            .sum();
        if total > TILE_ENTRY_LIMIT && tile < 65_536 {
            tile *= 2;
            continue;
        }
        let cells = (tx * ty) as usize;
        let mut spans = Vec::with_capacity(cells * layers.len());
        let mut entries = Vec::with_capacity(total);
        for l in &layers {
            let mut per: Vec<Vec<i32>> = vec![Vec::new(); cells];
            for (i, s) in l.shapes.iter().enumerate() {
                let (x0, y0, x1, y1) = covered(s);
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        per[(y as u32 * tx + x as u32) as usize].push(i as i32);
                    }
                }
            }
            for list in per {
                spans.push([entries.len() as i32, list.len() as i32]);
                entries.extend(list);
            }
        }
        return ShapePlan {
            layers,
            tile,
            tiles_x: tx,
            tiles_y: ty,
            spans,
            entries,
        };
    }
}

fn paint(c: [f32; 4], opacity: f32) -> [f32; 4] {
    let a = (opacity / 100.0).clamp(0.0, 1.0);
    [c[0] * a, c[1] * a, c[2] * a, a]
}

/// Whether a shape covers the pixel `(px, py)`.
#[must_use]
pub fn hit(s: &[i32; 8], px: i32, py: i32) -> bool {
    let [kind, x, y, a, b, c, d, _] = *s;
    if kind == DASH {
        return px >= x && px < a && py >= y && py < b && c > 0 && (px - x) % c < d;
    }
    let (ax, ay) = ((px - x).abs(), (py - y).abs());
    if ax > a || ay > a {
        return false;
    }
    let in_box = |r: i32| ax <= r && ay <= r;
    let on_cross = |t: i32| (ax - ay).abs() * 2 < t + 1;
    match kind {
        RING => {
            let d2 = ax * ax + ay * ay;
            d2 <= a * a && (b == 0 || d2 > b * b)
        }
        BOX => !in_box(b - 1) || b == 0,
        PLUS => ax * 2 < b + 1 || ay * 2 < b + 1,
        CROSS => on_cross(b),
        _ => !in_box(b - 1) || b == 0 || on_cross(c),
    }
}

// ------------------------------------------------------------------ the stages

fn half(v: f32) -> f32 {
    half::f16::from_f32(v).to_f32()
}

fn px(rgba: &[f32], w: u32, x: u32, y: u32) -> [f32; 4] {
    let i = ((y * w + x) * 4) as usize;
    [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
}

fn straight(c: [f32; 4]) -> [f32; 3] {
    if c[3] > 0.0 {
        [c[0] / c[3], c[1] / c[3], c[2] / c[3]]
    } else {
        [0.0; 3]
    }
}

/// `s` laid over `d` by blend mode `mode` (an index of [`BlendMode::ALL`]),
/// both premultiplied.
#[must_use]
pub fn composite(d: [f32; 4], s: [f32; 4], mode: u32) -> [f32; 4] {
    let sa = s[3].clamp(0.0, 1.0);
    if sa <= 0.0 {
        return d;
    }
    if mode == 0 {
        let k = 1.0 - sa;
        return [
            s[0] + d[0] * k,
            s[1] + d[1] * k,
            s[2] + d[2] * k,
            sa + d[3] * k,
        ];
    }
    let un = |c: [f32; 4], a: f32| {
        if a > 1e-6 {
            [c[0] / a, c[1] / a, c[2] / a, 1.0]
        } else {
            [0.0, 0.0, 0.0, 1.0]
        }
    };
    let b = cpu::blend_pixel(mode, un(d, d[3]), un(s, sa));
    let mut o = [0.0f32; 4];
    for c in 0..3 {
        o[c] = s[c] * (1.0 - d[3]) + d[c] * (1.0 - sa) + sa * d[3] * b[c];
    }
    o[3] = sa + d[3] - sa * d[3];
    o
}

/// One of the eight measures, from a pixel's straight colour and alpha.
#[must_use]
pub fn measure(which: u32, c: [f32; 3], a: f32) -> f32 {
    match which {
        0 => 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2],
        1 => (c[0] + c[1] + c[2]) / 3.0,
        2 => c[0].min(c[1]).min(c[2]),
        3 => c[0].max(c[1]).max(c[2]),
        4 => c[0],
        5 => c[1],
        6 => c[2],
        _ => a,
    }
}

fn cell_of(v: f32) -> u32 {
    (v.round() as u32).clamp(1, 1000)
}

/// How many steps go round circle line `k` (whose cells are `cell` pixels
/// deep): its length at the line's middle radius, rounded up, in whole numbers
/// so the card counts the same. 355/113 is π to seven figures.
#[must_use]
pub fn circle_steps(k: u32, cell: u32) -> u32 {
    let across = (2 * u64::from(k) + 1) * u64::from(cell);
    ((across * 355).div_ceil(113)).clamp(8, u64::from(INDEX)) as u32
}

impl SortPlan {
    /// How many pixels long line `k` is, along it.
    #[must_use]
    pub fn length_of(&self, k: u32) -> u32 {
        if self.path == PATH_CIRCLES {
            circle_steps(k, self.cell)
        } else {
            self.line_w
        }
    }

    /// How many cells line `k` has.
    #[must_use]
    pub fn cells_in(&self, k: u32) -> u32 {
        self.length_of(k).div_ceil(self.cell).min(INDEX)
    }

    /// Where each line's cells start in the line orders, and the total last.
    #[must_use]
    pub fn line_starts(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.cells_h as usize + 1);
        let mut at = 0u32;
        for k in 0..self.cells_h {
            out.push(at);
            at = at.saturating_add(self.cells_in(k));
        }
        out.push(at);
        out
    }

    /// The picture pixel a line-space pixel samples, or `None` off the picture.
    #[must_use]
    pub fn forward(&self, u: u32, v: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let (x, y) = if self.path == PATH_LINES {
            let du = u as f32 + 0.5 - self.line_w as f32 * 0.5;
            let dv = v as f32 + 0.5 - self.line_h as f32 * 0.5;
            (
                w as f32 * 0.5 + du * self.cos - dv * self.sin,
                h as f32 * 0.5 + du * self.sin + dv * self.cos,
            )
        } else {
            let (r, i) = if self.path == PATH_RAYS {
                (u, v)
            } else {
                (v, u)
            };
            let turn = if self.path == PATH_RAYS {
                self.turn
            } else {
                self.length_of(v / self.cell)
            };
            let a = std::f32::consts::TAU * (i as f32 + 0.5) / turn as f32;
            let r = r as f32 + 0.5;
            (self.centre[0] + r * a.cos(), self.centre[1] + r * a.sin())
        };
        let (x, y) = (x.floor(), y.floor());
        (x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32).then_some((x as u32, y as u32))
    }

    /// The line-space pixel a picture pixel falls in, or `None` outside it.
    #[must_use]
    pub fn inverse(&self, x: u32, y: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let (u, v) = if self.path == PATH_LINES {
            let dx = x as f32 + 0.5 - w as f32 * 0.5;
            let dy = y as f32 + 0.5 - h as f32 * 0.5;
            (
                (self.line_w as f32 * 0.5 + dx * self.cos + dy * self.sin).floor(),
                (self.line_h as f32 * 0.5 - dx * self.sin + dy * self.cos).floor(),
            )
        } else {
            let dx = x as f32 + 0.5 - self.centre[0];
            let dy = y as f32 + 0.5 - self.centre[1];
            let mut a = dy.atan2(dx);
            if a < 0.0 {
                a += std::f32::consts::TAU;
            }
            let r = dx.hypot(dy).floor();
            let turn = if self.path == PATH_RAYS {
                self.turn
            } else if r < self.line_h as f32 {
                self.length_of(r as u32 / self.cell)
            } else {
                return None;
            };
            let i = (a / std::f32::consts::TAU * turn as f32)
                .floor()
                .min(turn as f32 - 1.0);
            if self.path == PATH_RAYS {
                (r, i)
            } else {
                (i, r)
            }
        };
        if u < 0.0 || v < 0.0 || v >= self.line_h as f32 {
            return None;
        }
        let (u, v) = (u as u32, v as u32);
        (u < self.length_of(v / self.cell)).then_some((u, v))
    }

    /// The picture pixel cell `i` of line `k` samples: its middle.
    #[must_use]
    pub fn cell_pixel(&self, i: u32, k: u32, w: u32, h: u32) -> Option<(u32, u32)> {
        let half = self.cell / 2;
        self.forward(i * self.cell + half, k * self.cell + half, w, h)
    }
}

/// What the sort reads, a pixel at a time: the value runs follow (or the edge
/// strength), the sort key, the tie key and the alpha — at half precision, as
/// the card keeps them.
#[must_use]
pub fn measures(rgba: &[f32], w: u32, h: u32, p: &SortPlan) -> Vec<[f32; 4]> {
    let at = |x: u32, y: u32| {
        let c = px(rgba, w, x, y);
        (straight(c), c[3])
    };
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (s, a) = at(x, y);
            let follow = match p.edge {
                None => measure(p.trigger, s, a),
                Some(_) => {
                    // How far the pixel stands out from its eight neighbours.
                    let mine = measure(0, s, a);
                    let mut ring = 0.0f32;
                    for (ox, oy) in [
                        (-1, -1),
                        (0, -1),
                        (1, -1),
                        (-1, 0),
                        (1, 0),
                        (-1, 1),
                        (0, 1),
                        (1, 1),
                    ] {
                        let nx = (x as i32 + ox).clamp(0, w as i32 - 1) as u32;
                        let ny = (y as i32 + oy).clamp(0, h as i32 - 1) as u32;
                        let (ns, na) = at(nx, ny);
                        ring += measure(0, ns, na);
                    }
                    (mine - ring * 0.125).abs()
                }
            };
            out.push([
                half(follow),
                half(measure(p.key, s, a)),
                half(measure(p.tie, s, a)),
                half(a),
            ]);
        }
    }
    out
}

fn sample(m: &[[f32; 4]], w: u32, h: u32, p: &SortPlan, i: u32, k: u32) -> [f32; 4] {
    match p.cell_pixel(i, k, w, h) {
        Some((x, y)) => m[(y * w + x) as usize],
        None => [0.0; 4],
    }
}

/// Whether a cell belongs in a run.
#[must_use]
pub fn joins(s: [f32; 4], p: &SortPlan) -> bool {
    if s[3] <= 0.0 {
        return false;
    }
    match p.edge {
        Some(level) => s[0] < level,
        None => s[0] >= p.lower && s[0] <= p.upper,
    }
}

/// Whether cell `a` (keys `ka`) comes before cell `b` in a sorted run.
#[must_use]
pub fn before(ka: [f32; 2], a: u32, kb: [f32; 2], b: u32, falling: bool) -> bool {
    let (x, y) = if falling { (kb, ka) } else { (ka, kb) };
    if x[0] != y[0] {
        return x[0] < y[0];
    }
    if x[1] != y[1] {
        return x[1] < y[1];
    }
    a < b
}

/// The order of the cells along every line: each entry is the cell whose
/// pixel lands there, with [`IN_RUN`] set inside a run.
#[must_use]
pub fn line_orders(m: &[[f32; 4]], w: u32, h: u32, p: &SortPlan) -> Vec<u32> {
    let starts = p.line_starts();
    let mut order = vec![0u32; starts[p.cells_h as usize] as usize];
    for k in 0..p.cells_h {
        let line = &mut order[starts[k as usize] as usize..starts[k as usize + 1] as usize];
        sort_line(line, k, m, w, h, p);
    }
    order
}

fn sort_line(line: &mut [u32], k: u32, m: &[[f32; 4]], w: u32, h: u32, p: &SortPlan) {
    let n = p.cells_in(k);
    let mut i = 0;
    while i < n {
        if !joins(sample(m, w, h, p, i, k), p) {
            line[i as usize] = i;
            i += 1;
            continue;
        }
        // A run: at least Shortest run cells, on while the cells join, never
        // past Longest run.
        let first = i;
        i += 1;
        while i < n && i - first < p.longest {
            if i - first >= p.shortest && !joins(sample(m, w, h, p, i, k), p) {
                break;
            }
            i += 1;
        }
        let run = &mut line[first as usize..i as usize];
        for (j, e) in run.iter_mut().enumerate() {
            *e = first + j as u32;
        }
        let keys = |e: u32| {
            let s = sample(m, w, h, p, e, k);
            [s[1], s[2]]
        };
        run.sort_by(|&a, &b| {
            if a == b {
                std::cmp::Ordering::Equal
            } else if before(keys(a), a, keys(b), b, p.falling) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            }
        });
        for e in run.iter_mut() {
            *e |= IN_RUN;
        }
    }
}

fn round_all(rgba: &mut [f32]) {
    for v in rgba.iter_mut() {
        *v = half(*v);
    }
}

fn put(rgba: &mut [f32], i: usize, c: [f32; 4]) {
    rgba[i * 4..i * 4 + 4].copy_from_slice(&c);
}

/// Block shift: each block's pixels copied to where it moves, the later block
/// on top, laid over the picture.
pub fn shift_blocks(rgba: &mut [f32], w: u32, h: u32, blocks: &[Block], blend: u32) {
    let src = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let s = moved_pixel(&src, w, h, blocks, x as i32, y as i32);
            put(rgba, i, composite(px(&src, w, x, y), s, blend));
        }
    }
}

/// What lands on `(x, y)`: the last block whose moved rectangle covers it.
#[must_use]
pub fn moved_pixel(src: &[f32], w: u32, h: u32, blocks: &[Block], x: i32, y: i32) -> [f32; 4] {
    for b in blocks.iter().rev() {
        let (sx, sy) = (x - b.dx, y - b.dy);
        let inside = sx >= b.x && sx < b.x + b.w && sy >= b.y && sy < b.y + b.h;
        if inside && sx >= 0 && sy >= 0 && sx < w as i32 && sy < h as i32 {
            return px(src, w, sx as u32, sy as u32);
        }
    }
    [0.0; 4]
}

fn grey(v: f32) -> [f32; 4] {
    [v, v, v, 1.0]
}

/// The cell a place shows when the cell sorted there has gone `progress` of
/// the way from `here`: its whole way at 1.
#[must_use]
pub fn on_the_way(sorted: u32, here: u32, progress: f32) -> u32 {
    if progress >= 1.0 {
        return sorted;
    }
    let d = sorted as f32 - here as f32;
    (here as i64 + (d * progress + 0.5).floor() as i64).max(0) as u32
}

/// Pixel sort.
pub fn sort_pixels(rgba: &mut [f32], w: u32, h: u32, p: &SortPlan) {
    let src = rgba.to_vec();
    let m = measures(&src, w, h, p);
    let order = line_orders(&m, w, h, p);
    let starts = p.line_starts();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let here = px(&src, w, x, y);
            let mut moved = here;
            let mut moved_map = m[i][0];
            let mut run = false;
            if let Some((u, v)) = p.inverse(x, y, w, h) {
                let (ci, k) = (u / p.cell, v / p.cell);
                if k < p.cells_h && ci < p.cells_in(k) {
                    let e = order[(starts[k as usize] + ci) as usize];
                    if e & IN_RUN != 0 {
                        run = true;
                        if let Some((sx, sy)) =
                            p.cell_pixel(on_the_way(e & INDEX, ci, p.progress), k, w, h)
                        {
                            moved = px(&src, w, sx, sy);
                            moved_map = m[(sy * w + sx) as usize][0];
                        }
                    }
                }
            }
            let out = match p.show {
                SHOW_RESULT => moved,
                SHOW_RUNS => {
                    if run {
                        moved
                    } else {
                        [0.0; 4]
                    }
                }
                SHOW_MAP => grey(m[i][0]),
                SHOW_SORTED_MAP => grey(moved_map),
                _ => grey(if run { 1.0 } else { 0.0 }),
            };
            put(rgba, i, out);
        }
    }
}

/// What set `l` holds at `(x, y)`: its colour where one of its shapes in the
/// pixel's tile covers it.
#[must_use]
pub fn shape_pixel(plan: &ShapePlan, l: usize, x: i32, y: i32) -> [f32; 4] {
    let t = plan.tile as i32;
    let cell = (y / t) as u32 * plan.tiles_x + (x / t) as u32;
    let cells = (plan.tiles_x * plan.tiles_y) as usize;
    let [first, count] = plan.spans[l * cells + cell as usize];
    let layer = &plan.layers[l];
    let any = plan.entries[first as usize..(first + count) as usize]
        .iter()
        .any(|&s| hit(&layer.shapes[s as usize], x, y));
    if any {
        layer.colour
    } else {
        [0.0; 4]
    }
}

pub fn draw_shapes(rgba: &mut [f32], w: u32, h: u32, plan: &ShapePlan) {
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut c = px(rgba, w, x, y);
            for (l, layer) in plan.layers.iter().enumerate() {
                c = composite(c, shape_pixel(plan, l, x as i32, y as i32), layer.blend);
            }
            put(rgba, i, c);
        }
    }
}

/// Block blur: the picture blurred over `area` only, kept inside the
/// rectangles. `area` reaches past the rectangles by the blur's own reach, so
/// every pixel kept is the one a whole-frame blur would give.
pub fn blur_blocks(rgba: &mut [f32], w: u32, b: &BlurPlan) {
    let [l, t, r, bt] = b.area;
    let (aw, ah) = (r - l, bt - t);
    let mut soft = Vec::with_capacity((aw * ah * 4) as usize);
    for y in t..bt {
        let row = ((y * w + l) * 4) as usize;
        soft.extend_from_slice(&rgba[row..row + (aw * 4) as usize]);
    }
    cpu::blur_gaussian(&mut soft, aw, ah, b.size, 1, 1.0);
    round_all(&mut soft);
    for y in t..bt {
        for x in l..r {
            let (xi, yi) = (x as i32, y as i32);
            if b.rects
                .iter()
                .any(|q| xi >= q[0] && xi < q[2] && yi >= q[1] && yi < q[3])
            {
                let i = (y * w + x) as usize;
                let j = ((y - t) * aw + (x - l)) as usize;
                rgba[i * 4..i * 4 + 4].copy_from_slice(&soft[j * 4..j * 4 + 4]);
            }
        }
    }
}

/// Compression: each damaged block of `j.size` pixels flattened to the plane
/// that fits it best (its mean and its slope across and down), its colours
/// fallen to `j.levels` steps, keeping `j.detail` of what was there. The sums
/// are added up as the card's 8 × 8 workgroup adds them — each thread its own
/// pixels, then halved down — so both land on the same numbers.
pub fn compress_blocks(rgba: &mut [f32], w: u32, h: u32, j: &JpegPlan) {
    let s = j.size;
    for by in 0..h.div_ceil(s) {
        for bx in 0..w.div_ceil(s) {
            if !damaged(j, bx, by) {
                continue;
            }
            let (x0, y0) = (bx * s, by * s);
            let (x1, y1) = ((x0 + s).min(w), (y0 + s).min(h));
            let (cx, cy) = ((x0 + x1 - 1) as f32 * 0.5, (y0 + y1 - 1) as f32 * 0.5);
            let n = (JPEG_THREADS * JPEG_THREADS) as usize;
            let mut acc = vec![[[0.0f32; 4]; 4]; n];
            for ty in 0..JPEG_THREADS {
                for tx in 0..JPEG_THREADS {
                    let a = &mut acc[(ty * JPEG_THREADS + tx) as usize];
                    let mut y = y0 + ty;
                    while y < y1 {
                        let mut x = x0 + tx;
                        while x < x1 {
                            let c = px(rgba, w, x, y);
                            let (dx, dy) = (x as f32 - cx, y as f32 - cy);
                            for k in 0..4 {
                                a[0][k] += c[k];
                                a[1][k] += c[k] * dx;
                                a[2][k] += c[k] * dy;
                            }
                            a[3][0] += 1.0;
                            a[3][1] += dx * dx;
                            a[3][2] += dy * dy;
                            x += JPEG_THREADS;
                        }
                        y += JPEG_THREADS;
                    }
                }
            }
            let mut stride = n / 2;
            while stride > 0 {
                for i in 0..stride {
                    let o = acc[i + stride];
                    for (q, oq) in acc[i].iter_mut().zip(o) {
                        for k in 0..4 {
                            q[k] += oq[k];
                        }
                    }
                }
                stride /= 2;
            }
            let [sum, sx, sy, q] = acc[0];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) as usize;
                    let c = px(rgba, w, x, y);
                    let o = flattened(c, sum, sx, sy, q, x as f32 - cx, y as f32 - cy, j);
                    put(rgba, i, o);
                }
            }
        }
    }
}

/// Whether compression block `(bx, by)` is damaged.
#[must_use]
pub fn damaged(j: &JpegPlan, bx: u32, by: u32) -> bool {
    hash01(j.key, S_DAMAGE, bx as i32, by as i32, j.step) < j.damaged
}

/// A damaged block's pixel: the plane through the block's sums at `(dx, dy)`
/// from its middle, its straight colour fallen to the levels, then `detail`
/// of the pixel `c` that was there.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn flattened(
    c: [f32; 4],
    sum: [f32; 4],
    sx: [f32; 4],
    sy: [f32; 4],
    q: [f32; 4],
    dx: f32,
    dy: f32,
    j: &JpegPlan,
) -> [f32; 4] {
    let n = q[0].max(1.0);
    let gx = if q[1] > 0.0 { 1.0 / q[1] } else { 0.0 };
    let gy = if q[2] > 0.0 { 1.0 / q[2] } else { 0.0 };
    let mut plane = [0.0f32; 4];
    for k in 0..4 {
        plane[k] = sum[k] / n + sx[k] * gx * dx + sy[k] * gy * dy;
    }
    let a = plane[3].clamp(0.0, 1.0);
    let steps = (j.levels - 1) as f32;
    let mut o = [0.0, 0.0, 0.0, a];
    if a > 0.0 {
        for k in 0..3 {
            let v = (plane[k] / a).clamp(0.0, 1.0);
            o[k] = (v * steps + 0.5).floor() / steps * a;
        }
    }
    for k in 0..4 {
        o[k] += (c[k] - o[k]) * j.detail;
    }
    o
}

/// The grain at a pixel, about −1..1: layers of Lumit's gradient noise, each
/// twice as fine and Roughness as strong as the last.
#[must_use]
pub fn grain_at(g: &GrainPlan, x: u32, y: u32) -> f32 {
    let (mut f, mut a) = (g.scale, 1.0f32);
    let (mut sum, mut total) = (0.0f32, 0.0f32);
    for o in 0..g.layers {
        let n = perlin3(
            g.seed,
            o,
            (x as f32 + 0.5) * f,
            (y as f32 + 0.5) * f,
            g.depth,
            0,
        );
        sum += n * a;
        total += a;
        f *= 2.0;
        a *= g.roughness;
    }
    if total > 0.0 {
        sum / total
    } else {
        0.0
    }
}

pub fn add_grain(rgba: &mut [f32], w: u32, h: u32, g: &GrainPlan) {
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let c = px(rgba, w, x, y);
            if c[3] <= 0.0 {
                continue;
            }
            let s = straight(c);
            let n = grain_at(g, x, y);
            let o = [
                (s[0] + n * g.colour[0]) * c[3],
                (s[1] + n * g.colour[1]) * c[3],
                (s[2] + n * g.colour[2]) * c[3],
                c[3],
            ];
            put(rgba, i, o);
        }
    }
}

pub fn warp_lines(rgba: &mut [f32], w: u32, h: u32, off: &[i32]) {
    let src = rgba.to_vec();
    for y in 0..h {
        let o = off.get(y as usize).copied().unwrap_or(0);
        for x in 0..w {
            let sx = i64::from(x) - i64::from(o);
            let c = if sx >= 0 && sx < i64::from(w) {
                px(&src, w, sx as u32, y)
            } else {
                [0.0; 4]
            };
            put(rgba, (y * w + x) as usize, c);
        }
    }
}

pub fn split_channels(rgba: &mut [f32], w: u32, h: u32, chans: &[Channel; 3]) {
    let src = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let a = src[i * 4 + 3];
            let mut o = [0.0f32, 0.0, 0.0, a];
            for (c, ch) in chans.iter().enumerate() {
                let mut sx = i64::from(x);
                let mut sy = i64::from(y);
                if ch.mirror_x {
                    sx = i64::from(w) - 1 - sx;
                }
                if ch.mirror_y {
                    sy = i64::from(h) - 1 - sy;
                }
                sx += i64::from(ch.dx);
                sy += i64::from(ch.dy);
                let on = sx >= 0 && sy >= 0 && sx < i64::from(w) && sy < i64::from(h);
                let mut v = if on && !ch.hide {
                    straight(px(&src, w, sx as u32, sy as u32))[c]
                } else {
                    0.0
                };
                if ch.invert {
                    v = 1.0 - v;
                }
                o[c] = v * a;
            }
            put(rgba, i, o);
        }
    }
}

/// A stage run over `rgba`, then `keep` of the picture it was handed laid
/// back over its result (Mix below 100%).
fn mixed(rgba: &mut [f32], keep: f32, stage: impl FnOnce(&mut [f32])) {
    if keep <= 0.0 {
        stage(rgba);
        return;
    }
    let before = rgba.to_vec();
    stage(rgba);
    for (o, b) in rgba.iter_mut().zip(before) {
        *o += (b - *o) * keep;
    }
}

/// The whole effect on the CPU, stage by stage, each stage's result kept at
/// the half precision the card keeps it.
pub fn pixfrantu(rgba: &mut [f32], w: u32, h: u32, plan: &Plan) {
    if plan.is_identity() || w == 0 || h == 0 {
        return;
    }
    if let Some((blocks, blend)) = &plan.blocks {
        mixed(rgba, plan.keep.shift, |rgba| {
            shift_blocks(rgba, w, h, blocks, *blend)
        });
        round_all(rgba);
    }
    if let Some(p) = &plan.sort {
        mixed(rgba, plan.keep.sort, |rgba| sort_pixels(rgba, w, h, p));
        round_all(rgba);
    }
    if let Some(s) = &plan.shapes {
        draw_shapes(rgba, w, h, s);
        round_all(rgba);
    }
    if let Some(b) = &plan.blur {
        mixed(rgba, plan.keep.blur, |rgba| blur_blocks(rgba, w, b));
        round_all(rgba);
    }
    if let Some(j) = &plan.jpeg {
        mixed(rgba, plan.keep.jpeg, |rgba| compress_blocks(rgba, w, h, j));
        round_all(rgba);
    }
    if let Some(g) = &plan.grain {
        add_grain(rgba, w, h, g);
        round_all(rgba);
    }
    if let Some(off) = &plan.warp {
        mixed(rgba, plan.keep.warp, |rgba| warp_lines(rgba, w, h, off));
        round_all(rgba);
    }
    if let Some(chans) = &plan.split {
        mixed(rgba, plan.keep.split, |rgba| {
            split_channels(rgba, w, h, chans)
        });
        round_all(rgba);
    }
}

/// Whether the picture changes with time while every row holds still: with
/// Change by itself on, or a line warp that travels.
#[must_use]
pub fn moves_with_time(inst: &EffectInstance) -> bool {
    let on = |id: &str| matches!(inst.param(id), Some(EffectValue::Bool(true)));
    let travels = match inst.param("warp_speed") {
        Some(EffectValue::Float(p)) => p.is_animated() || p.value_at(0.0) != 0.0,
        _ => false,
    };
    on("time_on") || (on("warp_on") && travels)
}

pub struct PixfrantuDef;

impl EffectDef for PixfrantuDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Pixfrantu as EffectMetadata>::SCHEMA
    }

    fn hides_disabled_rows(&self, _inst: &EffectInstance) -> bool {
        true
    }

    fn presets(&self) -> &'static [crate::fx::presets::EffectPreset] {
        looks::LOOKS
    }

    fn moves_with_time(&self, inst: &EffectInstance) -> bool {
        moves_with_time(inst)
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        if !moves_with_time(cx.inst) {
            return;
        }
        let fl = |id: &str, or: f64| {
            cx.inst
                .float_at_with_context(id, cx.lt, cx.context.clone())
                .unwrap_or(or)
        };
        let rate = fl("time_rate", 8.0).max(0.0);
        // Whole steps, counted in f64 so a long layer never slips one.
        let step = (cx.lt * rate).floor().clamp(-1e9, 1e9);
        push(Pixfrantu::DERIVED_STEP, Value::Float(step as f32));
        push(Pixfrantu::DERIVED_TIME, Value::Float(cx.lt as f32));
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let plan = Pixfrantu::read(p).plan(w, h, Pixfrantu::moment(p));
        pixfrantu(rgba, w, h, &plan);
    }
}

mod looks;
pub use looks::{LOOKS, LOOK_NAMES};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

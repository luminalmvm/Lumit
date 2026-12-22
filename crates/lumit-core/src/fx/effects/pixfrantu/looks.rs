//! Pixfrantu's ready-made looks, picked from its Preset row or its menu.
//! Each sets the rows it needs, its keys laid from the playhead, and names
//! itself in the Preset row; every other row goes back to its default.

use super::BURSTS;
use crate::fx::presets::{
    key, EffectPreset,
    PresetValue::{Bool, Choice, Colour, Curve, Float, Keys},
    Side::{Ease as E, Hold as H, Linear as L},
};

mod additional;
mod first;
mod second;
mod third;

pub const LOOKS: &[EffectPreset] = &[
    EffectPreset {
        name: "Standard",
        scope: None,
        values: &[("preset", Choice(0))],
    },
    first::BAD_SECTOR,
    first::BLACK_FRAME,
    first::COLD_START,
    first::CRUSHED_BITS,
    first::DATA_ROT,
    first::ECHO_SPLIT,
    first::FEEDBACK,
    first::FLICKER,
    first::FROST_SCAN,
    first::GHOST_LINE,
    first::GLASS_BREAK,
    first::INK_BLEED,
    first::LOST_PACKET,
    second::MELTDOWN,
    second::MIRROR_CRASH,
    second::NEON_TEAR,
    second::NIGHT_SHIFT,
    second::OVERDRIVE,
    second::PHASE_DRIFT,
    second::PIXEL_STORM,
    second::SCAN_BURN,
    second::SHARD_RAIN,
    second::SIGNAL_DROP,
    second::SPIN_SORT,
    second::STATIC_WAVE,
    second::TORN_TAPE,
    EffectPreset {
        name: "Hit",
        scope: None,
        values: &[
            ("preset", Choice(27)),
            ("amount", Keys(&[(0.0, 0.0), (0.08, 100.0), (0.4, 0.0)])),
        ],
    },
    EffectPreset {
        name: "VHS",
        scope: None,
        values: &[
            ("preset", Choice(28)),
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
    },
    EffectPreset {
        name: "Pixel melt",
        scope: None,
        values: &[
            ("preset", Choice(29)),
            ("shift_on", Bool(false)),
            ("sort_on", Bool(true)),
            ("sort_angle", Float(90.0)),
            ("sort_lower", Float(30.0)),
            ("sort_upper", Float(90.0)),
            ("sort_progress", Keys(&[(0.0, 0.0), (2.0, 100.0)])),
        ],
    },
    EffectPreset {
        name: "Broken signal",
        scope: None,
        values: &[
            ("preset", Choice(30)),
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
    },
    EffectPreset {
        name: "Data error",
        scope: None,
        values: &[
            ("preset", Choice(31)),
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
    },
    third::XELOV,
    additional::SINGULARITY,
    additional::EVENT_HORIZON,
    additional::CYBERPUNK,
    additional::CRT_SHUTDOWN,
    additional::BARCODE,
    additional::GHOST_TRANSMISSION,
    additional::WHITEOUT,
];

pub const LOOK_NAMES: &[&str] = &{
    let mut names = [""; LOOKS.len()];
    let mut i = 0;
    while i < LOOKS.len() {
        names[i] = LOOKS[i].name;
        i += 1;
    }
    names
};

use crate::fx::{
    params::{ParamId, Params, Value},
    presets::EffectPreset,
    registry::{EffectDef, EffectMetadata, ResolveCx},
    schema::EffectSchema,
};
use crate::model::{EffectInstance, EffectValue};
use lumit_fx_macros::Effect;

use self::plan::Moment;
use self::rows::{
    BLEND_NAMES, DIRECTION_OPTIONS, ENABLED_WHEN, FINDER_OPTIONS, GROUPS, KIND_OPTIONS,
    MEASURE_OPTIONS, ORDER_OPTIONS, PATH_OPTIONS, PULSE_OPTIONS, RHYTHM_OPTIONS, SHOW_OPTIONS,
};

pub mod plan;
mod presets;
pub mod rows;
pub mod sort;
pub mod stages;
pub mod tiles;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "tv_signal",
    label = "TV signal",
    version = 1,
    category = Distortion,
    cost = Heavy,
    roi = FullFrame,
    groups = GROUPS,
    enabled_when = ENABLED_WHEN,
)]
pub struct TvSignal {
    #[seed(label = "Seed")]
    pub seed: u32,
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
    #[choice(label = "Blend", options = *BLEND_NAMES, default = 0)]
    pub shift_blend: u32,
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

impl TvSignal {
    pub const DERIVED_STEP: ParamId = ParamId::new("derived.step");
    pub const DERIVED_TIME: ParamId = ParamId::new("derived.time");

    #[must_use]
    pub fn plan_of(p: Params<'_>, w: u32, h: u32) -> plan::Plan {
        let frame = crate::fx::schema::frame_rect(p)
            .map_or([0, 0, w as i32, h as i32], |r| r.map(|v| v.round() as i32));
        let mut tv = Self::read(p);
        tv.warp_speed = crate::fx::drivers::pace::pace(p, tv.warp_speed);
        tv.plan_in(w, h, frame, Self::moment(p))
    }

    #[must_use]
    pub fn moment(p: Params<'_>) -> Moment {
        Moment {
            step: p.float(Self::DERIVED_STEP, 0.0) as i32,
            time: p.float(Self::DERIVED_TIME, 0.0),
        }
    }
}

fn moves_with_time(inst: &EffectInstance) -> bool {
    let on = |id: &str| matches!(inst.param(id), Some(EffectValue::Bool(true)));
    let travels = match inst.param("warp_speed") {
        Some(EffectValue::Float(p)) => p.is_animated() || p.value_at(0.0) != 0.0,
        _ => false,
    };
    on("time_on") || (on("warp_on") && travels)
}

pub struct TvSignalDef;

impl EffectDef for TvSignalDef {
    fn schema(&self) -> &'static EffectSchema {
        &<TvSignal as EffectMetadata>::SCHEMA
    }

    fn hides_disabled_rows(&self, _inst: &EffectInstance) -> bool {
        true
    }

    fn presets(&self) -> &'static [EffectPreset] {
        presets::PRESETS
    }

    fn moves_with_time(&self, inst: &EffectInstance) -> bool {
        moves_with_time(inst)
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        if !moves_with_time(cx.inst) {
            return;
        }
        let rate = (cx.inst)
            .mean_rate("time_rate", (0.0, cx.lt), cx.context.clone())
            .unwrap_or(8.0)
            .max(0.0);
        let step = crate::time::ticks(cx.lt, rate).clamp(-1e9, 1e9);
        push(TvSignal::DERIVED_STEP, Value::Float(step as f32));
        push(TvSignal::DERIVED_TIME, Value::Float(cx.lt as f32));
        crate::fx::drivers::pace::push_pace(cx, "warp_speed", push);
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let plan = TvSignal::plan_of(p, w, h);
        stages::run(rgba, w, h, &plan);
    }
}

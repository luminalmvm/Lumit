use super::effects::curves::Curves;
use super::effects::glow::Glow;
use super::params::{ParamId, ResolvedFx, ResolvedStack, Unit, Value};
use super::registry::EffectMetadata;

const SPARE: f32 = 1.5;

pub const LOCAL: [&str; 47] = [
    "black_and_white",
    "blur",
    "brightness",
    "broadcast_safe",
    "cdl",
    "channel_blur",
    "colour_balance",
    "colour_warper",
    "contrast",
    "curves",
    "directional_blur",
    "drop_shadow",
    "emboss",
    "exposure",
    "fill",
    "find_edges",
    "flash",
    "flicker",
    "gamma",
    "glow",
    "hue_saturation",
    "hue_shift",
    "invert",
    "levels",
    "matte_key",
    "median",
    "minimax",
    "photo_filter",
    "posterize",
    "rgb_split",
    "saturation",
    "shadow_highlight",
    "sharpen",
    "sharpen_simple",
    "srgb_curve",
    "style_colour_overlay",
    "style_drop_shadow",
    "style_inner_glow",
    "style_inner_shadow",
    "style_outer_glow",
    "style_satin",
    "style_stroke",
    "temperature",
    "threshold",
    "tint",
    "tritone",
    "vibrancy",
];

#[must_use]
pub fn fills_empty(op: &ResolvedFx<'_>) -> bool {
    match op.def.schema().match_name {
        "matte_key" => true,
        "curves" => Curves::read(op.params).packed().t[4][0] > 0.0,
        _ => false,
    }
}

pub const KEEP_SOLID: [&str; 31] = [
    "add_grain",
    "black_and_white",
    "brightness",
    "cdl",
    "chromatic_aberration",
    "colour_balance",
    "contrast",
    "exposure",
    "flash",
    "gamma",
    "glow",
    "hue_saturation",
    "hue_shift",
    "invert",
    "levels",
    "lut",
    "noise",
    "photo_filter",
    "posterize",
    "saturation",
    "scanlines",
    "shadow_highlight",
    "sharpen",
    "sharpen_simple",
    "srgb_curve",
    "temperature",
    "threshold",
    "tint",
    "tritone",
    "vibrancy",
    "vignette",
];

#[must_use]
pub fn keeps_solid(op: &ResolvedFx<'_>) -> bool {
    let halo_only = || op.params.bool(ParamId::new("halo_only"), false);
    KEEP_SOLID.contains(&op.def.schema().match_name) && !halo_only()
}

#[must_use]
pub fn crop_reach(ops: &ResolvedStack) -> Option<[f32; 2]> {
    ops.iter().try_fold([0.0f32; 2], |sum, op| {
        let schema = op.def.schema();
        if !LOCAL.contains(&schema.match_name) {
            return None;
        }
        let lengths: f32 = schema
            .params
            .iter()
            .filter(|p| p.unit == Unit::Px)
            .filter_map(|p| match op.params.get(ParamId::new(p.id)) {
                Some(Value::Float(v)) => Some(v.abs()),
                Some(Value::Int(v)) => Some(v.unsigned_abs() as f32),
                _ => None,
            })
            .sum();
        let own = match schema.match_name {
            "glow" => Glow::read(op.params).reach_px(),
            "minimax" => lengths * 2.0,
            "find_edges" | "median" | "sharpen_simple" => 16.0,
            _ => lengths,
        };
        let spread = op.def.spread_px(op.params);
        Some([0, 1].map(|i| sum[i] + spread[i].max(own) * SPARE))
    })
}

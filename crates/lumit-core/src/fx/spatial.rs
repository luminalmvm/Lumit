use super::{ParamKind, Unit};
use crate::model::{EffectInstance, EffectNamespace, EffectValue};
use crate::sequence::geometry::Size;

fn basis(name: &str, id: &str) -> Option<(usize, f64)> {
    let x = |v| (0, v);
    let y = |v| (1, v);
    Some(match (name, id) {
        ("transform", "anchor_x" | "position_x") => x(0.5),
        ("transform", "anchor_y" | "position_y") => y(0.5),
        ("lens_flare", "light_x") => x(0.33),
        ("lens_flare", "light_y") => y(0.30),
        ("particulate", "emitter_position_x" | "field_x") => x(0.5),
        ("particulate", "emitter_position_y" | "field_y" | "target_y") => y(0.5),
        ("particulate", "target_x") => x(0.8125),
        ("dof" | "dof_pro", "focus_point_x") => x(0.5),
        ("dof" | "dof_pro", "focus_point_y") => y(0.5),
        ("tv_signal", "sort_centre_x") => x(0.5),
        ("tv_signal", "sort_centre_y") => y(0.5),
        ("corner_pin", "upper_left_x") => x(0.05),
        ("corner_pin", "upper_left_y" | "upper_right_y") => y(0.05),
        ("corner_pin", "upper_right_x") => x(0.95),
        ("corner_pin", "lower_left_x") => x(0.),
        ("corner_pin", "lower_left_y" | "lower_right_y") => y(0.95),
        ("corner_pin", "lower_right_x") => x(1.0),
        ("planar_track", "upper_left_x" | "lower_left_x") => x(0.34),
        ("planar_track", "upper_right_x" | "lower_right_x") => x(0.66),
        ("planar_track", "upper_left_y" | "upper_right_y") => y(0.34),
        ("planar_track", "lower_left_y" | "lower_right_y") => y(0.66),
        ("planar_track", "point1_x") => x(0.44),
        ("planar_track", "point1_y") => y(0.44),
        ("planar_track", "point2_x") => x(0.56),
        ("planar_track", "point2_y") => y(0.56),
        ("twirl" | "spherize" | "ripple" | "iris_wipe", "centre_x") => x(0.5),
        ("twirl" | "spherize" | "ripple" | "iris_wipe", "centre_y") => y(0.5),
        (
            "radial_wipe" | "lens_distort" | "mirror" | "kaleidoscope" | "radio_waves",
            "centre_x",
        ) => x(0.5),
        (
            "radial_wipe" | "lens_distort" | "mirror" | "kaleidoscope" | "radio_waves",
            "centre_y",
        ) => y(0.5),
        ("point_control", "point_x") => x(0.5),
        ("point_control", "point_y") => y(0.5),
        ("points_sample", "position_x") => x(0.5),
        ("points_sample", "position_y") => y(0.5),
        ("radial_blur" | "sprite_flare" | "shatter_burst", "centre_x")
        | ("jolt", "origin_x")
        | ("light_rays", "source_x") => x(0.5),
        ("radial_blur" | "sprite_flare" | "shatter_burst", "centre_y")
        | ("jolt", "origin_y")
        | ("light_rays", "source_y") => y(0.5),
        ("denoise", "sample_x") => x(0.5),
        ("denoise", "sample_y") => y(0.5),
        ("card_wipe", "transition_width") => x(0.5),
        ("tile", "tile_centre_x") => x(0.5),
        ("tile", "tile_centre_y") => y(0.5),
        ("tile", "tile_width" | "output_width") => x(1.0),
        ("tile", "tile_height" | "output_height") => y(1.0),
        ("film_strip", "width") => x(1.0),
        ("film_strip", "cell_width") => x(0.125),
        ("film_strip", "gap") => x(0.),
        ("correction", id) if id.starts_with("win") => match id.rsplit('_').next() {
            Some("x") => x(0.5),
            Some("y") => y(0.5),
            Some("w") => x(0.4),
            Some("h") => y(0.4),
            _ => return None,
        },
        ("bezier_warp", "upper_left_x" | "lower_left_x") => x(0.),
        ("bezier_warp", "upper_left_y" | "upper_right_y") => y(0.),
        ("bezier_warp", "upper_right_x" | "lower_right_x") => x(1.0),
        ("bezier_warp", "lower_left_y" | "lower_right_y") => y(1.0),
        ("bezier_warp", "top_left_tangent_x" | "bottom_left_tangent_x") => x(1.0 / 3.0),
        ("bezier_warp", "top_right_tangent_x" | "bottom_right_tangent_x") => x(2.0 / 3.0),
        ("bezier_warp", "top_left_tangent_y" | "top_right_tangent_y") => y(0.),
        ("bezier_warp", "bottom_left_tangent_y" | "bottom_right_tangent_y") => y(1.0),
        ("bezier_warp", "left_top_tangent_x" | "left_bottom_tangent_x") => x(0.),
        ("bezier_warp", "right_top_tangent_x" | "right_bottom_tangent_x") => x(1.0),
        ("bezier_warp", "left_top_tangent_y" | "right_top_tangent_y") => y(1.0 / 3.0),
        ("bezier_warp", "left_bottom_tangent_y" | "right_bottom_tangent_y") => y(2.0 / 3.0),
        _ => return None,
    })
}
fn is_size(name: &str, id: &str) -> bool {
    match name {
        "card_wipe" | "tile" => id.ends_with("_width") || id.ends_with("_height"),
        "correction" => id.ends_with("_w") || id.ends_with("_h"),
        "film_strip" => true,
        _ => false,
    }
}
pub(super) fn default_value(name: &str, id: &str, w: f64, h: f64) -> Option<f64> {
    let (axis, fraction) = basis(name, id)?;
    Some([w, h][axis] * fraction)
}
fn lfx_axes(fx: &EffectInstance) -> Vec<(&'static str, usize)> {
    if fx.effect.namespace != EffectNamespace::Lfx {
        return Vec::new();
    }
    let mut axes = Vec::new();
    if let Some(def) = crate::fx::catalogue::BUILTIN_DEFS.get(&fx.effect.match_name) {
        for pair in def.derived(fx).windows(2) {
            let (x, y) = (&pair[0], &pair[1]);
            if matches!(
                (&x.kind, &y.kind),
                (ParamKind::Float { .. }, ParamKind::Float { .. })
            ) && x.unit == Unit::Px
                && y.unit == Unit::Px
                && x.id
                    .strip_suffix("_x")
                    .is_some_and(|stem| y.id.strip_suffix("_y") == Some(stem))
            {
                axes.extend([(x.id, 0), (y.id, 1)]);
            }
        }
    }
    axes
}
pub fn relative(fx: &EffectInstance) -> bool {
    fx.params
        .iter()
        .any(|p| basis(&fx.effect.match_name, &p.id).is_some())
        || !lfx_axes(fx).is_empty()
}
pub fn retarget(list: &mut [EffectInstance], from: Size, to: Size) {
    if from == to
        || [from.0, from.1, to.0, to.1]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
    {
        return;
    }
    map_points(list, (to.0 / from.0, to.1 / from.1), (0., 0.));
}

pub(crate) fn map_points(list: &mut [EffectInstance], gain: Size, shift: Size) {
    for fx in list {
        let extra = lfx_axes(fx);
        for p in &mut fx.params {
            let axis = basis(&fx.effect.match_name, &p.id)
                .map(|v| v.0)
                .or_else(|| extra.iter().find(|(name, _)| *name == p.id).map(|x| x.1));
            if let (Some(i), EffectValue::Float(value)) = (axis, &mut p.value) {
                let (factor, offset) = if i == 0 {
                    (gain.0, shift.0)
                } else {
                    (gain.1, shift.1)
                };
                let offset = if is_size(&fx.effect.match_name, &p.id) {
                    0.0
                } else {
                    offset
                };
                if let Some(mapped) = crate::anim::remapped(&value.animation, factor, offset) {
                    value.animation = mapped;
                }
            }
        }
    }
}

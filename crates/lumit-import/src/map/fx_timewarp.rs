use lumit_core::model::{EffectInstance, EffectValue};

use crate::capture::Property as AeProperty;
use crate::report::ItemPath;

use super::fx_colour::Fx;
use super::props::match_name_of;
use super::Conv;

pub(super) fn claim(
    conv: &mut Conv<'_>,
    path: &ItemPath,
    node: &AeProperty,
) -> Option<EffectInstance> {
    let row = super::table::table().row(match_name_of(node))?;
    if row.conversion != "timewarp" {
        return None;
    }
    let before = conv.report.rows.len();
    let mut fx = Fx::new(path, node, row)?;
    timewarp(conv, &mut fx);
    if conv.report.rows.len() == before {
        conv.report.imported();
    }
    fx.done()
}

fn id(n: u32) -> String {
    format!("ADBE Timewarp-{n:04}")
}

/// Method, Adjust Time By, Speed and Source Frame carry as they are. Vector
/// Detail becomes Quality and Global Smoothness the Smoothness, both near
/// enough. The motion blur carries when its shutter is set by hand.
fn timewarp(conv: &mut Conv<'_>, fx: &mut Fx<'_>) {
    // After Effects' own defaults first: the file only keeps what changed.
    fx.set("method", EffectValue::Choice(2));
    fx.fixed("speed", 50.0);
    // 1 Whole Frames, 2 Frame Mix, 3 Pixel Motion.
    fx.choice(conv, &id(1), "method", |v| {
        ((v - 1).clamp(0, 2) as u32, None)
    });
    // 1 Speed, 2 Source Frame.
    fx.choice(conv, &id(2), "adjust", |v| (u32::from(v == 2), None));
    fx.float(conv, &id(3), "speed", 1.0, 0.0);
    fx.float(conv, &id(4), "source_frame", 1.0, 0.0);
    if let Some(detail) = fx.still(conv, &id(6)) {
        let quality = if detail < 15.0 {
            0
        } else if detail <= 40.0 {
            1
        } else {
            2
        };
        fx.set("quality", EffectValue::Choice(quality));
        if (detail - 20.0).abs() > 1e-6 {
            fx.approx_named(conv, "Vector Detail", "Quality");
        }
    }
    if let Some(smooth) = fx.still(conv, &id(8)) {
        fx.fixed("smoothness", (smooth / 10.0).clamp(0.0, 100.0));
        if (smooth - 500.0).abs() > 1e-6 {
            fx.approx_named(conv, "Global Smoothness", "Smoothness");
        }
    }
    fx.unless(conv, &id(9), "Local Smoothness", 500.0);
    fx.unless(conv, &id(10), "Smoothing Iterations", 5.0);
    fx.unless(conv, &id(12), "Build From One Image", 0.0);
    fx.unless(conv, &id(13), "Correct Luminance Changes", 0.0);
    fx.unless(conv, &id(14), "Filtering", 1.0);
    fx.unless(conv, &id(15), "Error Threshold", 1.0);
    fx.unless(conv, &id(16), "Block Size", 6.0);
    fx.toggle(conv, &id(24), "motion_blur");
    // 1 Automatic follows the composition's shutter, which Lumit's Timewarp
    // does not read; 2 Manual is the effect's own.
    match fx.still(conv, &id(25)).map(|v| v.round() as i64) {
        Some(1) => fx.approx_named(conv, "Shutter Control", "a shutter of its own"),
        _ => {
            fx.float(conv, &id(26), "shutter_angle", 1.0, 0.0);
            if let Some(samples) = fx.still(conv, &id(27)) {
                fx.fixed("samples", samples.clamp(2.0, 64.0));
            }
        }
    }
    fx.unless(conv, &id(29), "Matte Layer", 0.0);
    fx.unless(conv, &id(31), "Warp Layer", 0.0);
    fx.unless(conv, &id(32), "Show", 1.0);
    fx.unless(conv, &id(34), "Source Crops", 0.0);
    fx.unless(conv, &id(35), "Source Crops", 100.0);
    fx.unless(conv, &id(36), "Source Crops", 0.0);
    fx.unless(conv, &id(37), "Source Crops", 100.0);
}

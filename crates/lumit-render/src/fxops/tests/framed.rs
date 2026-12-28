use crate::fxops::*;
use lumit_core::model::EffectValue;

const SIDE: u32 = 96;
const ROOM: u32 = 32;

#[test]
fn an_effect_after_a_blur_measures_the_layer() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let across = |i: u32| 0.4 + i as f32 / SIDE as f32 * 0.5;
    let px: Vec<f32> = (0..SIDE * SIDE)
        .flat_map(|i| {
            let (x, y) = (i % SIDE, i / SIDE);
            let inside = (8..SIDE - 8).contains(&x) && (8..SIDE - 8).contains(&y);
            [across(x), across(y), 0.6, 1.0].map(|c| if inside { c } else { 0.0 })
        })
        .collect();
    let made = |name, set: &[(&str, f64)]| {
        let side = f64::from(SIDE);
        let mut inst =
            lumit_core::fx::builtins::instantiate_for_raster(name, side, side).expect("a built-in");
        for p in &mut inst.params {
            if let EffectValue::Seed(seed) = &mut p.value {
                *seed = 7;
            }
            if let Some((_, v)) = set.iter().find(|(id, _)| *id == p.id) {
                p.value = match p.value {
                    EffectValue::Choice(_) => EffectValue::Choice(*v as u32),
                    EffectValue::Bool(_) => EffectValue::Bool(*v != 0.0),
                    _ => EffectValue::Float(lumit_core::anim::Property::fixed(*v)),
                };
            }
        }
        inst
    };
    let paths = [lumit_core::mask::MaskPolyline {
        points: vec![[30.0, 30.0], [70.0, 40.0]],
        arc: vec![0.0, 1700.0f32.sqrt()],
        ..Default::default()
    }];
    let on = |inst: &lumit_core::model::EffectInstance,
              room: u32,
              grow: Option<u32>,
              [left, top, right, bottom]: [u32; 4]| {
        let (pw, ph) = (SIDE + left + right, SIDE + top + bottom);
        let mut padded = vec![0.0; (pw * ph * 4) as usize];
        for (y, row) in (top..).zip(px.chunks_exact((SIDE * 4) as usize)) {
            let at = ((y * pw + left) * 4) as usize;
            padded[at..at + row.len()].copy_from_slice(row);
        }
        let schedules = grow.map(|by| lumit_core::fx::points::schedule::PointsSchedule {
            grow: [by; 2],
            ..Default::default()
        });
        let mut ops = lumit_core::fx::resolved::resolve_stack(
            std::slice::from_ref(inst),
            0.0,
            1000.0,
            1.0,
            &lumit_core::fx::markers::MarkerContext::NONE,
            std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
        );
        let paths_n = ops.iter().map(|op| op.def.schema().mask_path_count()).sum();
        ops.set_room([room; 2]);
        ops.set_laid(lumit_core::fx::laid::Laid {
            inset: [left, top],
            past: [right, bottom],
            ..Default::default()
        });
        let out = run_ops(
            fx,
            &ctx,
            lumit_gpu::fx::common::upload_linear_f32(&ctx, &padded, pw, ph),
            pw,
            ph,
            &ops,
            &[],
            &[],
            &[],
            &[],
            &[],
            &[],
            paths.get(..paths_n).unwrap_or(&[]),
            schedules.as_slice(),
            &Side::NONE,
            &[],
            None,
            None,
        );
        let (w, h) = (out.width(), out.height());
        let got = lumit_gpu::fx::common::readback_linear_f32(&ctx, &out, w, h).expect("readback");
        let (x, y) = ((w - pw) / 2 + left, (h - ph) / 2 + top);
        (y..y + SIDE)
            .flat_map(|y| {
                let at = ((y * w + x) * 4) as usize;
                got[at..at + (SIDE * 4) as usize].to_vec()
            })
            .collect::<Vec<f32>>()
    };
    let draw = |inst: &lumit_core::model::EffectInstance, room, grow| on(inst, room, grow, [0; 4]);
    let within = |i: usize, border: u32| {
        let (x, y) = (i as u32 / 4 % SIDE, i as u32 / 4 / SIDE);
        x.min(y).min(SIDE - 1 - x.max(y)) >= border
    };
    let mut wrong = Vec::new();
    for (name, set) in [
        ("crop", [("left", 25.0), ("bottom", 12.5)]),
        ("vignette", [("amount", 0.9), ("radius", 0.4)]),
        (
            "corner_pin",
            [("upper_left_x", 20.0), ("upper_left_y", 10.0)],
        ),
        (
            "mosaic",
            [("horizontal_blocks", 2.0), ("vertical_blocks", 3.0)],
        ),
        (
            "polar_coordinates",
            [("interpolation", 100.0), ("mix", 100.0)],
        ),
        ("scanlines", [("scanline_period", 21.0), ("intensity", 1.0)]),
        ("light_leak", [("amount", 100.0), ("size", 40.0)]),
        ("luma_fade", [("completion", 50.0), ("pattern", 2.0)]),
        ("mood_lighting", [("intensity", 90.0), ("style", 1.0)]),
        ("warp", [("bend", 60.0), ("edge", 0.0)]),
        ("wave_warp", [("wave_height", 40.0), ("pinning", 1.0)]),
        ("turbulent_displace", [("amount", 40.0), ("size", 30.0)]),
        ("chromatic_aberration", [("amount", 60.0), ("centre", 40.0)]),
        ("radial_blur", [("amount", 40.0), ("edge", 0.0)]),
        (
            "lens_aberrations",
            [("field_curvature", 1.0), ("coma", 1.0)],
        ),
        ("lens_dirt", [("intensity", 1.0), ("ambient", 1.0)]),
        ("dof_pro", [("focus_m", 0.3), ("fstop", 1.0)]),
        ("lens_flare", [("light_x", 30.0), ("light_y", 40.0)]),
        ("lens_scatter", [("glow", 2.0), ("glow_reach", 10.0)]),
        ("hologram", [("mix", 100.0), ("sheet_width", 60.0)]),
        (
            "energy_line",
            [("core_distortion", 20.0), ("distortion_size", 30.0)],
        ),
        ("holographic_foil", [("mix", 100.0), ("sheet_width", 100.0)]),
        (
            "style_gradient_overlay",
            [("scale", 100.0), ("angle", 90.0)],
        ),
        ("sprite_flare", [("light_x", 30.0), ("light_y", 40.0)]),
        ("move", [("completion", 40.0), ("distance", 90.0)]),
        ("slices", [("completion", 40.0), ("count", 5.0)]),
        ("jolt", [("ease_out", 1000.0), ("random_origin", 100.0)]),
        ("audio_spectrum", [("from_x", 20.0), ("to_x", 70.0)]),
        (
            "clone_deformer",
            [("position_x", 40.0), ("position_y", 60.0)],
        ),
        ("noise", [("amount", 40.0), ("mix", 100.0)]),
        ("add_grain", [("size", 3.0), ("intensity", 200.0)]),
        ("block_glitch", [("block_size", 6.0), ("intensity", 1.0)]),
        ("camera_sensor", [("noise", 200.0), ("mix", 100.0)]),
        ("pixel_sort", [("max_span", 7.0), ("mix", 100.0)]),
        ("film", [("dust", 100.0), ("mix", 100.0)]),
        ("tv_signal", [("amount", 100.0), ("mix", 100.0)]),
        ("gradient", [("scatter", 100.0), ("mix", 100.0)]),
        ("shake", [("crop_left", 25.0), ("edge", 0.0)]),
        ("linear_wipe", [("completion", 40.0), ("angle", 60.0)]),
        ("card_wipe", [("completion", 50.0), ("randomness", 40.0)]),
        ("venetian_blinds", [("completion", 50.0), ("width", 21.0)]),
        ("vegas", [("source", 1.0), ("width", 6.0)]),
        ("light_rays", [("source_x", 30.0), ("shimmer_radius", 10.0)]),
        ("scatter", [("density", 100.0), ("size", 9.0)]),
        ("emit_from_image", [("density", 100.0), ("size", 9.0)]),
        ("points_along_path", [("size", 9.0), ("mix", 100.0)]),
    ] {
        let more: &[(&str, f64)] = match name {
            "jolt" => &[("edge", 0.0), ("blur_amount", 0.0)],
            "shake" => &[("scale", 150.0), ("rotation", 20.0)],
            "light_rays" => &[("shimmer_amount", 200.0), ("source_affects_shimmer", 1.0)],
            _ => &[],
        };
        let inst = made(name, &[&set[..], more].concat());
        let alone = draw(&inst, 0, None);
        if !alone.iter().zip(&px).any(|(a, b)| (a - b).abs() > 0.1) {
            wrong.push(format!("{name} does nothing"));
        }
        let sides = match name {
            "energy_line" => [64, 32, 32, 64],
            _ if lumit_core::fx::laid::measured_from_the_middle(name) => [40, 16, 40, 16],
            _ => [24, 10, 40, 16],
        };
        let seen = matches!(name, "scatter" | "emit_from_image" | "points_along_path").then_some(0);
        let after = [
            ("spread", draw(&inst, ROOM, seen)),
            ("grown", on(&inst, 0, seen, sides)),
        ];
        let border = match name {
            "lens_dirt" => 4,
            "dof_pro" | "lens_scatter" => 16,
            _ => 0,
        };
        for (how, after) in after {
            let off: Vec<f32> = alone
                .iter()
                .zip(&after)
                .enumerate()
                .filter(|(i, _)| within(*i, border))
                .map(|(_, (a, b))| (a - b).abs())
                .filter(|off| *off > 0.02)
                .collect();
            if off.len() > alone.len() / 100 {
                let most = off.iter().copied().fold(0.0, f32::max);
                wrong.push(format!("{name} {how}: {} off, by up to {most}", off.len()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    let lines = made(
        "grid",
        &[("kind", 1.0), ("position_x", 40.0), ("grid_size_x", 50.0)],
    );
    let alone = draw(&lines, 0, None);
    assert_ne!(alone, px);
    for (room, grow) in [(ROOM, 0), (0, ROOM), (ROOM, ROOM)] {
        let after = draw(&lines, room, Some(grow));
        let off = alone.iter().zip(&after).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f32::max) < 0.02, "grid {room} {grow}");
    }
}

#[test]
fn a_moving_energy_line_moves_with_the_picture_at_every_moment() {
    use lumit_core::fx::effects::energy_line::{EnergyLine, EnergyLineDef};
    use lumit_core::fx::params::{Params, Value};
    let entries = [
        (EnergyLine::DERIVED_PX_SCALE, Value::Float(0.5)),
        (
            EnergyLine::DERIVED_SAMPLE_LINE[3],
            Value::Vec4([10.0, 20.0, 30.0, 40.0]),
        ),
    ];
    let moved = crate::fxops::framed::places_moved(&EnergyLineDef, Params::new(&entries), [8, 4]);
    assert_eq!(moved[1].1, Value::Vec4([26.0, 28.0, 46.0, 48.0]));
}

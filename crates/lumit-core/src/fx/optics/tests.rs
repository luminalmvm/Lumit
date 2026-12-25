use std::sync::Arc;

use super::{scatter, sensor};
use crate::camera_lens::CameraLens;
use crate::expression::ExpressionContext;
use crate::fx::drivers::ResolvedDrivers;
use crate::fx::effects::{camera_sensor::CameraSensor, dof_pro::DofPro, lens_scatter::LensScatter};
use crate::fx::markers::MarkerContext;
use crate::fx::params::ResolvedStack;
use crate::fx::registry::EffectMetadata;
use crate::fx::{builtins, cpu, film, lens_blur, lens_flare::iris, resolved};
use crate::model::{EffectInstance, LayerKind};

fn resolve(effect: &EffectInstance, context: &Arc<ExpressionContext>) -> ResolvedStack {
    resolved::resolve_instance(
        effect,
        ResolvedDrivers::NONE,
        0.5,
        2202.9,
        1.0,
        &MarkerContext::NONE,
        context.clone(),
    )
}

fn defaults<T: EffectMetadata>() -> Result<T, &'static str> {
    let effect = builtins::instantiate(T::SCHEMA.match_name).ok_or("missing effect")?;
    let ops = resolve(&effect, &Arc::new(ExpressionContext::detached()));
    Ok(T::read(ops.get(0).ok_or("missing resolved effect")?.params))
}

#[test]
fn scatter_spreads_only_unmasked_highlights_on_odd_frames() -> Result<(), &'static str> {
    let (w, h) = (97, 51);
    let mut src = vec![0.0; w * h * 4];
    let centre = w * h / 2;
    src[centre * 4..centre * 4 + 4].copy_from_slice(&[16.0, 16.0, 16.0, 1.0]);
    let blocked = vec![0.0; src.len()];
    for (glow, filter, streak, map) in [(0.5, 0.25, 0.0, 0), (0.0, 0.0, 0.8, 0), (0.0, 0.0, 0.0, 2)]
    {
        let mut effect = defaults::<LensScatter>()?;
        effect.glow = glow;
        effect.filter = filter;
        effect.streak = streak;
        effect.streak_count = 3;
        effect.streak_rainbow = 0.5;
        effect.map = map;
        effect.map_scale = 3.0;
        effect.map_rotation = 25.0;
        effect.map_quality = 1;
        let p = effect.packed(w as u32, h as u32);
        let mut frame = src.clone();
        scatter::apply(&mut frame, w as u32, h as u32, &p, &blocked);
        assert_eq!(frame, src);
        scatter::apply(&mut frame, w as u32, h as u32, &p, &[]);
        assert!(frame.iter().all(|x| x.is_finite()));
        assert!(frame
            .chunks_exact(4)
            .enumerate()
            .any(|(i, px)| i != centre && px[1] > 1e-5));
    }
    Ok(())
}

#[test]
fn sensor_noise_repeats_at_the_same_frame_and_leaves_alpha_alone() -> Result<(), &'static str> {
    let mut effect = defaults::<CameraSensor>()?;
    effect.dust = 0.7;
    effect.noise = 100.0;
    effect.debayer = 100.0;
    effect.animate = true;
    for model in 1..=3 {
        effect.debayer_model = model;
        let draw = |tick| {
            let mut frame = [0.3, 0.1, 0.2, 0.5].repeat(17 * 13);
            sensor::apply_cpu(&mut frame, 17, 13, &effect.packed(tick, 17, 13));
            assert!(frame
                .chunks_exact(4)
                .all(|p| p[3] == 0.5 && p.iter().all(|v| v.is_finite())));
            frame
        };
        let first = draw(17);
        assert_ne!(first, draw(18));
        assert_eq!(first, draw(17));
    }
    Ok(())
}

#[test]
fn film_prints_preserve_opacity_and_keep_warm_and_cool_grades_distinct() -> Result<(), &'static str>
{
    let cx = Arc::new(ExpressionContext::detached());
    let presets = film::presets::presets();
    let develop = |name| -> Result<Vec<f32>, &'static str> {
        let (_, effect) = presets
            .iter()
            .find(|(label, _)| *label == name)
            .ok_or("missing Film preset")?;
        let ops = resolve(effect, &cx);
        let mut frame = [0.18, 0.18, 0.18, 1.0].repeat(19 * 15);
        frame[4 * 142..4 * 142 + 3].fill(8.0);
        cpu::apply_stack(&mut frame, 19, 15, &ops);
        assert!(frame
            .chunks_exact(4)
            .all(|p| p[3] == 1.0 && p.iter().all(|v| v.is_finite())));
        Ok(frame)
    };
    let warm = develop("Warm print")?;
    let cool = develop("Cool print")?;
    let warmth = |f: &[f32]| f.chunks_exact(4).map(|p| p[0] - p[2]).sum::<f32>();
    assert!(warmth(&warm) > warmth(&cool));
    assert_eq!(develop("Home movie")?, develop("Home movie")?);
    assert_ne!(develop("Night lights")?, develop("Expired")?);
    Ok(())
}

#[test]
fn traced_depth_of_field_conserves_each_colour_at_every_focus_and_field_position(
) -> Result<(), &'static str> {
    let mut p = defaults::<DofPro>()?.bake_inputs(1920, 1080);
    p.glass_dirt = 0.25;
    p.fringing = 1.0;
    p.roundness = 1.0;
    let rays = lens_blur::ray_lens(&p, None).ok_or("invalid lens")?;
    let baked = lens_blur::bake(&p, None).ok_or("missing bokeh kernels")?;
    assert_eq!(rays.focal, baked.focal_mm);
    assert!(rays.glass.iter().any(|&v| v < 1.0));
    for kernel in baked.kernels.chunks_exact(lens_blur::KERNEL_RES.pow(2)) {
        for c in 0..3 {
            let energy: f32 = kernel.iter().map(|rgb| rgb[c]).sum();
            assert!((energy - 1.0).abs() < 0.001, "{energy}");
        }
    }
    Ok(())
}

#[test]
fn rotating_a_half_open_aperture_swaps_the_lit_side_and_invalidates_the_bake() {
    let mask = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0].repeat(2);
    let a = iris::picture_open(&mask, 2, 2, 0.0);
    let b = iris::picture_open(&mask, 2, 2, std::f32::consts::PI);
    assert_ne!(iris::picture_key(&a), iris::picture_key(&b));
    for x in [-0.5, 0.5] {
        assert_eq!(iris::pupil_at(&a, x, 0.0), iris::pupil_at(&b, -x, 0.0));
    }
    assert!(iris::pupil_at(&a, 0.5, 0.0) > 0.99);
    assert_eq!(iris::pupil_at(&a, -0.5, 0.0), 0.0);
}

#[test]
fn camera_character_changes_the_edges_but_keeps_the_optical_axis_fixed() -> Result<(), &'static str>
{
    const W: u32 = 65;
    const H: u32 = 41;
    let camera = |character| -> Result<_, &'static str> {
        let (mut doc, id) = crate::fx::tests::lit_document(0);
        let comp = doc.comp_mut(id).ok_or("missing composition")?;
        comp.width = W;
        comp.height = H;
        let mut layer = crate::edits::fresh_camera(comp, "Camera".into(), None);
        if let LayerKind::Camera { options, .. } = &mut layer.kind {
            options.lens = Some(Box::new(CameraLens {
                drives: true,
                lens_model: 1000,
                kept: None,
                character,
            }));
        }
        comp.layers.push(layer);
        Ok(Arc::new(ExpressionContext {
            document: Arc::new(doc),
            comp: Some(id),
            comp_time: 0.5,
            ..ExpressionContext::detached()
        }))
    };
    let clean = camera(0.0)?;
    let full = camera(1.0)?;
    let effects = [
        "lens_distort",
        "lens_aberrations",
        "chromatic_aberration",
        "vignette",
    ]
    .into_iter()
    .map(|name| builtins::instantiate_for_raster(name, W.into(), H.into()))
    .collect::<Option<Vec<_>>>()
    .ok_or("missing lens effect")?;
    let draw = |cx| {
        let mut frame = [0.5, 0.5, 0.5, 1.0].repeat((W * H) as usize);
        let ops = resolved::resolve_stack(
            &effects,
            0.5,
            (W as f32).hypot(H as f32),
            1.0,
            &MarkerContext::NONE,
            cx,
        );
        cpu::apply_stack(&mut frame, W, H, &ops);
        assert!(frame.iter().all(|v| v.is_finite()));
        frame
    };
    let a = draw(clean);
    let b = draw(full);
    let centre = 4 * (W * H / 2) as usize;
    let corner = 4 * (W + 1) as usize;
    assert!((a[centre] - b[centre]).abs() < 1e-4);
    assert!(b[corner] < a[corner]);
    Ok(())
}

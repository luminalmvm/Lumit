use super::*;
use crate::anim::Property;
use crate::expression::ExpressionContext;
use crate::fx::markers::MarkerContext;
use std::sync::Arc;

fn set(e: &mut EffectInstance, id: &str, v: f64) {
    if let Some(p) = e.params.iter_mut().find(|p| p.id == id) {
        p.value = EffectValue::Float(Property::fixed(v));
    }
}

fn drawn(e: &EffectInstance, w: u32, h: u32, lt: f64) -> Vec<f32> {
    drawn_over(e, w, h, lt, 0.0)
}

fn drawn_over(e: &EffectInstance, w: u32, h: u32, lt: f64, ground: f32) -> Vec<f32> {
    let ops = crate::fx::resolved::resolve_stack(
        std::slice::from_ref(e),
        lt,
        (w as f32).hypot(h as f32),
        1.0,
        &MarkerContext::NONE,
        Arc::new(ExpressionContext::detached()),
    );
    let mut rgba = vec![ground; (w * h * 4) as usize];
    if let Some(op) = ops.get(0) {
        EnergyLineDef.apply_cpu(&mut rgba, w, h, op.params);
    }
    rgba
}

#[test]
fn a_line_draws_a_hot_core_inside_its_glow() {
    let (w, h) = (96u32, 48u32);
    let mut e = crate::fx::builtins::instantiate("energy_line").unwrap_or_else(|| unreachable!());
    for (id, v) in [
        ("start_x", 16.0),
        ("start_y", 24.0),
        ("end_x", 80.0),
        ("end_y", 24.0),
        ("core_size", 6.0),
        ("glow_size", 10.0),
    ] {
        set(&mut e, id, v);
    }
    let px = |rgba: &[f32], x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    };
    let still = drawn(&e, w, h, 0.0);
    let core = px(&still, 48, 24);
    assert!(
        core[0] > 0.9 && core[3] > 0.99,
        "the core is white: {core:?}"
    );
    let glow = px(&still, 48, 31);
    assert!(
        glow[2] > 0.05 && glow[2] > glow[0] * 3.0,
        "the glow is blue: {glow:?}"
    );
    let far = px(&still, 1, 1);
    assert!(
        far[2] * far[3] < glow[2] * glow[3] * 0.25,
        "the far corner stays dark: {far:?}"
    );

    set(&mut e, "mix", 0.0);
    assert!(
        drawn(&e, w, h, 0.0).iter().all(|v| *v == 0.0),
        "Mix 0 draws nothing"
    );
    set(&mut e, "mix", 100.0);

    set(&mut e, "end", 0.0);
    assert!(
        drawn_over(&e, w, h, 0.0, 0.5).iter().all(|v| *v == 0.0),
        "nothing lit leaves nothing"
    );
    set(&mut e, "end", 100.0);

    set(&mut e, "core_distortion", 3.0);
    set(&mut e, "glow_distortion", 4.0);
    set(&mut e, "flicker", 50.0);
    assert!(moves_with_time(&e));
    assert_ne!(drawn(&e, w, h, 0.0), drawn(&e, w, h, 0.5));
}

#[test]
fn a_thin_core_keeps_its_light_and_a_soft_one_its_whole_edge() {
    let (w, h) = (96u32, 96u32);
    let across = |size: f64, softness: f64, y: f64| {
        let mut e =
            crate::fx::builtins::instantiate("energy_line").unwrap_or_else(|| unreachable!());
        for (id, v) in [
            ("start_x", 0.0),
            ("start_y", y),
            ("end_x", 96.0),
            ("end_y", y),
            ("core_size", size),
            ("core_softness", softness),
            ("halo", 0.0),
            ("glow_intensity", 0.0),
        ] {
            set(&mut e, id, v);
        }
        let rgba = drawn(&e, w, h, 0.0);
        (0..h)
            .map(|y| rgba[((y * w + 48) * 4 + 3) as usize])
            .collect::<Vec<f32>>()
    };
    for (size, y) in [(0.3, 48.0), (0.3, 48.3), (0.8, 48.5), (1.0, 48.2)] {
        let lit: f32 = across(size, 0.0, y).iter().sum();
        assert!((lit - size as f32).abs() < 0.01, "{size} at {y}: {lit}");
    }
    let soft = across(40.0, 100.0, 48.0);
    let step = soft.windows(2).map(|v| (v[1] - v[0]).abs());
    let step = step.fold(0.0, f32::max);
    assert!(step < 0.06, "the soft edge fades out: {step}");
}

#[test]
fn a_run_of_paths_draws_on_in_turn_or_together() {
    use crate::mask::MaskPolyline;
    let run = MaskPolyline {
        points: vec![[0.0, 0.0], [100.0, 0.0], [0.0, 50.0], [100.0, 50.0]],
        arc: vec![0.0, 100.0, 100.0, 200.0],
        ..MaskPolyline::default()
    };
    let in_turn = geometry::pieces(&run, 1.0, [0.0, 40.0, 0.0], 0, 4.0);
    let together = geometry::pieces_each(&run, 1.0, [0.0, 40.0, 0.0], 0, 4.0);
    let reach = |p: &geometry::Pieces| p.segs.iter().map(|s| s[2]).fold(0.0f32, f32::max);
    assert_eq!(in_turn.segs.len(), 1, "only the first path is lit");
    assert!((reach(&in_turn) - 80.0).abs() < 1e-4);
    assert_eq!(together.segs.len(), 2, "both paths are lit");
    assert!(together.segs.iter().all(|s| (s[2] - 40.0).abs() < 1e-4));
}

#[test]
fn a_preset_writes_its_look_and_an_edit_makes_it_custom() {
    let plain = crate::fx::builtins::instantiate("energy_line").unwrap_or_else(|| unreachable!());
    let mut neon = plain.clone();
    for p in &mut neon.params {
        if p.id == "preset" {
            p.value = EffectValue::Choice(3);
        }
    }
    let wrote = EnergyLineDef
        .settle(Some(&plain), &neon)
        .unwrap_or_else(|| unreachable!());
    assert!(wrote
        .rows
        .iter()
        .any(|(id, v)| *id == "core_size" && *v == Value::Float(6.0)));

    let mut edited = neon.clone();
    set(&mut edited, "glow_size", 99.0);
    let back = EnergyLineDef
        .settle(Some(&neon), &edited)
        .unwrap_or_else(|| unreachable!());
    assert_eq!(back.rows, vec![("preset", Value::Choice(0))]);
    assert!(EnergyLineDef.settle(Some(&plain), &plain).is_none());
}

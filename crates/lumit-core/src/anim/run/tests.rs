use std::sync::Arc;

use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::expression::ExpressionContext;
use crate::fx::builtins::instantiate;
use crate::fx::drivers::resolve_drivers;
use crate::fx::effects::{
    cloud::Cloud, film::Film, hologram::Hologram, holographic_foil::HolographicFoil,
    light_leak::LightLeak,
};
use crate::fx::markers::MarkerContext;
use crate::fx::params::{ParamId, Params, ResolvedStack, Value};
use crate::fx::registry::EffectMetadata;
use crate::fx::resolved::resolve_instance;
use crate::graph::LayerGraph;
use crate::model::{EffectInstance, EffectValue};
use crate::time::Rational;

fn slowing() -> Property {
    let key = |s: i64, v: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(0, 6.0), key(4, 0.0)]),
        ..Property::fixed(0.0)
    }
}

fn with(name: &str, slows: &[&str], held: &[(&str, f64)]) -> EffectInstance {
    let mut e = instantiate(name).unwrap();
    for p in &mut e.params {
        if slows.contains(&p.id.as_str()) {
            p.value = EffectValue::Float(slowing());
        }
        if let Some((_, v)) = held.iter().find(|(id, _)| p.id == *id) {
            p.value = match p.value {
                EffectValue::Choice(_) => EffectValue::Choice(*v as u32),
                _ => EffectValue::Float(Property::fixed(*v)),
            };
        }
    }
    e
}

fn at(e: &EffectInstance, lt: f64) -> ResolvedStack {
    let context = Arc::new(ExpressionContext {
        comp_time: lt,
        ..ExpressionContext::detached()
    });
    let wires = resolve_drivers(&LayerGraph::default(), lt, context.clone(), None);
    resolve_instance(e, &wires, lt, 1000.0, 1.0, &MarkerContext::NONE, context)
}

fn params(ops: &ResolvedStack) -> Params<'_> {
    ops.get(0).unwrap().params
}

#[test]
fn an_effect_whose_speed_slows_to_nothing_comes_to_rest() {
    for (name, slows, held) in [
        (
            "energy_line",
            &["flicker_speed", "distortion_speed", "wind_speed"][..],
            &[("flicker", 80.0), ("core_distortion", 20.0)][..],
        ),
        ("flicker", &["speed"], &[]),
        ("scanlines", &["scanline_roll"], &[]),
        ("scribble", &["wiggles_per_second"], &[("wiggle_type", 2.0)]),
        ("wave_warp", &["wave_speed"], &[]),
        ("ripple", &["wave_speed"], &[]),
        ("shake", &["frequency"], &[("red_phase", 0.2)]),
        (
            "shake",
            &["x_freq", "y_freq", "rot_freq", "z_freq"],
            &[("z_amp", 40.0)],
        ),
    ] {
        let e = with(name, slows, held);
        let [moving, five, eight] = [3.0, 5.0, 8.0].map(|t| at(&e, t));
        let read = |ops: &ResolvedStack| -> Vec<(ParamId, Value)> {
            let keyed = |id| slows.iter().any(|s| ParamId::new(s) == id);
            params(ops).iter().filter(|(id, _)| !keyed(*id)).collect()
        };
        assert_ne!(read(&moving), read(&five), "{name} moves while it slows");
        for (a, b) in read(&five).iter().zip(&read(&eight)) {
            match (a.1, b.1) {
                (Value::Float(x), Value::Float(y)) => {
                    assert!((x - y).abs() < 1e-3, "{name} {a:?} {b:?}");
                }
                (Value::Vec4(x), Value::Vec4(y)) => {
                    let near = x.iter().zip(y).all(|(x, y)| (x - y).abs() < 1e-3);
                    assert!(near, "{name} {a:?} {b:?}");
                }
                _ => assert_eq!(a, b, "{name}"),
            }
        }
    }
}

#[test]
fn a_still_lane_leaves_an_effect_with_a_keyed_row_alone() {
    let rows = [
        ("flicker", "speed"),
        ("wave_warp", "wave_speed"),
        ("shake", "frequency"),
        ("shake", "amplitude"),
        ("jolt", "rate"),
        ("light_leak", "drift"),
        ("film", "weave_speed"),
        ("cloud", "wind_speed"),
        ("hologram", "auto_tilt_speed"),
        ("holographic_foil", "auto_tilt_speed"),
    ];
    let moved = rows.map(|(name, row)| {
        let mut e = with(name, &[row], &[("auto_tilt", 12.0)]);
        if row == "amplitude" {
            e.effect.version = 2;
        }
        let mut laned = e.clone();
        for p in laned.params.iter_mut().filter(|p| p.id == row) {
            if let EffectValue::Float(p) = &mut p.value {
                *p = p.with_still_lane();
            }
        }
        let read = |e: &EffectInstance| {
            [0.5, 1.1, 2.0, 3.3, 3.9, 5.0].map(|t| format!("{:?}", params(&at(e, t))))
        };
        (read(&laned) != read(&e)).then_some((name, row))
    });
    assert_eq!(moved, rows.map(|_| None));
}

#[test]
fn a_sheet_a_leak_a_gate_and_a_cloud_come_to_rest_too() {
    let near = |a: f32, b: f32, what: &str| assert!((a - b).abs() < 2e-3, "{what}: {a} {b}");
    let e = with("light_leak", &["drift"], &[]);
    let [five, eight] = [5.0, 8.0].map(|t| {
        let ops = at(&e, t);
        LightLeak::read(params(&ops)).packed(params(&ops), 64, 64).z[0]
    });
    near(five, 12.0, "leak");
    near(five, eight, "leak");
    let e = with("film", &["weave_speed"], &[]);
    let [five, eight] = [5.0, 8.0].map(|t: f64| {
        let ops = at(&e, t);
        params(&ops).float(Film::DERIVED_WEAVE, -1.0) * t as f32
    });
    near(five, eight, "weave");
    let e = with("cloud", &["wind_speed"], &[]);
    let [five, eight] = [5.0, 8.0].map(|t: f64| {
        let ops = at(&e, t);
        params(&ops).float(Cloud::DERIVED_WIND, -1.0) * t as f32
    });
    near(five, eight, "wind");
    for name in ["hologram", "holographic_foil"] {
        let e = with(name, &["auto_tilt_speed"], &[("auto_tilt", 12.0)]);
        let sheet = |t: f64| -> Vec<f32> {
            let ops = at(&e, t);
            let p = params(&ops);
            let blocks = if name == "hologram" {
                Hologram::read(p).packed(p, 64, 64).blocks
            } else {
                HolographicFoil::read(p).packed(p, 64, 64).blocks
            };
            blocks.iter().flatten().copied().collect()
        };
        let [moving, five, eight] = [3.0, 5.0, 8.0].map(sheet);
        let gap = |a: &[f32], b: &[f32]| {
            let apart = a.iter().zip(b).map(|(a, b)| (a - b).abs());
            apart.fold(0.0, f32::max)
        };
        assert!(gap(&moving, &five) > 0.02, "{name} moves while it slows");
        assert!(gap(&five, &eight) < 0.01, "{name} {}", gap(&five, &eight));
    }
}

#[test]
fn a_speed_held_until_the_next_key_counts_at_that_speed_to_the_end() {
    let mut p = slowing();
    let Animation::Keyframed(keys) = &mut p.animation else {
        unreachable!()
    };
    keys[0] = keys[0].to_hold();
    assert!((p.run(3.999) - 23.994).abs() < 1e-6);
    assert!((p.run(4.0) - 24.0).abs() < 1e-6);
    assert!((p.run(9.0) - 24.0).abs() < 1e-6, "{}", p.run(9.0));
}

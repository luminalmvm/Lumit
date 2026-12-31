use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::fx::effects::shatter_burst::ShatterBurst;
use crate::time::Rational;

#[test]
fn a_driver_whose_speed_slows_to_nothing_comes_to_rest() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    for (name, row, port) in [
        ("wiggle", "frequency", "value"),
        ("oscillator", "frequency", "value"),
        ("value_noise", "frequency", "value"),
        ("random", "rate", "value"),
        ("time", "speed", "value"),
    ] {
        let mut node = inst(name);
        let p = node.params.iter_mut().find(|p| p.id == row).unwrap();
        p.value = EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, 5.3), key(4, 0.0)]),
            ..Property::fixed(0.0)
        });
        let read = |t: f64| output_of(&node, port, t);
        let slowing: Vec<f32> = (0..8).map(|i| read(f64::from(i) * 0.37)).collect();
        assert!(
            slowing.iter().any(|v| (v - slowing[0]).abs() > 1e-3),
            "{name} moves while it slows: {slowing:?}"
        );
        let rest = read(5.0);
        for t in [6.0, 8.0, 31.0] {
            assert!((read(t) - rest).abs() < 1e-3, "{name} at {t}");
        }
    }
}

#[test]
fn wiggled_letters_and_scrambled_labels_come_to_rest_too() {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let slowing = Property {
        animation: Animation::Keyframed(vec![key(0, 5.3), key(4, 0.0)]),
        ..Property::fixed(0.0)
    };
    let letters = crate::text::selector::RangeSelector {
        kind: crate::text::selector::SelectorKind::Wiggly,
        wiggles: slowing.clone(),
        ..Default::default()
    };
    let rest = letters.wiggly_weights(3, 5.0);
    assert_ne!(letters.wiggly_weights(3, 1.0), rest);
    for (a, b) in letters.wiggly_weights(3, 31.0).iter().zip(&rest) {
        assert!((a - b).abs() < 1e-3);
    }
    for (name, row) in [
        ("sprite_flare", "flicker_speed"),
        ("tv_signal", "warp_speed"),
        ("label_points", "scramble_rate"),
        ("vary_points", "noise_speed"),
        ("pick_points", "noise_speed"),
        ("shatter_burst", "tumble"),
        ("shatter_burst", "spin"),
    ] {
        let mut node = inst(name);
        for p in &mut node.params {
            match (&mut p.value, p.id == row) {
                (value, true) => *value = EffectValue::Float(slowing.clone()),
                (EffectValue::Bool(on), _) => *on = true,
                _ => {}
            }
        }
        let far = |t: f64| {
            let ops = crate::fx::resolved::resolve_stack(
                std::slice::from_ref(&node),
                t,
                100.0,
                1.0,
                &crate::fx::markers::MarkerContext::NONE,
                std::sync::Arc::new(crate::expression::ExpressionContext::detached()),
            );
            let p = ops.iter().next().unwrap().params;
            let own = match row {
                "tumble" => p.float(ShatterBurst::DERIVED_TUMBLE, -1.0),
                "spin" => p.float(ShatterBurst::DERIVED_SPIN, -1.0),
                _ => super::super::pace::pace(p, -1.0),
            };
            f64::from(own) * t
        };
        assert!((far(4.0) - 10.6).abs() < 1e-3, "{name}: {}", far(4.0));
        assert!((far(31.0) - 10.6).abs() < 1e-3, "{name}: {}", far(31.0));
    }
}

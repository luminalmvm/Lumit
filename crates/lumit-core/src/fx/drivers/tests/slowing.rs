use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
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

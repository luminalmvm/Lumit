use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::time::Rational;

fn jolt(rate: Property) -> EffectInstance {
    let mut e = crate::fx::builtins::instantiate("jolt").unwrap();
    let row = e.params.iter_mut().find(|p| p.id == "rate").unwrap();
    row.value = EffectValue::Float(rate);
    let seed = e.params.iter_mut().find(|p| p.id == "seed").unwrap();
    seed.value = EffectValue::Seed(7);
    e
}

fn keyed(from: f64, to: f64) -> Property {
    let key = |s: i64, v: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(0, from), key(4, to)]),
        ..Property::fixed(0.0)
    }
}

fn hits(e: &EffectInstance, frames: i32) -> Vec<Option<[f32; 3]>> {
    let markers = MarkerContext {
        fps: 25.0,
        ..MarkerContext::default()
    };
    (0..frames)
        .map(|f| {
            let lt = f64::from(f) / 25.0;
            let fl = |id: &str, d: f64| match id {
                "ease_out" => 1.0e6,
                _ => e.float_at(id, lt).unwrap_or(d),
            };
            latest_hit(e, lt, &markers, 0, &fl).map(|h| h.2)
        })
        .collect()
}

fn changes(hits: &[Option<[f32; 3]>]) -> usize {
    hits.windows(2).filter(|w| w[0] != w[1]).count()
}

#[test]
fn a_rate_keyed_up_builds_up_rather_than_dealing_every_hit_again() {
    let up = changes(&hits(&jolt(keyed(0.0, 4.0)), 101));
    assert!((5..=9).contains(&up), "{up} hits in 4 seconds, not about 8");
    let none = changes(&hits(&jolt(keyed(0.0, 0.0)), 101));
    assert_eq!(none, 0);
}

#[test]
fn a_rate_keyed_steady_hits_when_a_fixed_one_does() {
    assert_eq!(
        hits(&jolt(keyed(3.0, 3.0)), 100),
        hits(&jolt(Property::fixed(3.0)), 100)
    );
}

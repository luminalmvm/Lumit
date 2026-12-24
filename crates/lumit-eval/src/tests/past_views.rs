use super::*;
use lumit_core::fx::builtins::instantiate;

fn moving_between() -> Property {
    let key = |ms: i64, value: f64| Keyframe {
        time: Rational::new(ms, 1000).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(3005, 0.0), key(5032, 900.0)]),
        ..Property::zero()
    }
}

#[test]
fn a_still_frame_that_shows_movement_beside_it_has_its_own_name() {
    let doc = Document::new();
    let mut missed = Vec::new();
    for mover in ["layer", "camera", "light"] {
        for effect in ["echo", "motion_blur", "posterize_time", "accumulation_mb"] {
            let carriers: &[bool] = match effect {
                "accumulation_mb" => &[true],
                _ => &[false, true],
            };
            for &adjusted in carriers {
                let mut subject = text_layer("subject", 0.0, 10.0, 0.0);
                subject.switches.three_d = true;
                let mut comp = comp_with(Vec::new());
                let mut other = match mover {
                    "camera" => lumit_core::edits::fresh_camera(&comp, "eye".into(), None),
                    "light" => {
                        let mut light = text_layer("lamp", 0.0, 10.0, 0.0);
                        light.kind = LayerKind::Light {
                            light: Box::new(lumit_core::model::LightDef::default()),
                        };
                        light
                    }
                    _ => text_layer("still", 0.0, 10.0, 0.0),
                };
                let moved = match mover {
                    "layer" => &mut subject,
                    _ => &mut other,
                };
                moved.transform.position_x = moving_between();
                let fx = instantiate(effect).unwrap();
                comp.layers.push(other);
                if adjusted {
                    let mut adjust = text_layer("", 0.0, 10.0, 0.0);
                    adjust.kind = LayerKind::Adjustment;
                    adjust.effects.push(fx);
                    comp.layers.push(adjust);
                } else {
                    subject.effects.push(fx);
                }
                comp.layers.push(subject);
                let frame = |n: f64| key(&doc, &comp, n / 60.0);
                let (near, far) = if effect == "motion_blur" {
                    (180.0, 100.0)
                } else {
                    (302.0, 400.0)
                };
                if frame(near) == frame(far) {
                    missed.push(format!("{effect} adjustment {adjusted}: {mover}"));
                }
                assert_eq!(frame(far), frame(far + 1.0), "{effect} {mover}");
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn an_echo_is_named_by_the_echoes_that_reach_the_layer() {
    let doc = Document::new();
    let mut layer = text_layer("still", 1.0, 10.0, 0.0);
    layer.effects.push(instantiate("echo").unwrap());
    let comp = comp_with(vec![layer]);
    let frame = |n: f64| key(&doc, &comp, n / 60.0);
    assert_ne!(frame(61.0), frame(200.0));
    assert_eq!(frame(200.0), frame(201.0));
}

#[test]
fn a_flash_is_named_by_what_is_left_of_its_hit() {
    let doc = Document::new();
    let flashed = |trigger: Property| {
        let mut fx = instantiate("flash").unwrap();
        for p in fx.params.iter_mut().filter(|p| p.id == "trigger") {
            p.value = lumit_core::model::EffectValue::Float(trigger.clone());
        }
        let mut layer = text_layer("still", 0.0, 10.0, 0.0);
        layer.effects.push(fx);
        comp_with(vec![layer])
    };
    let mut hit = moving_between();
    if let Animation::Keyframed(keys) = &mut hit.animation {
        keys.truncate(1);
        keys[0].value = 1.0;
    }
    let comp = flashed(hit);
    let frame = |n: f64| key(&doc, &comp, n / 60.0);
    assert_ne!(frame(181.0), frame(184.0));
    assert_eq!(frame(100.0), frame(101.0));
    let held = flashed(Property::fixed(1.0));
    assert_eq!(key(&doc, &held, 3.0), key(&doc, &held, 3.1));
}

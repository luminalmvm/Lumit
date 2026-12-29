use super::film_strip::{adjustment, Scene, HIGH, WIDE};
use super::graph_host::effect;
use super::*;
use lumit_core::model::{EffectInstance, EffectValue, Layer};

fn warp(speed: f64) -> EffectInstance {
    effect("timewarp", &[("speed", speed)], &[("method", 0)])
}

fn jolt(back: f64) -> EffectInstance {
    let rows = [("rate", 20.0), ("ease_out", 60.0), ("time_amount", back)];
    let mut e = effect("jolt", &rows, &[("time_direction", 2)]);
    for p in &mut e.params {
        if let EffectValue::Bool(on) = &mut p.value {
            *on = p.id == "time_on";
        }
    }
    e
}

fn halves(rgba: &[u8]) -> [i16; 2] {
    [1, 3].map(|q| i16::from(rgba[(HIGH / 2 * WIDE + q * WIDE / 4) * 4 + 1]))
}

fn near(a: [i16; 2], b: [i16; 2]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 3)
}

fn far(a: &[u8], b: &[u8]) -> usize {
    a.iter().zip(b).filter(|(a, b)| a.abs_diff(**b) > 2).count()
}

fn wearing(layer: &Layer, effects: &[&EffectInstance]) -> Layer {
    let mut layer = layer.clone();
    layer.effects = effects.iter().map(|&e| e.clone()).collect();
    layer
}

#[test]
fn a_time_effect_keeps_the_layers_mask() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let half = WIDE as f64 / 2.0;
    let right = lumit_core::mask::Mask::rectangle(half, 0.0, half, HIGH as f64);
    let mut wrong = Vec::new();
    for (kind, layer) in s.sources() {
        let now = halves(&s.draw(&[&layer], 10));
        for (name, e) in [("timewarp", warp(50.0)), ("jolt", jolt(8.0))] {
            let mut worn = wearing(&layer, &[&e]);
            let moved = halves(&s.draw(&[&worn], 10));
            assert!(!near(moved, now), "{kind} {name} {moved:?}");
            worn.masks.push(right.clone());
            let masked = halves(&s.draw(&[&worn], 10));
            if !near(masked, [0, moved[1]]) {
                wrong.push((kind, name, masked, moved));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_time_effect_on_an_adjustment_has_its_footage_held_or_blurred() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    let hold = adjustment(effect("posterize_time", &[("rate", 3.75)], &[]));
    let shutter = [
        ("samples", 3.0),
        ("shutter_angle", 180.0),
        ("shutter_phase", 0.0),
    ];
    let blur = adjustment(effect("accumulation_mb", &shutter, &[]));
    let mut wrong = Vec::new();
    for (kind, layer) in s.sources() {
        let bare = s.draw(&[&layer], 8);
        for (name, e) in [("timewarp", warp(50.0)), ("jolt", jolt(8.0))] {
            let over = adjustment(e);
            let want = s.draw(&[&over, &layer], 8);
            assert!(far(&want, &bare) > 0, "{kind} {name}");
            let held = s.draw(&[&hold, &over, &layer], 11);
            if far(&held, &want) > 0 {
                wrong.push((kind, name, "held", halves(&held), halves(&want)));
            }
            let blurred = s.draw(&[&blur, &over, &layer], 8);
            if name == "timewarp" && far(&blurred, &want) > 0 {
                wrong.push((kind, name, "blurred", halves(&blurred), halves(&want)));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn effects_after_a_time_effect_on_an_adjustment_reach_the_background() {
    let Some(mut s) = Scene::new() else {
        return;
    };
    s.doc.comp_mut(s.comp).unwrap().background = LinearColour([0.2, 0.2, 0.2, 1.0]);
    let half = WIDE as f64 / 2.0;
    let right = lumit_core::mask::Mask::rectangle(half, 0.0, half, HIGH as f64);
    let mut wrong = Vec::new();
    for (kind, mut layer) in s.sources() {
        layer.masks.push(right.clone());
        let turned = effect("invert", &[], &[]);
        let bare = halves(&s.draw(&[&adjustment(turned.clone()), &layer], 10));
        for (name, e) in [("timewarp", warp(50.0)), ("jolt", jolt(8.0))] {
            let mut over = adjustment(e);
            over.effects.push(turned.clone());
            let got = halves(&s.draw(&[&over, &layer], 10));
            if (got[0] - bare[0]).abs() > 2 || (got[1] - bare[1]).abs() < 3 {
                wrong.push((kind, name, got, bare));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn a_jolt_on_a_clip_shows_that_clip_alone_through_a_dissolve() {
    use lumit_core::sequence::{Clip, ClipSource};
    let Some(mut s) = Scene::new() else {
        return;
    };
    let at = |n: i64| Rational::new(n, 30).unwrap();
    let mut wrong = Vec::new();
    for (kind, layer) in s.sources() {
        let source = match layer.kind {
            LayerKind::Footage { item } => ClipSource::Footage(item),
            LayerKind::Precomp { comp } => ClipSource::Comp(comp),
            _ => continue,
        };
        let mut show = |worn: [bool; 2], frame| {
            let clip = |from: i64, on: i64, worn: bool| {
                let mut clip = Clip::new(source, at(from), at(from + 16), at(on), at(16));
                clip.effects.extend(worn.then(|| jolt(2.0)));
                clip
            };
            let clips = vec![clip(5, 0, worn[0]), clip(11, 10, worn[1])].into();
            let row = matrix_layer("Cut", LayerKind::Sequence { clips }, 480, 360);
            halves(&s.draw(&[&row], frame))
        };
        for frame in [13, 14, 17] {
            let want = show([false; 2], frame);
            for worn in [[true, false], [false, true], [true, true]] {
                let got = show(worn, frame);
                if !near(got, want) {
                    wrong.push((kind, frame, worn, got, want));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

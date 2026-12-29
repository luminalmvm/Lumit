#![allow(clippy::unwrap_used)]

use super::film::{Shape, Track};
use super::reel::Reel;
use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::model::EffectValue;

fn strip(values: &[(&str, EffectValue)]) -> EffectInstance {
    let mut e = crate::fx::builtins::instantiate(MATCH_NAME).unwrap();
    for (id, value) in values {
        let row = e.params.iter_mut().find(|p| p.id == *id).unwrap();
        row.value = value.clone();
    }
    e
}

fn still(v: f64) -> EffectValue {
    EffectValue::Float(Property::fixed(v))
}

#[test]
fn every_format_holds_whole_perforations_and_its_picture() {
    let holes = [[1, 2], [1, 2], [4, 8], [5, 15]];
    for (format, [upright, across]) in holes.into_iter().enumerate() {
        for (lies, sound, want) in [
            (false, false, upright),
            (false, true, upright),
            (true, true, across),
        ] {
            let s = Shape::of(format as u32, lies, sound);
            assert_eq!(s.holes, want, "{format} {lies}");
            let [middle, wide, long, _] = s.gate;
            assert!(long < s.pitch, "{format} {lies} {sound}");
            let clear = |side: f32| {
                let holes = s.film.hole[3] + s.film.hole[0];
                side >= if s.both_sides { holes } else { 0.0 }
            };
            assert!(clear(middle - wide / 2.0), "{format} {lies} {sound}");
            assert!(clear(s.film.width - middle - wide / 2.0), "{format} {lies}");
            if let Track::Light([at, half]) = s.track {
                let [left, right] = [middle - wide / 2.0, middle + wide / 2.0];
                assert!(at + half <= left || at - half >= right, "{format}");
            }
            assert_eq!(s.track != Track::None, sound && !lies && format > 0);
        }
    }
}

#[test]
fn each_film_frame_asks_for_its_own_frame_of_the_clip() {
    let e = strip(&[
        ("view", still(2.0)),
        ("curl", still(0.0)),
        ("speed", still(0.0)),
        ("position", still(10.0)),
        ("step", still(4.0)),
    ]);
    let r = Reel::of(&e, 1.0, 24.0);
    assert_eq!((r.base, r.now, r.first), (10, 24, 0));
    let shown: Vec<i32> = r.offsets().iter().map(|o| o + r.now).collect();
    assert_eq!(shown, [36, 40, 44]);

    let mut playing = e.clone();
    playing
        .params
        .iter_mut()
        .find(|p| p.id == "shows")
        .unwrap()
        .value = EffectValue::Choice(1);
    let r = Reel::of(&playing, 1.0, 24.0);
    assert_eq!(r.offsets(), [36, 40, 44]);

    let before = strip(&[("position", still(-500.0)), ("speed", still(0.0))]);
    assert_eq!(Reel::of(&before, 1.0, 24.0).offsets(), [-24]);

    for view in [0.25, 12.0] {
        let e = strip(&[("view", still(view)), ("curl", still(100.0))]);
        let r = Reel::of(&e, 3.3, 24.0);
        assert!(r.count < reel::MOST_FRAMES);
    }
}

#[test]
fn a_keyed_speed_is_added_up() {
    let mut speed = Property::fixed(0.0);
    let key = |at: i64, value: f64| Keyframe {
        time: crate::time::Rational::new(at, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    speed.animation = Animation::Keyframed(vec![key(0, 0.0), key(2, 4.0)]);
    let e = strip(&[("speed", EffectValue::Float(speed))]);
    let at = |e: &EffectInstance, t: f64| {
        let r = Reel::of(e, t, 24.0);
        f64::from(r.base) + f64::from(r.at)
    };
    assert!((at(&e, 2.0) - 4.0).abs() < 1e-3);
    assert!((at(&e, 3.0) - 8.0).abs() < 1e-3);

    let pulled = strip(&[("speed", still(2.0)), ("movement", EffectValue::Choice(1))]);
    assert_eq!(at(&pulled, 0.25), 0.0);
    assert!((at(&pulled, 0.43) - 0.5).abs() < 1e-3);
    assert_eq!(at(&pulled, 0.6), 1.0);
    let r = Reel::of(&pulled, 0.25, 24.0);
    assert_eq!((r.open, r.close), (0.0, 0.0));
}

#[test]
fn a_strip_keeps_its_holes_in_frame() {
    use crate::fx::{builtins, presets, settle};
    let view = |e: &EffectInstance| e.float_at("view", 0.0).unwrap();
    let (wide, tall) = ((1920.0, 1080.0), (1080.0, 1920.0));
    let fresh = |(w, h)| builtins::instantiate_for_raster(MATCH_NAME, w, h).unwrap();
    assert!((view(&fresh(wide)) - 1.9).abs() < 1e-6);
    assert!((view(&fresh(tall)) - 3.6).abs() < 1e-6);

    let picked = |e: &EffectInstance, row: &str, value: EffectValue, frame| {
        let mut after = vec![e.clone()];
        let held = after[0].params.iter_mut().find(|p| p.id == row).unwrap();
        held.value = value;
        settle::fit(std::slice::from_ref(e), &mut after, &|| frame);
        after.remove(0)
    };
    let close = strip(&[("view", still(1.0))]);
    let format = picked(&close, "format", EffectValue::Choice(3), wide);
    assert!((view(&format) - 1.85).abs() < 1e-6);
    let across = picked(&close, "direction", EffectValue::Choice(1), wide);
    assert!((view(&across) - 1.95).abs() < 1e-6);
    let back = picked(&across, "direction", EffectValue::Choice(0), wide);
    assert!((view(&back) - 1.7).abs() < 1e-6);
    let across = picked(&fresh(tall), "direction", EffectValue::Choice(1), tall);
    assert!((view(&across) - 1.95).abs() < 1e-6);
    let back = picked(&across, "direction", EffectValue::Choice(0), tall);
    assert!((view(&back) - 3.6).abs() < 1e-6);
    let near = picked(&fresh(tall), "view", still(1.0), tall);
    assert_eq!(view(&near), 1.0);

    for preset in presets::presets(&close) {
        let set = |frame| {
            let mut e = close.clone();
            presets::apply(&mut e, preset, crate::time::Rational::ZERO, frame);
            view(&e)
        };
        let held = preset.values.iter().find(|(id, _)| *id == "view").unwrap();
        assert_eq!(
            presets::PresetValue::Float(set(wide)),
            held.1,
            "{}",
            preset.name
        );
        assert!(preset.values.iter().any(|v| v.0 == "direction") || set(tall) > 2.0);
    }
}

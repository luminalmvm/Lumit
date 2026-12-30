#![allow(clippy::unwrap_used, clippy::panic)]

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

mod on_a_path {
    use super::super::bed::Bed;
    use super::super::ways::{self, NewPath};
    use super::*;
    use crate::expression::tests::{doc_with, driven_layer};
    use crate::expression::{ExpressionContext, OnLayer};
    use crate::model::Layer;
    use crate::time::{CompTime, Rational};
    use std::sync::Arc;

    const RUN: &[[f64; 3]] = &[[-900.0, 0.0, 0.0], [0.0, 60.0, 200.0], [900.0, 0.0, 0.0]];
    const RING: &[[f64; 3]] = &[
        [600.0, 0.0, 0.0],
        [0.0, 0.0, 600.0],
        [-600.0, 0.0, 0.0],
        [0.0, 0.0, -600.0],
        [600.0, 0.0, 0.0],
    ];

    fn keyed(values: impl Iterator<Item = f64>) -> Property {
        let key = |(k, value)| Keyframe {
            time: Rational::new(k, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        let mut p = Property::fixed(0.0);
        p.animation = Animation::Keyframed((0..).zip(values).map(key).collect());
        p
    }

    fn worn(path: &[[f64; 3]], values: &[(&str, EffectValue)]) -> Layer {
        let mut layer = driven_layer("Film", "0");
        let [x, y, z] = [0, 1, 2].map(|axis| keyed(path.iter().map(|p| p[axis])));
        let tr = &mut layer.transform;
        (tr.position_x, tr.position_y, tr.position_z) = (x, y, z);
        tr.motion_path = crate::motion_path::MotionPath::Curved;
        layer.switches.three_d = true;
        let mut e = strip(&[
            ("follow", EffectValue::Choice(1)),
            ("direction", EffectValue::Choice(1)),
        ]);
        for (id, value) in values {
            let row = e.params.iter_mut().find(|p| p.id == *id).unwrap();
            row.value = value.clone();
        }
        layer.effects = vec![e];
        layer
    }

    fn at<T>(layer: &Layer, t: f64, read: impl Fn(&EffectInstance) -> T) -> T {
        let (doc, comp) = doc_with(vec![layer.clone()]);
        let context = ExpressionContext {
            document: doc,
            comp: Some(comp),
            layer: Some(layer.id),
            comp_time: t,
            ..ExpressionContext::detached()
        };
        let _on = OnLayer::at(Arc::new(context), t);
        read(&layer.effects[0])
    }

    fn seen(layer: &Layer, t: f64) -> (Bed, Reel) {
        let bed = at(layer, t, |e| Bed::of(e, t)).unwrap();
        (bed, at(layer, t, |e| Reel::of(e, t, 60.0)))
    }

    fn film(layer: &Layer, t: f64, px: f64) -> f64 {
        let (bed, reel) = seen(layer, t);
        bed.film(px, f64::from(reel.base) + f64::from(reel.at))
    }

    #[test]
    fn a_strip_that_cannot_follow_is_the_flat_one() {
        let flat = worn(RUN, &[("follow", EffectValue::Choice(0))]);
        let want = at(&flat, 1.0, |e| {
            (Reel::of(e, 1.0, 60.0), reel::times(e, 1.0, 60.0))
        });
        assert_eq!(want.0.laps, 0);
        let mut cases = vec![worn(&RUN[..1], &[]), worn(&[[5.0; 3]; 3], &[])];
        let follows = worn(RUN, &[]);
        cases.extend((0..3).map(|k| {
            let mut layer = follows.clone();
            match k {
                0 => layer.switches.three_d = false,
                1 => layer.adjustment = true,
                _ => layer.transform.position_y.animation = Animation::Expression("0".into()),
            }
            layer
        }));
        for (k, layer) in cases.iter().enumerate() {
            let got = at(layer, 1.0, |e| {
                (Reel::of(e, 1.0, 60.0), reel::times(e, 1.0, 60.0))
            });
            assert_eq!(got, want, "{k}");
            let named = at(layer, 1.0, |e| reel::run_by(e, "width", 1.0));
            assert!(named.is_empty(), "{k}");
        }
        assert_ne!(at(&follows, 1.0, |e| Reel::of(e, 1.0, 60.0)), want.0);

        let mut twice = follows.clone();
        let mut second = follows.effects[0].clone();
        second.id = uuid::Uuid::now_v7();
        twice.effects.push(second);
        let laid = |i: usize| at(&twice, 1.0, |_| Bed::of(&twice.effects[i], 1.0).is_some());
        assert_eq!([laid(0), laid(1)], [true, false]);
    }

    #[test]
    fn film_runs_towards_the_end_of_its_path_and_keeps_its_pictures() {
        for turned in [false, true] {
            let layer = worn(
                RUN,
                &[
                    ("speed", still(2.0)),
                    ("turned", EffectValue::Bool(turned)),
                    ("width", still(120.0)),
                ],
            );
            let (bed, reel) = seen(&layer, 1.0);
            let later = bed.pitch * 2.0 * 0.5;
            let (now, then) = (film(&layer, 1.0, 300.0), film(&layer, 1.5, 300.0 + later));
            assert!((now - then).abs() < 1e-3, "{turned}: {now} {then}");
            let shown =
                |t: f64, n: f64| seen(&layer, t).1.shown(n.floor() as i64) + seen(&layer, t).1.now;
            assert_eq!(shown(1.0, now), shown(1.5, then + 1e-3));
            assert_eq!(reel.shown(5), reel.shown(5 + 32));
            assert_eq!(reel.shown(-1), reel.shown(31));
        }
    }

    #[test]
    fn no_more_than_32_pictures_are_asked_for() {
        for path in [RUN, RING] {
            for width in [20.0, 60.0, 90.0, 140.0, 300.0] {
                let layer = worn(path, &[("width", still(width)), ("step", still(1.0))]);
                let (bed, reel) = seen(&layer, 2.0);
                let asked = reel.offsets();
                assert!(asked.len() <= reel::MOST_FRAMES as usize, "{width}");
                assert_eq!(
                    at(&layer, 2.0, |e| reel::times(e, 2.0, 60.0)).len(),
                    asked.len()
                );
                for k in 0..500 {
                    let px = bed.window[0] + (bed.window[1] - bed.window[0]) * f64::from(k) / 499.0;
                    let n = bed.film(px, f64::from(reel.base) + f64::from(reel.at));
                    let near = (n - n.round()).abs() < 1e-3;
                    assert!(
                        near || asked.contains(&reel.shown(n.floor() as i64)),
                        "{width} {px}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_loop_holds_whole_frames_and_meets_itself() {
        let layer = worn(RING, &[("speed", still(0.7))]);
        let (bed, reel) = seen(&layer, 1.3);
        assert!(bed.laps > 1 && !bed.cut);
        assert!((bed.pitch * f64::from(bed.laps) - bed.ribbon.length).abs() < 1e-6);
        for n in -3..3 {
            assert_eq!(reel.shown(n), reel.shown(n + i64::from(bed.laps)));
        }
        let rows = bed.laid();
        let ends = [rows[0], rows[rows.len() - 1]];
        assert!((0..3).all(|k| (ends[0].at[k] - ends[1].at[k]).abs() < 1e-3));
    }

    #[test]
    fn film_that_flies_trails_its_layer() {
        let flies = [
            ("lay", EffectValue::Choice(1)),
            ("length", still(4.0)),
            ("speed", still(0.0)),
        ];
        for path in [RUN, RING] {
            let layer = worn(path, &flies);
            let (start, _) = seen(&layer, 0.0);
            assert!(start.window[1].abs() < 1e-6 && start.cut);
            let (bed, reel) = seen(&layer, 1.5);
            let [tail, head] = bed.window;
            assert!((head - tail - 4.0 * bed.pitch).abs() < 1e-6);
            let on = bed.ribbon.row(head).at;
            let tr = &layer.transform;
            let (x, y, z) = crate::motion_path::position(tr, 1.5, false, &|p| p.value_at(1.5));
            assert!(
                (0..3).all(|k| (on[k] - [x, y, z][k]).abs() < 40.0),
                "{on:?}"
            );
            assert_eq!(reel.offsets().len(), 4);
            assert!(bed.flight[0] < 0.0 && bed.flight[1] > 0.0);
            let slack = bed.flight[1].max(-bed.flight[0]);
            let rows = bed.laid();
            assert!((rows[0].along - tail + slack).abs() < 1e-6);
            assert!((rows[rows.len() - 1].along - head - slack).abs() < 1e-6);
            assert!(rows.windows(2).all(|w| w[0].along < w[1].along));
            let n = |t: f64| film(&layer, t, seen(&layer, t).0.window[1]);
            assert!((n(1.5) - n(0.7)).abs() < 1e-3);
        }
    }

    #[test]
    fn a_key_elsewhere_on_the_path_names_another_picture() {
        let named = |layer: &Layer| at(layer, 0.0, |e| reel::run_by(e, "width", 0.0));
        let layer = worn(RUN, &[]);
        let base = named(&layer);
        assert!(!base.is_empty());
        assert_eq!(named(&layer), base);
        let mut moved = layer.clone();
        moved.transform.position_y = keyed([0.0, 60.0, 5.0].into_iter());
        let mut rolled = layer.clone();
        rolled.transform.rotation_x = keyed([0.0, 0.0, 30.0].into_iter());
        let mut straight = layer;
        straight.transform.motion_path = Default::default();
        for other in [moved, rolled, straight] {
            assert_ne!(named(&other), base);
        }
    }

    fn done(layer: &Layer, path: NewPath) -> Layer {
        let (doc, id) = doc_with(vec![layer.clone()]);
        let comp = doc.comp(id).unwrap().clone();
        let mut effects = layer.effects.clone();
        ways::follow(&mut effects[0], &comp, Some(path));
        let mut ops = vec![ways::set_effects(id, layer, effects)];
        ops.extend(ways::lay(&doc, &comp, layer, path).unwrap());
        let mut doc = (*doc).clone();
        crate::ops::apply(&mut doc, &crate::ops::Op::Batch { ops }).unwrap();
        doc.comp(id).unwrap().layers[0].clone()
    }

    #[test]
    fn a_new_path_goes_where_it_was_drawn_under_a_parent() {
        let mut film = driven_layer("Film", "0");
        film.effects = vec![strip(&[])];
        let mut parent = driven_layer("Parent", "0");
        parent.transform.position_x = Property::fixed(700.0);
        parent.transform.rotation = Property::fixed(90.0);
        parent.transform.scale_x = Property::fixed(50.0);
        parent.transform.scale_y = Property::fixed(50.0);
        let placed = |parent: Option<&Layer>| {
            let mut film = film.clone();
            film.parent = parent.map(|l| l.id);
            let (doc, id) = doc_with(std::iter::once(film).chain(parent.cloned()).collect());
            let comp = doc.comp(id).unwrap().clone();
            let ops = ways::lay(&doc, &comp, &comp.layers[0], NewPath::Wave).unwrap();
            let mut doc = (*doc).clone();
            crate::ops::apply(&mut doc, &crate::ops::Op::Batch { ops }).unwrap();
            let doc = std::sync::Arc::new(doc);
            let comp = doc.comp(id).unwrap();
            let context = crate::model::comp_context(&doc, comp, 0.0);
            let read = crate::model::context_reader(&context, 0.0);
            let tr = &comp.layers[0].transform;
            let first = |p: &Property| p.value_at(0.0);
            let at = (
                first(&tr.position_x),
                first(&tr.position_y),
                first(&tr.position_z),
            );
            crate::model::parent_space(comp, &comp.layers[0], 0.0, &read, None)
                .map_or(at, |space| space.point(at))
        };
        let (own, under) = (placed(None), placed(Some(&parent)));
        let apart = [own.0 - under.0, own.1 - under.1];
        assert!(apart.iter().all(|v| v.abs() < 0.1), "{own:?} {under:?}");
    }

    #[test]
    fn a_new_path_runs_evenly_over_its_layer() {
        let mut fresh = driven_layer("Film", "0");
        fresh.effects = vec![strip(&[])];
        for path in NewPath::ALL {
            for (from, to) in [(30, 240), (60, 72), (60, 64)] {
                let at = |n: i64| CompTime(Rational::new(n, 60).unwrap());
                fresh.start_offset = at(12);
                (fresh.in_point, fresh.out_point) = (at(from), at(to));
                let layer = done(&fresh, path);
                assert!(layer.switches.three_d);
                assert_ne!(
                    layer.transform.material.casts_shadows,
                    crate::model::ShadowMode::Off
                );
                let Animation::Keyframed(keys) = &layer.transform.position_x.animation else {
                    panic!("{path:?}");
                };
                assert!(keys.windows(2).all(|pair| pair[0].time < pair[1].time));
                let ends = [&keys[0], &keys[keys.len() - 1]].map(|k| k.time.to_f64() * 60.0);
                assert!(
                    (ends[0] - (from - 12) as f64).abs() < 0.01,
                    "{path:?} {ends:?}"
                );
                assert!(
                    (ends[1] - (to - 13) as f64).abs() < 0.01,
                    "{path:?} {ends:?}"
                );
                let (bed, _) = seen(&layer, 0.5);
                assert_eq!(bed.ribbon.closed, path == NewPath::Loop);
                assert!((bed.ribbon.length) > 1000.0, "{path:?}");
            }
            fresh.out_point = CompTime(Rational::new(8, 1).unwrap());
            let layer = done(&fresh, path);
            let trail = crate::motion_path::Trail::of(&layer.transform, false).unwrap();
            let times = trail.times();
            let (first, last) = (times[0], times[times.len() - 1]);
            let spot = |k: u32| {
                let t = first + (last - first) * f64::from(k) / 400.0;
                let (x, y, z) =
                    crate::motion_path::position(&layer.transform, t, false, &|p| p.value_at(t));
                [x, y, z]
            };
            let steps: Vec<f64> = (1..=400)
                .map(|k| {
                    let (a, b) = (spot(k - 1), spot(k));
                    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
                })
                .collect();
            let mean = steps.iter().sum::<f64>() / 400.0;
            let even = steps.iter().all(|s| (s / mean - 1.0).abs() < 0.12);
            assert!(even, "{path:?}");
        }
    }

    #[test]
    fn a_new_path_keeps_a_width_that_was_chosen() {
        let width = |layer: &Layer| match layer.effects[0].param("width") {
            Some(EffectValue::Float(p)) => p.value_at(0.0),
            _ => 0.0,
        };
        let mut fresh = driven_layer("Film", "0");
        fresh.effects = vec![strip(&[])];
        let coil = done(&fresh, NewPath::Coil);
        let looped = done(&coil, NewPath::Loop);
        let suits = width(&coil) / NewPath::Coil.width();
        assert!((width(&looped) - NewPath::Loop.width() * suits).abs() <= 1.0);
        fresh.effects = vec![strip(&[("width", still(77.0))])];
        assert_eq!(width(&done(&fresh, NewPath::Coil)), 77.0);
    }
}

use super::*;
use crate::export::rate::{drawn, Clock};
use crate::headless::HeadlessRenderer;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind, ProjectItem};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, FrameRate, Rational};
use lumit_media::encode::ImageFormat;

const SIZE: (u32, u32) = (64, 32);

fn seconds(num: i64, den: i64) -> Rational {
    Rational::new(num, den).unwrap()
}

fn along(per_second: f64) -> Property {
    let key = |at, value| Keyframe {
        time: seconds(at, 1),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(0, 0.0), key(5, per_second * 5.0)]),
        extra: serde_json::Map::new(),
    }
}

fn effect(name: &str, row: &str, value: f64) -> EffectInstance {
    let mut effect = lumit_core::fx::builtins::instantiate(name).unwrap();
    let param = effect.params.iter_mut().find(|p| p.id == row).unwrap();
    param.value = EffectValue::Float(Property::fixed(value));
    effect
}

fn switched(mut effect: EffectInstance, row: &str) -> EffectInstance {
    let param = effect.params.iter_mut().find(|p| p.id == row).unwrap();
    param.value = EffectValue::Bool(true);
    effect
}

fn wearing(effect: EffectInstance) -> Scene {
    scene(|layer, comp| {
        let mut layer = nested(layer, comp);
        layer.switches.motion_blur = false;
        layer.effects.push(effect);
        layer
    })
}

fn grouped(effect: EffectInstance) -> Scene {
    use lumit_core::fx::effects::grade_group::{reference, Part};
    let id = Uuid::now_v7();
    let mut scene = wearing(reference(id, Part::Pre).unwrap());
    let groups = &mut Arc::make_mut(&mut scene.doc).grade_groups;
    groups.push(lumit_core::grade::groups::GradeGroup {
        id,
        name: String::new(),
        pre: vec![effect],
        post: Vec::new(),
        shared: false,
    });
    scene
}

fn change(doc: &mut Arc<Document>, id: Uuid, edit: impl FnOnce(&mut Composition)) {
    edit(Arc::make_mut(doc).comp_mut(id).unwrap());
}

struct Scene {
    doc: Arc<Document>,
    inner: Uuid,
    main: Uuid,
}

fn scene(layer: impl FnOnce(Layer, Uuid) -> Layer) -> Scene {
    let (mut doc, inner) = solid_doc(SIZE.0, SIZE.1);
    change(&mut doc, inner, |comp| {
        comp.motion_blur.enabled = true;
        let layer = &mut comp.layers[0];
        layer.transform.scale_x = Property::fixed(25.0);
        layer.transform.scale_y = Property::fixed(50.0);
        layer.transform.position_x = along(190.0);
        layer.switches.motion_blur = true;
    });
    let mut parent = doc.comp(inner).unwrap().clone();
    let main = Uuid::now_v7();
    parent.id = main;
    parent.layers[0].id = Uuid::now_v7();
    parent.layers = vec![layer(parent.layers.remove(0), inner)];
    Arc::make_mut(&mut doc)
        .items
        .push(ProjectItem::Composition(parent.into()));
    Scene { doc, inner, main }
}

fn nested(mut layer: Layer, comp: Uuid) -> Layer {
    layer.kind = LayerKind::Precomp { comp };
    layer.transform = lumit_core::model::TransformGroup {
        position_y: along(60.0),
        ..Default::default()
    };
    layer
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let row = |layer: Layer, comp| {
        let mut layer = nested(layer, comp);
        let (start, end) = (seconds(0, 1), seconds(4, 1));
        let clip = Clip::new(ClipSource::Comp(comp), start, end, start, end);
        layer.kind = LayerKind::Sequence {
            clips: vec![clip].into(),
        };
        layer
    };
    vec![
        ("a layer", scene(|layer, _| layer)),
        ("a composition", scene(nested)),
        ("a clip", scene(row)),
        (
            "a retimed composition",
            scene(|layer, comp| {
                let mut layer = nested(layer, comp);
                layer.retime = Some(along(0.7));
                layer
            }),
        ),
        (
            "a collapsed composition",
            scene(|layer, comp| {
                let mut layer = nested(layer, comp);
                layer.switches.collapse = true;
                layer
            }),
        ),
        (
            "a smoothed composition",
            scene(|layer, comp| {
                let mut layer = nested(layer, comp);
                layer.interpolation = lumit_core::retime::Interpolation::Flow(Default::default());
                layer
            }),
        ),
        (
            "a blurring effect",
            wearing(effect("accumulation_mb", "shutter_angle", 300.0)),
        ),
        (
            "a blur on every layer",
            wearing(switched(
                effect("accumulation_mb", "samples", 4.0),
                "force_all",
            )),
        ),
        (
            "a blur in a group",
            grouped(effect("accumulation_mb", "shutter_angle", 300.0)),
        ),
        (
            "a measured blur",
            wearing(effect("motion_blur", "shutter_angle", 180.0)),
        ),
        (
            "a slowed composition",
            wearing(switched(effect("timewarp", "speed", 50.0), "motion_blur")),
        ),
        ("an echo", wearing(effect("echo", "echoes", 3.0))),
        (
            "a stepped layer",
            scene(|layer, comp| {
                let mut layer = nested(layer, comp);
                layer.effects.push(effect("posterize_time", "rate", 10.0));
                layer
            }),
        ),
    ]
}

fn at_rate(scene: &Scene, fps: f64, range: (usize, usize)) -> (Arc<Document>, Option<Clock>) {
    let mut wanted = spec(ExportFormat::Images(ImageFormat::Png), SIZE.0, SIZE.1);
    wanted.fps = Some(fps);
    wanted.range = Some(range);
    let clock = frame::Span::of(scene.doc.comp(scene.main).unwrap(), &wanted).clock;
    let paced = drawn(&scene.doc, scene.main, &wanted);
    (paced.unwrap_or(scene.doc.clone()), clock)
}

fn set_to(scene: &Scene, fps: u32) -> Arc<Document> {
    let mut doc = scene.doc.clone();
    change(&mut doc, scene.main, |comp| {
        comp.frame_rate = FrameRate::new(fps, 1).unwrap();
    });
    doc
}

fn draw(
    r: &mut HeadlessRenderer,
    (doc, clock): (&Arc<Document>, Option<Clock>),
    comp: Uuid,
    frames: impl Iterator<Item = u64>,
) -> Vec<Vec<u8>> {
    r.keep_time(clock);
    let quality = crate::plan::Quality::default();
    let drawn = frames
        .map(|n| r.render_preview(doc, comp, n, quality, 1.0).unwrap().0)
        .collect();
    r.keep_time(None);
    drawn
}

#[test]
fn a_faster_or_slower_export_matches_the_composition_set_to_that_rate() {
    for (name, scene) in scenes() {
        for (fps, range, first, count) in [(60, (1, 5), 2, 8), (24, (0, 10), 0, 8)] {
            let (doc, clock) = at_rate(&scene, f64::from(fps), range);
            let export = (&doc, clock);
            let viewer = (&scene.doc, None);
            let own = range.0 as u64..range.1 as u64;
            let mut each = Vec::new();
            for viewer_first in [true, false] {
                let Ok(mut r) = HeadlessRenderer::shared() else {
                    lumit_gpu::no_adapter();
                    return;
                };
                let before = viewer_first.then(|| draw(&mut r, viewer, scene.main, own.clone()));
                let file = draw(&mut r, export, scene.main, 0..count);
                let seen = before.unwrap_or_else(|| draw(&mut r, viewer, scene.main, own.clone()));
                each.push((file, seen));
            }
            let set = set_to(&scene, fps);
            let Ok(mut r) = HeadlessRenderer::shared() else {
                return;
            };
            let want = draw(&mut r, (&set, None), scene.main, first..first + count);
            assert!(each[0] == each[1], "{name} at {fps}: the order drawn in");
            for (n, (got, want)) in each[0].0.iter().zip(&want).enumerate() {
                assert!(got == want, "{name} at {fps}: frame {n}");
            }
            if name != "a stepped layer" {
                let mut moved = want.windows(2);
                assert!(moved.all(|w| w[0] != w[1]), "{name} at {fps} moves");
            }
            if fps == 60 && name == "a layer" {
                assert!(each[0].0[2] != each[0].1[1], "a shorter shutter");
            }
        }
    }
}

#[test]
fn every_second_frame_at_twice_the_rate_is_the_viewers_without_blur() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut scene = scene(nested);
    for id in [scene.inner, scene.main] {
        change(&mut scene.doc, id, |comp| comp.motion_blur.enabled = false);
    }
    let (doc, clock) = at_rate(&scene, 60.0, (1, 5));
    let seen = draw(&mut r, (&scene.doc, None), scene.main, 1..5);
    let file = draw(&mut r, (&doc, clock), scene.main, 0..8);
    for (n, seen) in seen.iter().enumerate() {
        assert!(file[2 * n] == *seen, "frame {n}");
        assert!(file[2 * n + 1] != *seen, "frame {n} and a half");
    }
}

#[test]
fn what_counts_frames_counts_the_compositions() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let scene = scene(|mut layer, _| {
        layer.switches.motion_blur = false;
        layer
            .transform
            .position_x
            .set_animation(Animation::Expression(
                "(time * comp_fps + 0.001).floor() * 6.0".into(),
            ));
        layer
    });
    let (doc, clock) = at_rate(&scene, 60.0, (1, 5));
    let seen = draw(&mut r, (&scene.doc, None), scene.main, 1..5);
    let file = draw(&mut r, (&doc, clock), scene.main, 0..8);
    assert!(seen[0] != seen[1]);
    for (n, frame) in file.iter().enumerate() {
        assert!(*frame == seen[n / 2], "frame {n}");
    }
}

#[test]
fn a_timecode_counts_the_compositions_frames() {
    use lumit_core::text::number::{NumberFormat, TextNumber};
    let scene = scene(nested);
    let (doc, clock) = at_rate(&scene, 60.0, (0, 5));
    let number = TextNumber {
        format: NumberFormat::Timecode,
        value: along(30.0),
        ..TextNumber::start("")
    };
    let comp = scene.doc.comp(scene.main).unwrap();
    let said = |n: u64| {
        number.text_in(&lumit_core::expression::ExpressionContext {
            document: doc.clone(),
            comp: Some(scene.main),
            layer: None,
            comp_time: Clock::moment(clock, comp, n),
            current_depth: 0,
            inputs: None,
        })
    };
    for n in 0..120 {
        let frame = n / 2;
        let want = format!("00:00:{:02}:{:02}", frame / 30, frame % 30);
        assert_eq!(said(n), want, "frame {n}");
    }
}

#[test]
fn physical_particles_move_on_every_written_frame() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut both = |rows: Option<&[(&str, f64)]>, blurred: bool| {
        let (mut doc, main) = solid_doc(160, 90);
        change(&mut doc, main, |comp| {
            comp.motion_blur.enabled = blurred;
            comp.layers[0].switches.motion_blur = blurred;
            let made = lumit_core::fx::builtins::instantiate_for_raster("particulate", 160.0, 90.0);
            let mut made = made.unwrap();
            for (row, value) in rows.unwrap_or_default() {
                let param = made.params.iter_mut().find(|p| p.id == *row).unwrap();
                param.value = EffectValue::Float(Property::fixed(*value));
            }
            comp.layers[0].effects.extend(rows.map(|_| made));
        });
        let scene = Scene {
            doc,
            inner: main,
            main,
        };
        let (doc, clock) = at_rate(&scene, 60.0, (15, 18));
        let seen = draw(&mut r, (&scene.doc, None), main, 15..18);
        let file = draw(&mut r, (&doc, clock), main, 0..6);
        (seen, file)
    };
    let apart = |a: &[u8], b: &[u8]| -> f64 {
        let each = a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b)));
        each.sum()
    };
    let bare = both(None, false).0.remove(0);
    let cases: [(&[(&str, f64)], bool); 3] =
        [(&[], false), (&[], true), (&[("persistence", 60.0)], true)];
    for (rows, blurred) in cases {
        let (seen, file) = both(Some(rows), blurred);
        let case = format!("{rows:?} blurred {blurred}");
        assert!(file.windows(2).all(|w| w[0] != w[1]), "{case}");
        for (n, seen) in seen.iter().enumerate() {
            let share = apart(&file[2 * n], &bare) / apart(seen, &bare);
            assert!((0.8..1.25).contains(&share), "{case}: {share}");
            assert_eq!(file[2 * n] == *seen, !blurred, "{case} frame {n}");
        }
    }

    let mut ribbon = |length| both(Some(&[("ribbon_length", length)]), false).1;
    let (with, without) = (ribbon(14.0), ribbon(0.0));
    let ribbons: Vec<Vec<u8>> = with
        .iter()
        .zip(&without)
        .map(|(a, b)| a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).collect())
        .collect();
    let moved: Vec<f64> = ribbons.windows(2).map(|w| apart(&w[0], &w[1])).collect();
    let most = moved.iter().copied().fold(0.0, f64::max);
    assert!(moved.iter().all(|m| *m > 0.3 * most), "{moved:?}");
}

#[test]
fn every_written_frame_has_its_exact_time() {
    let (doc, id) = solid_doc(16, 16);
    let mut comp = doc.comp(id).unwrap().clone();
    let hours = seconds(6 * 3600, 1);
    comp.duration.0 = hours;
    for (own, out) in [
        ((30_000, 1001), (60_000, 1001)),
        ((24_000, 1001), (25, 1)),
        ((24_000, 1001), (24, 1)),
        ((60, 1), (24, 1)),
        ((25, 1), (30_000, 1001)),
    ] {
        comp.frame_rate = FrameRate::new(own.0, own.1).unwrap();
        let out = FrameRate::new(out.0, out.1).unwrap();
        let mut wanted = spec(ExportFormat::Images(ImageFormat::Png), 16, 16);
        wanted.fps = Some(out.fps());
        wanted.range = Some((101, frame_span(&comp, &wanted).1));
        let span = frame::Span::of(&comp, &wanted);
        let clock = span.clock.unwrap();
        let start = comp.frame_rate.time_of_frame(101).unwrap().0;
        let mut on_the_grid = 0;
        for n in 0..span.total {
            let exact = out.time_of_frame(n as i64).unwrap().0;
            let exact = exact.checked_add(start).unwrap();
            assert_eq!(clock.exact(n as u64), exact);
            let frame = comp.frame_rate.frame_at(CompTime(exact)) as u64;
            let t = span.time(n, &comp);
            let (from, to) = (
                comp.frame_rate.seconds_at(frame),
                comp.frame_rate.seconds_at(frame + 1),
            );
            assert!(from <= t && t < to, "{own:?} {out:?} frame {n}");
            on_the_grid += usize::from(from == t);
        }
        assert!(span.time(0, &comp) == comp.frame_rate.seconds_at(101));
        let end = comp.frame_rate.seconds_at(span.end as u64);
        let last = span.time(span.total - 1, &comp);
        assert!(last < end && end - last <= 1.5 / out.fps(), "{last} {end}");
        assert!(on_the_grid > 0);
    }
}

#[test]
fn a_layer_starts_and_ends_on_its_own_frames() {
    let (mut doc, id) = solid_doc(16, 16);
    let rate = FrameRate::new(24_000, 1001).unwrap();
    change(&mut doc, id, |comp| {
        comp.frame_rate = rate;
        comp.layers[0].in_point = rate.time_of_frame(9).unwrap();
        comp.layers[0].out_point = rate.time_of_frame(17).unwrap();
    });
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let drawn = draw(&mut r, (&doc, None), id, [8, 9, 16, 17].into_iter());
    let lit: Vec<_> = drawn.iter().map(|frame| frame[0] > 0).collect();
    assert_eq!(lit, [false, true, true, false]);
}

#[test]
fn a_file_at_another_rate_holds_a_frame_for_each_of_its_times() {
    let scene = scene(nested);
    let dir = tempfile::tempdir().unwrap();
    let write = |doc: &Arc<Document>, name: &str, fps: Option<f64>, range| {
        let path = dir.path().join(name).join("shot.png");
        std::fs::create_dir(dir.path().join(name)).unwrap();
        let mut wanted = spec(ExportFormat::Images(ImageFormat::Png), SIZE.0, SIZE.1);
        wanted.fps = fps;
        wanted.range = Some(range);
        run_now(doc, scene.main, &path, &wanted).map(|done| {
            done.unwrap();
            (1..)
                .map_while(|n| {
                    std::fs::read(lumit_media::encode::sequence_frame_path(&path, n)).ok()
                })
                .collect::<Vec<_>>()
        })
    };
    let Some(file) = write(&scene.doc, "file", Some(60.0), (3, 9)) else {
        return;
    };
    let set = write(&set_to(&scene, 60), "set", None, (6, 18)).unwrap();
    assert_eq!(file.len(), 12);
    assert!(file == set);

    let path = dir.path().join("loop.gif");
    let mut wanted = spec(ExportFormat::Gif, SIZE.0, SIZE.1);
    wanted.range = Some((0, 30));
    let fast = set_to(&scene, 60);
    run_now(&fast, scene.main, &path, &wanted).unwrap().unwrap();
    let index = lumit_media::index::build_frame_index(&path).unwrap();
    assert_eq!(index.frame_count(), 25);
}

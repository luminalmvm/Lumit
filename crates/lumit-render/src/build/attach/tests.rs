use std::sync::Arc;

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::camera_options::CameraOptions;
use lumit_core::edits::{base_layer, new_comp_ops, CompSettings};
use lumit_core::expression::ExpressionContext;
use lumit_core::model::{Composition, Document, Layer, LayerKind};
use lumit_core::ops::{apply, Op};
use lumit_core::orient::Orient;
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::Rational;
use lumit_core::tracking::surface::Picture;
use lumit_core::tracking::{source_at, span, Follow, Mark, Seen, TrackPoint};
use uuid::Uuid;

use super::{attach_ops, follow_from, parent_ops, pin_ops, without_points};
use crate::placement::world_placement;

fn point(path: impl Fn(f64) -> Mark) -> TrackPoint {
    let mut point = TrackPoint {
        id: Uuid::now_v7(),
        name: "luminal".into(),
        colour: 0,
        half: 15.0,
        reach: 40.0,
        source: Uuid::nil(),
        fps: 30.0,
        frames: 60,
        path: Default::default(),
        extra: Default::default(),
    };
    for n in 0..60 {
        point.path.set(n, Seen::key(path(n as f64)));
    }
    point
}

fn shot(points: Vec<TrackPoint>) -> (Arc<Document>, Uuid, Uuid, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        frame_rate: lumit_core::time::FrameRate::new(30, 1).unwrap(),
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let long = doc.comp(comp).unwrap().duration.0;
    let put = |l: &mut Layer, x: f64, y: f64, scale: f64, turn: f64| {
        l.transform.position_x = Property::fixed(x);
        l.transform.position_y = Property::fixed(y);
        l.transform.scale_x = Property::fixed(scale);
        l.transform.scale_y = Property::fixed(scale);
        l.transform.rotation = Property::fixed(turn);
    };
    let file = LayerKind::Footage {
        item: Uuid::now_v7(),
    };
    let mut rig = base_layer("rig".into(), LayerKind::Null, long, Default::default());
    put(&mut rig, 300.0, 40.0, 50.0, 20.0);
    let mut lake = base_layer("lake".into(), file, long, Default::default());
    put(&mut lake, 100.0, 80.0, 150.0, 0.0);
    (lake.parent, lake.tracking.points) = (Some(rig.id), points);
    let mut title = base_layer("stella".into(), LayerKind::Null, long, Default::default());
    put(&mut title, 420.0, 200.0, 80.0, 10.0);
    let (lake_id, title_id) = (lake.id, title.id);
    for layer in [title, lake, rig] {
        let add = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(&mut doc, &add).unwrap();
    }
    (Arc::new(doc), comp, lake_id, title_id)
}

fn on_comp(doc: &Arc<Document>, comp: Uuid, layer: Uuid, t: f64, at: [f32; 2]) -> [f32; 2] {
    let c: &Composition = doc.comp(comp).unwrap();
    let l = c.layers.iter().find(|l| l.id == layer).unwrap();
    let context = Arc::new(ExpressionContext {
        document: doc.clone(),
        comp: Some(comp),
        layer: Some(layer),
        comp_time: t,
        current_depth: 0,
        inputs: None,
    });
    let m = glam::Mat4::from_cols_array_2d(&world_placement(c, l, t, context));
    let p = m * glam::vec4(at[0], at[1], 0.0, 1.0);
    [p.x / p.w, p.y / p.w]
}

fn with(doc: &Arc<Document>, ops: Vec<Op>) -> Arc<Document> {
    let mut doc = (**doc).clone();
    let undo = apply(&mut doc, &Op::Batch { ops: ops.clone() }).unwrap();
    let mut back = doc.clone();
    apply(&mut back, &undo).unwrap();
    apply(&mut back, &Op::Batch { ops }).unwrap();
    assert_eq!(back, doc);
    Arc::new(doc)
}

fn near(a: [f32; 2], b: [f32; 2]) {
    let off = (a[0] - b[0]).hypot(a[1] - b[1]);
    assert!(off < 0.02, "{a:?} is not {b:?}");
}

#[test]
fn a_layer_rides_on_its_points_and_stays_put_when_it_is_let_go() {
    let one = point(|n| Mark::at([200.0 + 4.0 * n, 120.0 + n]));
    let two = point(|n| {
        let (sin, cos) = (0.02 * n).sin_cos();
        let far = 90.0 * (1.0 + 0.01 * n);
        Mark::at([200.0 + 4.0 * n + far * cos, 120.0 + n + far * sin])
    });
    let ids = [one.id, two.id];
    let (doc, comp, lake, title) = shot(vec![one.clone(), two]);
    let (then, later) = (10.0 / 30.0, 25.0 / 30.0);
    let corners = [[0.0, 0.0], [60.0, -35.0]];
    let seen = |doc: &Arc<Document>, t| corners.map(|c| on_comp(doc, comp, title, t, c));

    let follow = follow_from(
        doc.comp(comp).unwrap(),
        lake,
        Follow::on(ids.to_vec(), [true; 3]),
        then,
    );
    let was = seen(&doc, then);
    let held = with(
        &doc,
        attach_ops(&doc, (comp, title), Some(lake), follow, then),
    );
    let now = seen(&held, then);
    near(was[0], now[0]);
    near(was[1], now[1]);

    let mark = |t: f64| {
        let at = one.path.at(t * 30.0).unwrap().at;
        on_comp(&held, comp, lake, t, [at[0] as f32, at[1] as f32])
    };
    let apart = |t: f64, k: usize| {
        let (p, m) = (seen(&held, t)[k], mark(t));
        (p[0] - m[0], p[1] - m[1])
    };
    let grown = 1.25 / 1.1;
    let turned = (0.02_f32 * 15.0).sin_cos();
    for k in 0..2 {
        let ((x, y), (u, v)) = (apart(then, k), apart(later, k));
        near(
            [u, v],
            [
                grown * (turned.1 * x - turned.0 * y),
                grown * (turned.0 * x + turned.1 * y),
            ],
        );
    }

    let mut moved = (*held).clone();
    let layers = &mut moved.comp_mut(comp).unwrap().layers;
    let row = layers.iter_mut().find(|l| l.id == lake).unwrap();
    for point in &mut row.tracking.points {
        point.path.shift([20.0, 0.0]);
    }
    let moved = seen(&Arc::new(moved), then);
    let turned = 20.0_f64.to_radians();
    let by = [15.0 * turned.cos() as f32, 15.0 * turned.sin() as f32];
    near(moved[0], [was[0][0] + by[0], was[0][1] + by[1]]);

    let there = seen(&held, later);
    let freed = with(&held, parent_ops(&held, comp, title, None, later));
    near(there[0], seen(&freed, later)[0]);
    near(there[1], seen(&freed, later)[1]);
    near(there[1], seen(&freed, then)[1]);

    let left = with(&held, without_points(&held, (comp, lake), &ids[1..], later));
    near(there[1], seen(&left, later)[1]);
    let none = with(&left, without_points(&left, (comp, lake), &ids[..1], later));
    near(there[1], seen(&none, later)[1]);
    let row = none
        .comp(comp)
        .unwrap()
        .layers
        .iter()
        .find(|l| l.id == title);
    assert!(row.is_some_and(|l| l.parent.is_none() && l.tracking.is_empty()));
}

#[test]
fn place_turn_and_size_are_each_taken_or_left() {
    let one = point(|n| Mark::at([200.0 + 4.0 * n, 120.0 + n]));
    let two = point(|n| {
        let (sin, cos) = (0.02 * n).sin_cos();
        let far = 90.0 * (1.0 + 0.01 * n);
        Mark::at([200.0 + 4.0 * n + far * cos, 120.0 + n + far * sin])
    });
    let three = point(|n| Mark::at([200.0 + 4.0 * n, 120.0 + n]));
    let ids = [one.id, two.id, three.id];
    let (doc, comp, lake, title) = shot(vec![one, two, three]);
    let (then, later) = (10.0 / 30.0, 25.0 / 30.0);
    let free = on_comp(&doc, comp, title, later, [0.0, 0.0]);
    for picked in [&ids[..2], &ids[..]] {
        for mix in 0..8 {
            let on = [mix & 1 != 0, mix & 2 != 0, mix & 4 != 0];
            let follow = Follow::on(picked.to_vec(), on);
            let follow = follow_from(doc.comp(comp).unwrap(), lake, follow, then);
            let ops = attach_ops(&doc, (comp, title), Some(lake), follow, then);
            let held = with(&doc, ops);
            let seen = |t, at| on_comp(&held, comp, title, t, at);
            let arm = |t| {
                let (o, x) = (seen(t, [0.0, 0.0]), seen(t, [50.0, 0.0]));
                let (x, y) = (x[0] - o[0], x[1] - o[1]);
                (x.hypot(y), y.atan2(x).to_degrees())
            };
            let (was, now) = (arm(then), arm(later));
            near(
                seen(then, [0.0, 0.0]),
                on_comp(&doc, comp, title, then, [0.0, 0.0]),
            );
            let [place, turn, size] = on;
            let moved = seen(later, [0.0, 0.0]);
            let off = (moved[0] - free[0]).hypot(moved[1] - free[1]);
            assert_eq!(off > 1.0, place, "{on:?} moved {off}");
            let turned = if turn { 0.3_f32.to_degrees() } else { 0.0 };
            assert!(
                (now.1 - was.1 - turned).abs() < 0.01,
                "{on:?} {was:?} {now:?}"
            );
            let grown = if size { 1.25 / 1.1 } else { 1.0 };
            assert!(
                (now.0 / was.0 - grown).abs() < 1e-3,
                "{on:?} {was:?} {now:?}"
            );
            let freed = with(&held, parent_ops(&held, comp, title, None, later));
            near(
                on_comp(&freed, comp, title, later, [50.0, 0.0]),
                seen(later, [50.0, 0.0]),
            );
        }
    }
}

#[test]
fn a_moving_layer_keeps_its_path_when_its_turn_and_size_are_let_go() {
    let one = point(|n| Mark::at([200.0 + 4.0 * n, 120.0 + n]));
    let two = point(|n| {
        let (sin, cos) = (0.02 * n).sin_cos();
        let far = 90.0 * (1.0 + 0.01 * n);
        Mark::at([200.0 + 4.0 * n + far * cos, 120.0 + n + far * sin])
    });
    let ids = [one.id, two.id];
    let (shot, comp, lake, title) = shot(vec![one, two]);
    let (then, later) = (10.0 / 30.0, 25.0 / 30.0);
    let keyed = |from: f64, to: f64| {
        let key = |s: i64, value: f64| Keyframe {
            time: Rational::new(s, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        Property {
            animation: Animation::Keyframed(vec![key(0, from), key(2, to)]),
            ..Property::fixed(0.0)
        }
    };
    let camera = |two_node| LayerKind::Camera {
        zoom: Property::fixed(800.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(CameraOptions {
            two_node,
            ..CameraOptions::fresh(800.0, (500.0, 250.0, 300.0))
        }),
    };
    let (go, stay) = ([700.0, 350.0, -100.0], [200.0, 150.0, -400.0]);
    for (kind, three_d, orient, to, parts) in [
        (LayerKind::Null, false, Orient::Off, go, 3),
        (LayerKind::Null, false, Orient::AlongPath, go, 3),
        (LayerKind::Null, true, Orient::Off, go, 4),
        (LayerKind::Null, true, Orient::AlongPath, go, 4),
        (LayerKind::Null, true, Orient::TowardsCamera, go, 4),
        (camera(false), true, Orient::Off, go, 4),
        (camera(true), true, Orient::Off, stay, 4),
        (camera(true), true, Orient::Off, go, 1),
    ] {
        let eye = matches!(kind, LayerKind::Camera { .. });
        let what = format!("3D {three_d}, a camera {eye}, {orient:?}");
        let mut doc = (*shot).clone();
        let layers = &mut doc.comp_mut(comp).unwrap().layers;
        let row = layers.iter_mut().find(|l| l.id == title).unwrap();
        (row.kind, row.switches.three_d) = (kind, three_d);
        let tr = &mut row.transform;
        (tr.position_x, tr.position_y) = (keyed(200.0, to[0]), keyed(150.0, to[1]));
        tr.orient = orient;
        if three_d {
            (tr.position_z, tr.rotation_x) = (keyed(-400.0, to[2]), Property::fixed(15.0));
            (tr.orientation[1], tr.scale_z) = (Property::fixed(20.0), Property::fixed(80.0));
        }
        let under = layers.iter_mut().find(|l| l.id == lake).unwrap();
        under.transform.scale_x = Property::fixed(200.0);
        under.transform.scale_y = Property::fixed(200.0);
        let doc = Arc::new(doc);
        let look = |doc: &Arc<Document>, t: f64| {
            let c = doc.comp(comp).unwrap();
            if eye {
                let pose = c.camera_pose(t).unwrap();
                let [x, y, z] = lumit_core::camera::axes(pose.rotation_deg);
                return [pose.position, x, y, z].map(|v| [v.0, v.1, v.2]);
            }
            let l = c.layers.iter().find(|l| l.id == title).unwrap();
            let context = Arc::new(ExpressionContext {
                document: doc.clone(),
                comp: Some(comp),
                layer: Some(title),
                comp_time: t,
                current_depth: 0,
                inputs: None,
            });
            let m = world_placement(c, l, t, context);
            [3, 0, 1, 2].map(|k| [0, 1, 2].map(|i| f64::from(m[k][i])))
        };
        let same = |a: [[f64; 3]; 4], b: [[f64; 3]; 4], parts: usize| {
            for (a, b) in a.iter().zip(&b).take(parts) {
                let off: f64 = a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum();
                assert!(off < 0.01, "{what}: {a:?} is not {b:?}");
            }
        };
        let follow = |on: [bool; 3], t| {
            let follow = Follow::on(ids.to_vec(), on);
            follow_from(shot.comp(comp).unwrap(), lake, follow, t)
        };
        let on = follow([false, true, true], then);
        let held = with(&doc, attach_ops(&doc, (comp, title), Some(lake), on, then));
        assert!(look(&held, later) != look(&held, then), "{what}");
        let less = |on| attach_ops(&held, (comp, title), Some(lake), follow(on, later), later);
        for (apart, ops) in [
            (false, parent_ops(&held, comp, title, None, later)),
            (true, less([false, true, false])),
            (true, less([false, false, true])),
            (true, less([false, false, false])),
            (false, without_points(&held, (comp, lake), &ids, later)),
        ] {
            let moved = |op: &Op| {
                use lumit_core::model::TransformProp as P;
                let Op::SetTransformProperty { prop, .. } = op else {
                    return false;
                };
                matches!(prop, P::PositionX | P::PositionY | P::PositionZ)
            };
            assert!(!apart || !ops.iter().any(moved), "{what}: {ops:?}");
            let freed = with(&held, ops);
            same(look(&held, later), look(&freed, later), parts);
            for t in [0.0, then, 1.5, 2.0] {
                same(look(&held, t), look(&freed, t), 1);
            }
        }
    }
}

#[test]
fn a_layer_stays_on_its_point_through_cuts_and_a_resized_clip() {
    let boat = Uuid::now_v7();
    let mut mark = point(|n| Mark::at([240.0 + 2.0 * n, 130.0 - n]));
    mark.source = boat;
    let id = mark.id;
    let (doc, comp, lake, title) = shot(vec![mark.clone()]);
    let mut doc = (*doc).clone();
    let at = |n: i64| Rational::new(n, 30).unwrap();
    let cut = |source, from: i64, place: i64, long: i64| {
        let source = ClipSource::Footage(source);
        Clip::new(source, at(from), at(from + long), at(place), at(long))
    };
    let mut small = cut(boat, 10, 20, 20);
    let mut picture = PicturePlacement::new((400.0, 200.0), (200.0, 100.0), Sizing::Fit);
    picture.transform.position_x = Property::fixed(130.0);
    small.placement = Some(Box::new(picture));
    let clips = vec![cut(boat, 0, 0, 10), cut(Uuid::now_v7(), 0, 10, 10), small];
    let layers = &mut doc.comp_mut(comp).unwrap().layers;
    let row = layers.iter_mut().find(|l| l.id == lake).unwrap();
    row.kind = LayerKind::Sequence {
        clips: clips.into(),
    };
    let c = doc.comp(comp).unwrap();
    let row = c.layers.iter().find(|l| l.id == lake).unwrap();
    mark.path = Default::default();
    mark.path.place(5, Mark::at([250.0, 125.0]));
    assert_eq!(span(c, row, &mark), (0, 29));
    assert_eq!(source_at(row, 0.1), Some(boat));
    assert!(source_at(row, 0.5).is_some_and(|other| other != boat));

    let doc = Arc::new(doc);
    let then = 5.0 / 30.0;
    let on = on_comp(&doc, comp, lake, then, [250.0, 125.0]);
    let mut set = (*doc).clone();
    let layers = &mut set.comp_mut(comp).unwrap().layers;
    let stella = layers.iter_mut().find(|l| l.id == title).unwrap();
    stella.transform.position_x = Property::fixed(f64::from(on[0]));
    stella.transform.position_y = Property::fixed(f64::from(on[1]));
    let doc = Arc::new(set);
    let follow = follow_from(
        doc.comp(comp).unwrap(),
        lake,
        Follow::on(vec![id], [true, false, false]),
        then,
    );
    let held = with(
        &doc,
        attach_ops(&doc, (comp, title), Some(lake), follow, then),
    );
    near(on_comp(&held, comp, title, then, [0.0, 0.0]), on);
    for (frame, shown) in [(8.0, 8.0), (20.0, 10.0), (33.0, 23.0)] {
        let source = [240.0 + 2.0 * shown, 130.0 - shown];
        let layer = if frame < 10.0 {
            source
        } else {
            [
                (source[0] - 200.0) * 0.5 + 130.0,
                (source[1] - 100.0) * 0.5 + 50.0,
            ]
        };
        let t = frame / 30.0;
        let point = on_comp(&held, comp, lake, t, layer.map(|v| v as f32));
        near(on_comp(&held, comp, title, t, [0.0, 0.0]), point);
    }
}

#[test]
fn a_pinned_layer_fills_its_surface_and_stays_there_when_it_is_let_go() {
    let quad = |n: f64| {
        let far = 3.0 * n;
        [
            [120.0 + far, 60.0],
            [300.0 + far, 90.0 - 0.5 * n],
            [280.0 + 1.2 * far, 210.0 + n],
            [110.0 + far, 240.0],
        ]
    };
    let wall = point(|n| Mark::on(quad(n), 80.0, 0.0));
    let (flat, comp, lake, title) = shot(vec![wall.clone()]);
    let (then, later) = (10.0 / 30.0, 25.0 / 30.0);
    let rect = [-20.0, 10.0, 160.0, 90.0];
    let corner = |u: f32, v: f32| [-20.0 + 160.0 * u, 10.0 + 90.0 * v];
    let four = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v)| corner(u, v));

    let mut deep = (*flat).clone();
    for layer in &mut deep.comp_mut(comp).unwrap().layers {
        layer.switches.three_d = layer.id != lake || layer.tracking.points.len() == 1;
        if layer.id == lake {
            layer.transform.position_z = Property::fixed(300.0);
            layer.transform.rotation_y = Property::fixed(25.0);
        }
        if layer.id == title {
            layer.transform.rotation_x = Property::fixed(40.0);
        }
    }
    for doc in [flat, Arc::new(deep)] {
        let c = doc.comp(comp).unwrap();
        let three_d = c.layers.iter().any(|l| l.id == lake && l.switches.three_d);
        let seen = |doc: &Arc<Document>, t: f64| {
            quad(t * 30.0).map(|[x, y]| {
                let c = doc.comp(comp).unwrap();
                let l = c.layers.iter().find(|l| l.id == lake).unwrap();
                let context = lumit_core::model::comp_context(doc, c, t);
                let m = glam::Mat4::from_cols_array_2d(&world_placement(c, l, t, context));
                let p = m * glam::vec4(x as f32, y as f32, 0.0, 1.0);
                if !three_d {
                    return [p.x, p.y];
                }
                let (w, h) = (f64::from(c.width), f64::from(c.height));
                let pose = lumit_core::camera::default_pose(w, h);
                let at = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
                let ((x, y), ahead) = lumit_core::camera::project(&pose, w, h, at);
                assert!(ahead);
                [x as f32, y as f32]
            })
        };
        let picture = Picture { rect, fill: true };
        let ops = pin_ops(&doc, (comp, title), (lake, wall.id), picture, then).unwrap();
        let held = with(&doc, ops);
        let now = |doc: &Arc<Document>, t| four.map(|c| on_comp(doc, comp, title, t, c));
        for t in [0.0, then, later] {
            for (a, b) in now(&held, t).into_iter().zip(seen(&held, t)) {
                near(a, b);
            }
        }

        let middle = |doc: &Arc<Document>| on_comp(doc, comp, title, later, corner(0.5, 0.5));
        let wide = |doc: &Arc<Document>| {
            let (a, b) = (corner(0.45, 0.5), corner(0.55, 0.5));
            let (a, b) = (
                on_comp(doc, comp, title, later, a),
                on_comp(doc, comp, title, later, b),
            );
            (b[0] - a[0], b[1] - a[1])
        };
        for ops in [
            parent_ops(&held, comp, title, None, later),
            without_points(&held, (comp, lake), &[wall.id], later),
        ] {
            let freed = with(&held, ops);
            near(middle(&held), middle(&freed));
            let (a, b) = (wide(&held), wide(&freed));
            assert!(
                (a.0 - b.0).hypot(a.1 - b.1) < 0.01 * a.0.hypot(a.1),
                "{a:?} {b:?}"
            );
            let c = freed.comp(comp).unwrap();
            let row = c.layers.iter().find(|l| l.id == title).unwrap();
            assert!(row.parent.is_none() && row.tracking.is_empty() && !row.switches.three_d);
        }
    }
}

fn on_a_wall(turn: f64) -> (Arc<Document>, Uuid, Uuid, Uuid) {
    let quad = [[20.0, 30.0], [380.0, 30.0], [380.0, 260.0], [20.0, 260.0]];
    let wall = point(|_| Mark::on(quad, 120.0, 0.0));
    let (doc, comp, lake, title) = shot(vec![wall.clone()]);
    let mut doc = (*doc).clone();
    let layers = &mut doc.comp_mut(comp).unwrap().layers;
    let row = layers.iter_mut().find(|l| l.id == lake).unwrap();
    (row.parent, row.switches.three_d) = (None, true);
    row.transform.rotation_y = Property::fixed(turn);
    let doc = Arc::new(doc);
    let rect = [0.0, 0.0, 100.0, 50.0];
    let picture = Picture { rect, fill: true };
    let ops = pin_ops(&doc, (comp, title), (lake, wall.id), picture, 0.0).unwrap();
    (with(&doc, ops), comp, lake, title)
}

fn changed(doc: &Arc<Document>, comp: Uuid, to: impl FnOnce(&mut Composition)) -> Arc<Document> {
    let mut doc = (**doc).clone();
    to(doc.comp_mut(comp).unwrap());
    Arc::new(doc)
}

fn row(comp: &mut Composition, id: Uuid) -> &mut Layer {
    comp.layers.iter_mut().find(|l| l.id == id).unwrap()
}

fn whole(doc: &Arc<Document>, comp: Uuid, layer: Uuid, t: f64) -> glam::Mat4 {
    let c = doc.comp(comp).unwrap();
    let l = c.layers.iter().find(|l| l.id == layer).unwrap();
    let context = lumit_core::model::comp_context(doc, c, t);
    glam::Mat4::from_cols_array_2d(&world_placement(c, l, t, context))
}

#[test]
fn a_pinned_layer_stays_on_a_wall_that_runs_past_the_camera() {
    let (held, comp, lake, title) = on_a_wall(10.0);
    let c = held.comp(comp).unwrap();
    let (w, h) = (f64::from(c.width), f64::from(c.height));
    let pose = lumit_core::camera::default_pose(w, h);
    let past = changed(&held, comp, |c| {
        let wall = row(c, lake);
        wall.transform.rotation_y = Property::fixed(85.0);
        wall.transform.position_z = Property::fixed(pose.position.2 + 200.0);
    });
    let (wall, sign) = (
        whole(&past, comp, lake, 0.0),
        whole(&past, comp, title, 0.0),
    );
    let mut ahead = 0;
    for (u, v) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)] {
        let p = wall * glam::vec4(20.0 + 360.0 * u, 30.0 + 230.0 * v, 0.0, 1.0);
        let at = (f64::from(p.x), f64::from(p.y), f64::from(p.z));
        let ((x, y), front) = lumit_core::camera::project(&pose, w, h, at);
        let q = sign * glam::vec4(100.0 * u, 50.0 * v, 0.0, 1.0);
        assert_eq!(q.w > 0.0, front, "{q:?}");
        if front {
            ahead += 1;
            let off = f64::from(q.x / q.w - x as f32).hypot(f64::from(q.y / q.w - y as f32));
            assert!(off < 1e-3 * x.hypot(y), "{q:?} is not {x} {y}");
        }
    }
    assert_eq!(ahead, 2);
}

#[test]
fn a_pinned_layer_in_3d_follows_the_middle_of_its_surface() {
    let (held, comp, lake, title) = on_a_wall(10.0);
    let deep = changed(&held, comp, |c| row(c, title).switches.three_d = true);
    let loose = changed(&deep, comp, |c| {
        row(c, title).tracking.follows.as_mut().unwrap().fit = None;
    });
    let at = |doc| whole(doc, comp, title, 0.5);
    assert_eq!(at(&deep), at(&loose));
    assert!(at(&deep) != at(&held) && at(&deep).row(3) == glam::Vec4::W);

    let still = lumit_core::ops::reshape::children_moved_back;
    let moves = |doc: &Arc<Document>| still(doc.comp(comp).unwrap(), lake, (5.0, 5.0)).len();
    assert_eq!((moves(&held), moves(&deep)), (0, 2));
}

#[test]
fn a_collapsed_comp_keeps_its_own_picture_when_a_layer_is_pinned_in_3d() {
    use lumit_core::model::{collapse_state, CollapseState};
    let (held, comp, lake, _) = on_a_wall(10.0);
    let flat = changed(&held, comp, |c| row(c, lake).switches.three_d = false);
    for (doc, wanted) in [(held, CollapseState::Forced), (flat, CollapseState::Active)] {
        let c = doc.comp(comp).unwrap();
        let kind = LayerKind::Precomp { comp };
        let mut nest = base_layer("nest".into(), kind, c.duration.0, Default::default());
        nest.switches.collapse = true;
        assert_eq!(collapse_state(&doc, c, &nest, 0.0), wanted);
    }
}

#[test]
fn a_pinned_layer_keeps_the_frames_own_camera_while_the_shutter_is_open() {
    use lumit_core::expression::OnLayer;
    let (held, comp, _, title) = on_a_wall(10.0);
    let cut = 1.0;
    let two = changed(&held, comp, |c| {
        for (x, from, to) in [(700.0, cut, 9.0), (1100.0, 0.0, cut)] {
            let kind = LayerKind::Camera {
                zoom: Property::fixed(1000.0),
                solve_link: None,
                correction_base: None,
                options: Box::new(CameraOptions::fresh(1000.0, (x, 540.0, 0.0))),
            };
            let long = c.duration.0;
            let mut eye = base_layer("eye".into(), kind, long, Default::default());
            let at = |s: f64| lumit_core::time::CompTime(Rational::new(s as i64, 1).unwrap());
            (eye.in_point, eye.out_point) = (at(from), at(to));
            eye.transform.position_x = Property::fixed(x);
            eye.transform.position_y = Property::fixed(540.0);
            eye.transform.position_z = Property::fixed(-1000.0);
            c.layers.insert(0, eye);
        }
    });
    let c = two.comp(comp).unwrap();
    let open = cut - 0.25 / 30.0;
    let alone = whole(&two, comp, title, open);
    let _on = OnLayer::at(lumit_core::model::comp_context(&two, c, cut), cut);
    let (held, after) = (
        whole(&two, comp, title, open),
        whole(&two, comp, title, cut),
    );
    assert!(held == after && held != alone);
    assert_eq!(whole(&two, comp, title, 0.5), alone);
}

use super::*;

fn point(frames: std::ops::RangeInclusive<i64>, keys: &[i64]) -> TrackPoint {
    let mut path = Path::default();
    for n in frames {
        let mark = Mark {
            at: [n as f64 * 1.2345, 7.0],
            turn: 0.5 * n as f64,
            size: 1.0 + 0.01 * n as f64,
            quad: None,
        };
        let key = keys.contains(&n);
        path.set(
            n,
            Seen {
                key,
                ..Seen::key(mark)
            },
        );
    }
    TrackPoint {
        id: Uuid::now_v7(),
        name: "luminal".into(),
        colour: 2,
        half: 15.0,
        reach: 40.0,
        source: Uuid::nil(),
        fps: 24.0,
        frames: 100,
        path,
        extra: Default::default(),
    }
}

#[test]
fn points_come_back_from_a_saved_project_as_they_were() {
    let mut saved = point(0..=30, &[4, 12]);
    saved.path.follow_again(8);
    let old = serde_json::to_value(&saved).unwrap();
    assert!(old.get("corners").is_none() && old["path"].as_array().unwrap().len() == 31);
    let mut layer = crate::edits::base_layer(
        "lake".into(),
        LayerKind::Null,
        crate::time::Rational::new(4, 1).unwrap(),
        Default::default(),
    );
    let quad = [[1.0, 2.0], [90.5, 4.0], [80.0, 61.25], [3.0, 50.0]];
    let mut wall = TrackPoint {
        path: Path::default(),
        ..saved.clone()
    };
    wall.path.place(4, Mark::on(quad, 30.0, 0.0));
    wall.path.set(
        5,
        Seen::key(Mark::on(quad.map(|[x, y]| [x + 9.0, y]), 30.0, 0.0)),
    );
    assert!(wall.is_surface() && !saved.is_surface());
    assert_eq!(wall.path.at(4.5).unwrap().quad.unwrap()[2], [84.5, 61.25]);
    layer.tracking.points = vec![saved, wall];
    layer.tracking.follows = Some(Follow {
        points: vec![layer.tracking.points[0].id],
        was: vec![Mark::at([3.5, 2.0])],
        ..Follow::on(Vec::new(), [true, false, true])
    });
    let text = serde_json::to_string(&layer).unwrap();
    assert_eq!(serde_json::from_str::<Layer>(&text).unwrap(), layer);
}

#[test]
fn a_moved_point_is_followed_again_only_up_to_its_next_keys() {
    let span = (0, 40);
    let whole = |from, to| Stretch { from, to };
    let mut p = point(0..=40, &[0, 20, 30]);
    assert!(!p.due(span));
    assert_eq!(p.all(span).len(), 3);

    p.path.place(10, Mark::at([1.0, 2.0]));
    assert!(p.due(span));
    assert_eq!(p.all(span), [whole(0, 10), whole(10, 20)]);
    assert_eq!(p.ahead(5, true, span)[0], whole(0, 10));
    assert_eq!(p.ahead(25, false, span)[0], whole(25, 20));

    p.path.unkey(10);
    assert_eq!(p.all(span), [whole(0, 20)]);
    p.path.clear_after(25);
    assert_eq!(p.path.keys().collect::<Vec<_>>(), [0, 20]);
    assert_eq!(p.all(span), [whole(0, 20), whole(20, 40)]);

    let mut fresh = point(7..=7, &[7]);
    fresh.path.place(3, Mark::at([5.0, 5.0]));
    assert_eq!(fresh.path.keys().collect::<Vec<_>>(), [3]);
}

#[test]
fn a_surface_takes_a_picture_to_its_corners_and_refuses_to_fold() {
    use crate::camera::Place;
    use surface::{fit, over, Picture};
    let quad = [[10.0, 20.0], [210.0, 5.0], [190.0, 140.0], [25.0, 110.0]];
    let on = Place::warped(&over(&quad).unwrap());
    let near = |at: (f64, f64, f64), to: [f64; 2]| {
        assert!((at.0 - to[0]).hypot(at.1 - to[1]) < 1e-9, "{at:?} {to:?}");
    };
    for (k, (u, v)) in [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .into_iter()
        .enumerate()
    {
        near(on.point((u, v, 0.0)), quad[k]);
        let back = on.invert().unwrap().point((quad[k][0], quad[k][1], 0.0));
        near(back, [u, v]);
    }
    let [a, b, c, d] = quad;
    assert!(over(&[a, c, b, d]).is_none() && over(&[a, b, a, d]).is_none());
    assert!(over(&[b, a, d, c]).is_some());

    let own = crate::camera::place(
        (300.0, 200.0, 0.0),
        (32.0, 18.0, 0.0),
        (50.0, 80.0, 100.0),
        (0.0, 0.0, 30.0),
    );
    let rect = [-4.0, 6.0, 64.0, 36.0];
    for fill in [true, false] {
        let [a, b, c, d, e, f] = fit(&own, Picture { rect, fill }, &quad).unwrap();
        let to = |u: f64, v: f64| {
            let (x, y, _) = own.point((rect[0] + u * rect[2], rect[1] + v * rect[3], 0.0));
            (a * x + b * y + c, d * x + e * y + f, 0.0)
        };
        near(to(0.5, 0.5), [0.5, 0.5]);
        let (x, y, _) = to(0.0, 0.0);
        assert!(x.abs() < 1e-9 && (y.abs() < 1e-9) == fill, "{x} {y}");
    }
}

#[test]
fn a_walk_is_named_by_the_camera_its_layer_is_pinned_through() {
    let mut doc = Document::new();
    let (id, ops) = crate::edits::new_comp_ops(&doc, Default::default(), None);
    for op in &ops {
        crate::ops::apply(&mut doc, op).unwrap();
    }
    let mut wall = crate::edits::base_layer(
        "wall".into(),
        LayerKind::Null,
        crate::time::Rational::new(2, 1).unwrap(),
        Default::default(),
    );
    wall.tracking.points.push(point(0..=3, &[0]));
    let mut sign = wall.clone();
    (sign.id, sign.parent) = (Uuid::now_v7(), Some(wall.id));
    let mut follow = Follow::on(vec![wall.tracking.points[0].id], [true; 3]);
    (follow.was, follow.fit) = (vec![Mark::at([0.0; 2])], Some([1.0; 6]));
    (sign.tracking.points, sign.tracking.follows) = (Vec::new(), Some(follow));
    let mut eye = wall.clone();
    (eye.id, eye.tracking) = (Uuid::now_v7(), Default::default());
    eye.kind = LayerKind::Camera {
        zoom: crate::anim::Property::fixed(900.0),
        solve_link: None,
        correction_base: None,
        options: Box::new(crate::camera_options::CameraOptions::fresh(
            900.0,
            (0.0, 0.0, 0.0),
        )),
    };
    let named = |three_d: bool, x: f64| {
        let mut comp = doc.comp(id).unwrap().clone();
        comp.layers = vec![eye.clone(), sign.clone(), wall.clone()];
        comp.layers[2].switches.three_d = three_d;
        comp.layers[0].transform.position_x = crate::anim::Property::fixed(x);
        let mut h = blake3::Hasher::new();
        feed(&comp, &comp.layers[1], &mut h);
        h.finalize()
    };
    assert_ne!(named(true, 0.0), named(true, 50.0));
    assert_eq!(named(false, 0.0), named(false, 50.0));
}

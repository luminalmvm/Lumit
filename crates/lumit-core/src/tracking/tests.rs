use super::*;

fn point(frames: std::ops::RangeInclusive<i64>, keys: &[i64]) -> TrackPoint {
    let mut path = Path::default();
    for n in frames {
        let mark = Mark {
            at: [n as f64 * 1.2345, 7.0],
            turn: 0.5 * n as f64,
            size: 1.0 + 0.01 * n as f64,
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
    let mut layer = crate::edits::base_layer(
        "lake".into(),
        LayerKind::Null,
        crate::time::Rational::new(4, 1).unwrap(),
        Default::default(),
    );
    layer.tracking.points = vec![saved];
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

use super::*;
use crate::edits::{base_layer, centred_transform};
use crate::time::Rational;

fn s(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn depth() -> EffectInstance {
    crate::fx::builtins::instantiate(crate::planes::DEPTH).expect("declared")
}

fn row(first: Uuid, second: Uuid) -> Layer {
    let mut clips = vec![
        Clip::new(ClipSource::Footage(first), s(10), s(14), s(0), s(4)),
        Clip::new(ClipSource::Footage(second), s(30), s(32), s(4), s(2)),
    ];
    clips[1].effects = vec![depth()];
    let mut layer = base_layer(
        "Row".into(),
        LayerKind::Sequence {
            clips: clips.into(),
        },
        s(6),
        centred_transform(1920.0, 1080.0, 1920, 1080),
    );
    layer.effects = vec![depth()];
    layer
}

fn on_clip(layer: &Layer) -> Uuid {
    on_clip_at(layer, 1)
}

#[test]
fn an_effect_on_a_row_or_a_clip_finds_the_file_it_reads() {
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    let one = row(a, a);
    let (own, clip) = (one.effects[0].id, on_clip(&one));
    let read = |layer: &Layer, id| {
        behind(layer, id).map(|l| (l.kind.clone(), l.effects.iter().map(|e| e.id).collect()))
    };
    let file = |item, id| Some((LayerKind::Footage { item }, vec![id]));
    assert_eq!(read(&one, own), file(a, own));
    assert_eq!(read(&one, clip), file(a, clip));

    let two = row(a, b);
    assert_eq!(
        read(&two, two.effects[0].id),
        None,
        "two files, one analysis"
    );
    assert_eq!(read(&two, on_clip(&two)), file(b, on_clip(&two)));
    assert_eq!(of_layer(&two).len(), 2, "either may have been read before");
    assert!(instance(&two, on_clip(&two)).is_some());
}

#[test]
fn the_span_is_what_the_clips_show() {
    let layer = row(Uuid::now_v7(), Uuid::now_v7());
    let worn = instance(&layer, on_clip(&layer)).unwrap();
    let (own, clip) = (&layer.effects[0], worn);
    assert_eq!(
        shown_between(&layer, own, (1.0, 5.0)),
        Some((11.0, 31.0)),
        "both clips"
    );
    assert_eq!(shown_between(&layer, clip, (1.0, 5.0)), Some((30.0, 31.0)));
    assert_eq!(shown_between(&layer, clip, (1.0, 3.0)), None);
}

fn turns(keys: &[(i64, f64)], side: SideInterp) -> Option<Property> {
    Some(Property {
        animation: Animation::Keyframed(
            keys.iter()
                .map(|&(time, value)| Keyframe {
                    time: s(time),
                    value,
                    interp_in: side,
                    interp_out: side,
                })
                .collect(),
        ),
        extra: Default::default(),
    })
}

#[test]
fn a_cut_row_reads_as_its_clips_do_whatever_their_order_and_speed() {
    let file = ClipSource::Footage(Uuid::now_v7());
    let straight = SideInterp::Linear;
    let eased = SideInterp::Bezier {
        speed: 0.2,
        influence: 0.6,
    };
    let auto = SideInterp::Auto {
        clamped: false,
        speed: 0.0,
        influence: 1.0 / 3.0,
    };
    for retime in [
        None,
        turns(&[(0, 0.0), (4, 8.0)], straight),
        turns(&[(0, 6.0), (4, 2.0)], straight),
        turns(&[(-1, 0.5), (2, 1.0), (3, 5.0), (6, 7.0)], eased),
        turns(&[(-1, 0.5), (2, 1.0), (3, 5.0), (6, 7.0)], auto),
    ] {
        let mut moved = Clip::new(file, s(0), s(4), s(1), s(4));
        moved.retime = retime;
        let mut layer = row(Uuid::nil(), Uuid::nil());
        layer.kind = LayerKind::Sequence {
            clips: vec![Clip::new(file, s(6), s(11), s(6), s(5)), moved].into(),
        };
        layer.out_point = CompTime(s(20));
        let played = played(&layer, layer.effects[0].id);
        assert!(matches!(played.kind, LayerKind::Footage { .. }));
        assert_eq!((played.in_point.0, played.out_point.0), (s(1), s(11)));
        for clip in clips(&layer) {
            for i in 0..40 {
                let lt = clip.place_start.to_f64()
                    + clip.place_duration.to_f64() * (f64::from(i) + 0.5) / 40.0;
                let (is, shown) = (played.source_time_at(lt), clip.source_time(lt));
                assert!((is - shown).abs() < 1e-6, "{is} for {shown} at {lt}");
            }
        }
    }
}

#[test]
fn a_clip_placed_on_a_canvas_reads_as_its_file_and_its_row_does_not() {
    use crate::anim::lanes::{Blend, Lane, Stack};
    use crate::sequence::geometry::{PicturePlacement, Sizing};
    let mut layer = row(Uuid::now_v7(), Uuid::now_v7());
    let LayerKind::Sequence { clips: held } = &mut layer.kind else {
        panic!("a row");
    };
    held.remove(0);
    let size = (320.0, 240.0);
    held[0].placement = Some(Box::new(PicturePlacement::new(
        size,
        (1920.0, 1080.0),
        Sizing::Fit,
    )));
    layer
        .masks
        .push(crate::mask::Mask::rectangle(0.0, 0.0, 9.0, 9.0));
    let row = played(&layer, layer.effects[0].id);
    assert!(matches!(row.kind, LayerKind::Sequence { .. }));
    let clip = played(&layer, on_clip_at(&layer, 0));
    assert!(matches!(clip.kind, LayerKind::Footage { .. }));
    let corner = |layer: &Layer, t| layer.masks[0].path_at(t).vertices[2].pos;
    let near = |(x, y): (f64, f64), at: (f64, f64)| (x - at.0).hypot(y - at.1) < 1e-6;
    let still = (160.0 + (9.0 - 960.0) / 4.5, 2.0);
    assert!(near(corner(&clip, 31.0), still), "in the file's own pixels");

    let LayerKind::Sequence { clips: held } = &mut layer.kind else {
        panic!("a row");
    };
    let across = turns(&[(0, 960.0), (2, 1860.0)], SideInterp::Linear);
    let placed = held[0].placement.as_mut().unwrap();
    placed.transform.position_x = across.unwrap();
    let follows = |layer: &Layer| {
        let clip = played(layer, on_clip_at(layer, 0));
        for (at, by) in [(30.0, 0.0), (31.0, 450.0), (31.5, 675.0), (32.0, 900.0)] {
            let moved = (still.0 - by / 4.5, still.1);
            assert!(near(corner(&clip, at), moved), "at {at}");
        }
    };
    follows(&layer);

    let LayerKind::Sequence { clips: held } = &mut layer.kind else {
        panic!("a row");
    };
    let placed = held[0].placement.as_mut().unwrap();
    placed.transform.position_x.animation = Animation::Layered(Box::new(Stack {
        base: Animation::Static(960.0),
        lanes: vec![Lane {
            id: Uuid::now_v7(),
            name: String::new(),
            enabled: true,
            linked: false,
            blend: Blend::Additive,
            value: turns(&[(0, 0.0), (2, 900.0)], SideInterp::Linear).unwrap(),
            weight: Property::fixed(100.0),
        }],
    }));
    follows(&layer);
}

fn on_clip_at(layer: &Layer, i: usize) -> Uuid {
    clips(layer)[i].effects[0].id
}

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
    clips(layer)[1].effects[0].id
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
    let (own, clip) = (layer.effects[0].id, on_clip(&layer));
    assert_eq!(
        shown_between(&layer, own, (1.0, 5.0)),
        Some((11.0, 31.0)),
        "both clips"
    );
    assert_eq!(shown_between(&layer, clip, (1.0, 5.0)), Some((30.0, 31.0)));
    assert_eq!(shown_between(&layer, clip, (1.0, 3.0)), None);
}

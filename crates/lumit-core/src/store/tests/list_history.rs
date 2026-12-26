use super::*;
use crate::anim::{Property, SideInterp};
use crate::fx::builtins::instantiate;
use crate::mask::{Mask, PathKeyframe};
use crate::paint::PaintStroke;
use crate::sequence::{Clip, ClipSource};
use crate::shape::modifier::{ShapeEntry, ShapeGroup};
use crate::shape::ShapeItem;

fn added(store: &DocumentStore, comp: Uuid, kind: LayerKind) -> Uuid {
    let mut layer = test_layer(Uuid::now_v7());
    layer.kind = kind;
    let id = layer.id;
    store
        .commit(Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        })
        .expect("the layer goes in");
    id
}

fn star() -> crate::mask::BezierPath {
    Mask::star(50.0, 50.0, 40.0, 20.0, 5).path
}

fn path_keys() -> Vec<PathKeyframe> {
    (0..4)
        .map(|key| PathKeyframe {
            time: Rational::new(key, 10).unwrap(),
            path: star(),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        })
        .collect()
}

fn clip(at: i64) -> Clip {
    let source = ClipSource::Footage(Uuid::now_v7());
    let start = Rational::new(at, 1).unwrap();
    Clip::new(source, Rational::ZERO, Rational::ONE, start, Rational::ONE)
}

#[test]
fn every_list_edit_undoes_and_redoes_to_the_same_bytes() {
    let (store, comp, layer) = doc_with_layer();
    let row = added(
        &store,
        comp,
        LayerKind::Sequence {
            clips: Default::default(),
        },
    );
    let contents = Vec::new();
    let art = added(&store, comp, LayerKind::Shape { contents });
    let first = store.applied_steps();

    let copy = Arc::new(Mutex::new(Document::clone(&store.snapshot())));
    let told = copy.clone();
    store.set_callback(Arc::new(move |change: DocumentChange| {
        apply(&mut told.lock(), &change.op).expect("what moved the store moves a copy");
    }));
    let now = || {
        let now = format!("{:?}", store.snapshot());
        assert!(
            format!("{:?}", *copy.lock()) == now,
            "the op handed on is the whole op"
        );
        now
    };
    let mut seen = vec![now()];
    let mut step = |op: Op| {
        store.commit(op).expect("the edit is taken");
        seen.push(now());
    };

    let set_masks = |masks: &[Mask]| Op::SetLayerMasks {
        comp,
        layer,
        masks: masks.to_vec(),
    };
    let mut masks = vec![
        Mask::ellipse(50.0, 50.0, 30.0, 20.0),
        Mask::star(50.0, 50.0, 40.0, 20.0, 5),
    ];
    masks[0].path_keys = path_keys();
    masks[1].path_keys = path_keys();
    step(set_masks(&masks));
    masks[0].path_keys[2].path.vertices[1].pos.0 += 3.0;
    step(set_masks(&masks));
    masks[0].opacity = Property::fixed(0.0);
    step(set_masks(&masks));
    masks[0].opacity = Property::fixed(-0.0);
    masks[1].path_keys[0].path.vertices[0].tan_in.0 = -0.0;
    masks[1].name = "Renamed".into();
    step(set_masks(&masks));
    masks[0].expansion = Property::fixed(-0.0);
    masks[1].feather = Property::fixed(8.0);
    step(set_masks(&masks));
    masks.swap(0, 1);
    masks[0].path_keys.remove(1);
    step(set_masks(&masks));

    let set_clips = |clips: &[Clip]| Op::SetSequenceClips {
        comp,
        layer: row,
        clips: clips.to_vec(),
    };
    let mut clips: Vec<Clip> = (0..4).map(clip).collect();
    step(set_clips(&clips));
    let before = store.revision();
    clips[1].opacity = 0.0;
    clips[2].place_duration = Rational::new(1, 2).unwrap();
    step(set_clips(&clips));
    let read = store.timeline(comp, Some(before));
    let change = read.changes.as_ref().and_then(|changes| changes.get(&row));
    assert_eq!(
        change.map(|c| (c.start, c.removed, c.inserted)),
        Some((1, 2, 2))
    );
    clips[0].gain_db = Property::fixed(-0.0);
    clips[1].opacity = -0.0;
    clips[3].label = Some(2);
    step(set_clips(&clips));
    clips.swap(0, 3);
    clips.remove(2);
    step(set_clips(&clips));

    let mut strokes = vec![PaintStroke::new("One", vec![(1.0, 2.0), (3.0, 4.0)])];
    for width in [5.0, 6.0] {
        strokes[0].width = width;
        strokes.push(PaintStroke::new("Next", vec![(width, -0.0)]));
        step(Op::SetLayerPaint {
            comp,
            layer,
            strokes: strokes.clone(),
        });
    }

    let mut effects = vec![instantiate("blur").unwrap(), instantiate("glow").unwrap()];
    let mut styles = vec![instantiate("style_stroke").unwrap()];
    for enabled in [true, false] {
        effects[1].enabled = enabled;
        styles[0].enabled = enabled;
        step(Op::SetLayerEffects {
            comp,
            layer,
            effects: effects.clone(),
        });
        step(Op::SetLayerStyles {
            comp,
            layer,
            styles: styles.clone(),
        });
    }

    let colour = LinearColour([1.0, 0.5, 0.25, 1.0]);
    let mut keyed = ShapeItem::filled("Keyed", star(), colour);
    keyed.path_keys = path_keys();
    let inside = ShapeEntry::Item(ShapeItem::filled("Inside", star(), colour));
    let mut group = ShapeGroup::new("Group", vec![inside]);
    for name in ["Group", "Renamed"] {
        group.name = name.into();
        keyed.path_keys[3].path.vertices[0].pos.1 += 1.0;
        step(Op::SetShapeContents {
            comp,
            layer: art,
            contents: vec![
                ShapeEntry::Group(group.clone()),
                ShapeEntry::Item(keyed.clone()),
            ],
        });
    }
    step(Op::Batch {
        ops: vec![
            set_masks(&[]),
            set_clips(&clips[..1]),
            set_masks(&masks[..1]),
        ],
    });

    store.begin_undo_group();
    for label in 0..3_u8 {
        clips[usize::from(label)].label = Some(label);
        store.commit(set_clips(&clips)).expect("a clip edit");
    }
    store.commit(set_masks(&masks)).expect("a mask edit");
    store.end_undo_group();
    seen.push(now());

    let last = store.applied_steps();
    assert_eq!(last - first, seen.len() - 1, "every edit is one step");
    for _ in 0..2 {
        for at in (first..=last).rev().chain(first..=last) {
            store.jump_to(at).expect("a step either way");
            assert!(now() == seen[at - first], "step {at}");
        }
    }

    assert!(store.begin_own_undo_group());
    clips.reverse();
    store.commit(set_clips(&clips)).expect("a clip edit");
    store.commit(set_masks(&[])).expect("a mask edit");
    store.abandon_undo_group().expect("the group is taken back");
    assert!(now() == seen[last - first], "taking it back leaves nothing");
    assert_eq!(store.applied_steps(), last);
}

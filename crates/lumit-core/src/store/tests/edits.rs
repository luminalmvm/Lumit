use super::*;

/// docs/14 §5: the undo history is compacted to [`MAX_UNDO_DEPTH`], and
/// compaction never changes the document — it only limits how far back an
/// undo can reach. Fails without the cap (the history would grow to every
/// committed op).
#[test]
fn undo_history_is_capped_without_changing_the_document() {
    // Store and oracle must share one initial document (Document::new()
    // mints a fresh id each call, so two of them never compare equal).
    let initial = Document::new();
    let mut oracle = initial.clone();
    let store = DocumentStore::new(initial);
    let comp = test_comp();
    let comp_id = comp.id;
    let ops: Vec<Op> = std::iter::once(Op::AddItem {
        index: 0,
        item: Box::new(ProjectItem::Composition(comp.into())),
    })
    .chain((0..(MAX_UNDO_DEPTH + 50)).map(|i| Op::RenameItem {
        id: comp_id,
        name: format!("edit {i}"),
    }))
    .collect();

    for op in &ops {
        apply(&mut oracle, op).unwrap();
    }
    for op in ops {
        store.commit(op).unwrap();
    }

    assert_eq!(json(&store.snapshot()), json(&oracle));
    assert_eq!(store.journal_ops().len(), MAX_UNDO_DEPTH);

    let mut undos = 0;
    while store.undo().unwrap().is_some() {
        undos += 1;
    }
    assert_eq!(undos, MAX_UNDO_DEPTH, "exactly the retained steps undo");
    let mut redos = 0;
    while store.redo().unwrap().is_some() {
        redos += 1;
    }
    assert_eq!(redos, MAX_UNDO_DEPTH);
    assert_eq!(
        json(&store.snapshot()),
        json(&oracle),
        "redo-all returns to the full state"
    );
}

#[test]
fn an_edit_that_changes_nothing_is_no_step() {
    let doc = Document::new();
    let store = DocumentStore::new(doc);
    let notes = |notes: &str| Op::SetNotes {
        notes: notes.into(),
    };
    store.commit(notes("a")).unwrap();
    store.commit(notes("b")).unwrap();
    store.undo().unwrap();
    store.commit(notes("a")).unwrap();
    store
        .commit(Op::Batch {
            ops: vec![notes("a"), Op::SetCacheLocation { location: None }],
        })
        .unwrap();
    assert!(store.can_redo());
    assert!(!store.undo_takes_back(store.revision()));
    store.undo().unwrap();
    assert_eq!(store.snapshot().notes, "");
}

#[test]
fn transform_property_op_round_trips_through_undo() {
    use crate::anim::{Animation, Keyframe, SideInterp, EASY_EASE};
    use crate::model::TransformProp;
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    let mut layer_id = None;
    for op in &ops {
        if let Op::AddLayer { layer, .. } = op {
            layer_id = Some(layer.id);
        }
    }
    for op in ops {
        store.commit(op).unwrap();
    }
    let layer_id = layer_id.unwrap();

    let keys = vec![
        Keyframe {
            time: Rational::new(0, 1).unwrap(),
            value: 0.0,
            interp_in: SideInterp::Linear,
            interp_out: EASY_EASE,
        },
        Keyframe {
            time: Rational::new(2, 1).unwrap(),
            value: 100.0,
            interp_in: EASY_EASE,
            interp_out: SideInterp::Linear,
        },
    ];
    store
        .commit(Op::SetTransformProperty {
            comp: comp_id,
            layer: layer_id,
            prop: TransformProp::Opacity,
            animation: Animation::Keyframed(keys),
        })
        .unwrap();

    let doc = store.snapshot();
    let comp = doc.comp(comp_id).unwrap();
    let layer = comp.layers.iter().find(|l| l.id == layer_id).unwrap();
    assert!(layer.transform.opacity.is_animated());
    let mid = layer.transform.opacity.value_at(1.0);
    assert!((mid - 50.0).abs() < 1e-9, "eased midpoint {mid}");
    assert_eq!(layer.transform.opacity.value_at(-1.0), 0.0);
    assert_eq!(layer.transform.opacity.value_at(99.0), 100.0);

    store.undo().unwrap();
    let doc = store.snapshot();
    let layer = doc
        .comp(comp_id)
        .unwrap()
        .layers
        .iter()
        .find(|l| l.id == layer_id)
        .unwrap();
    assert!(!layer.transform.opacity.is_animated());
    assert_eq!(layer.transform.opacity.value_at(1.0), 100.0);
}

#[test]
fn reorder_layer_moves_and_undoes_exactly() {
    let store = DocumentStore::new(Document::new());
    let comp = test_comp();
    let comp_id = comp.id;
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Composition(comp.into())),
        })
        .unwrap();
    let mut ids = Vec::new();
    for _ in 0..3 {
        let layer = test_layer(Uuid::now_v7());
        ids.push(layer.id);
        store
            .commit(Op::AddLayer {
                comp: comp_id,
                index: 0,
                layer: Box::new(layer),
            })
            .unwrap();
    }
    // Added top-first, so the final order is the reverse of insertion.
    let order = |s: &DocumentStore| -> Vec<Uuid> {
        s.snapshot()
            .comp(comp_id)
            .unwrap()
            .layers
            .iter()
            .map(|l| l.id)
            .collect()
    };
    let before = order(&store);
    let bottom = *before.last().unwrap();
    store
        .commit(Op::ReorderLayer {
            comp: comp_id,
            layer: bottom,
            new_index: 0,
        })
        .unwrap();
    let after = order(&store);
    assert_eq!(after.first(), Some(&bottom), "moved layer is now on top");
    assert_eq!(after.len(), 3);
    store.undo().unwrap();
    assert_eq!(order(&store), before, "reorder undo == original order");
}

#[test]
fn sequence_clips_op_round_trips() {
    use crate::sequence::{Clip, ClipSource};
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
    }
    let r = |n| Rational::new(n, 1).unwrap();
    let src = Uuid::now_v7();
    let one = Clip::new(ClipSource::Footage(src), r(0), r(4), r(0), r(4));
    let mut seq = test_layer(src);
    seq.kind = LayerKind::Sequence {
        clips: vec![one.clone()].into(),
    };
    seq.out_point = t(4, 1);
    let seq_id = seq.id;
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(seq),
        })
        .unwrap();
    let (l, rc) = one.cut(r(2)).unwrap();
    store
        .commit(Op::SetSequenceClips {
            comp: comp_id,
            layer: seq_id,
            clips: vec![l, rc],
        })
        .unwrap();
    let n = |doc: &Document| match &doc
        .comp(comp_id)
        .unwrap()
        .layers
        .iter()
        .find(|l| l.id == seq_id)
        .unwrap()
        .kind
    {
        LayerKind::Sequence { clips } => clips.len(),
        _ => 0,
    };
    assert_eq!(n(&store.snapshot()), 2);
    store.undo().unwrap();
    assert_eq!(n(&store.snapshot()), 1);
}

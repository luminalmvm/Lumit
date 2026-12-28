use super::*;

#[test]
fn undo_all_restores_initial_redo_all_restores_final() {
    let initial = Document::new();
    let initial_json = json(&initial);
    let store = DocumentStore::new(initial);
    let (ops, _) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
    }
    let final_json = json(&store.snapshot());

    while store.undo().unwrap().is_some() {}
    assert_eq!(json(&store.snapshot()), initial_json, "undo-all == initial");

    while store.redo().unwrap().is_some() {}
    assert_eq!(json(&store.snapshot()), final_json, "redo-all == final");
}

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
fn snapshots_are_isolated_from_later_edits() {
    let store = DocumentStore::new(Document::new());
    let before = store.snapshot();
    let (ops, _) = scripted_ops(&before);
    for op in ops {
        store.commit(op).unwrap();
    }
    assert!(before.items.is_empty(), "old snapshot unchanged");
    assert_eq!(store.snapshot().items.len(), 2);
}

/// The paired read gives the published snapshot with its number, edit
/// after edit, and never a document from before the number it carries:
/// a reader racing a commit sees at worst the newer document with the
/// older number, which the next number clears. Guards a frame named from
/// the document before an edit and kept for the revision after it.
#[test]
fn snapshot_and_revision_pairs_the_snapshot_with_its_number() {
    let store = DocumentStore::new(Document::new());
    let (ops, _) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
        let (doc, revision) = store.snapshot_and_revision();
        assert_eq!(revision, store.revision());
        assert!(std::sync::Arc::ptr_eq(&doc, &store.snapshot()));
    }
    store.undo().unwrap();
    let (doc, revision) = store.snapshot_and_revision();
    assert_eq!(revision, store.revision());
    assert!(std::sync::Arc::ptr_eq(&doc, &store.snapshot()));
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
fn commit_clears_redo() {
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
    }
    store.undo().unwrap();
    assert!(store.can_redo());
    store
        .commit(Op::RenameItem {
            id: comp_id,
            name: "diverged".into(),
        })
        .unwrap();
    assert!(!store.can_redo(), "new edit invalidates the redo branch");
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
    use crate::model::{Layer, LayerKind, Switches, TransformGroup};
    use crate::sequence::{Clip, ClipSource};
    use crate::time::{CompTime, Rational};
    let store = DocumentStore::new(Document::new());
    let (ops, comp_id) = scripted_ops(&store.snapshot());
    for op in ops {
        store.commit(op).unwrap();
    }
    let r = |n| Rational::new(n, 1).unwrap();
    let src = Uuid::now_v7();
    let one = Clip::new(ClipSource::Footage(src), r(0), r(4), r(0), r(4));
    let seq_id = Uuid::now_v7();
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(Layer {
                graph: Default::default(),
                markers: Vec::new(),
                id: seq_id,
                name: "Seq".into(),
                kind: LayerKind::Sequence {
                    clips: vec![one.clone()].into(),
                },
                in_point: CompTime(r(0)),
                out_point: CompTime(r(4)),
                start_offset: CompTime(r(0)),
                transform: TransformGroup::default(),
                matte: None,
                parent: None,
                label: 0,
                volume_db: crate::anim::Property::zero(),
                pan: crate::anim::Property::zero(),
                audio_only: false,
                audio_streams: Default::default(),
                adjustment: false,
                pitch_follows_speed: false,
                audio_routes: Default::default(),
                audio_gain_db: 0.0,
                automation: Default::default(),
                duck: None,
                retime: None,
                interpolation: Default::default(),
                parked_flow: None,
                grade_versions: None,
                graph_inputs: None,
                blend: Default::default(),
                masks: Vec::new(),
                paint: Vec::new(),
                puppet: None,
                effects: Vec::new(),
                styles: Vec::new(),
                switches: Switches::default(),
                extra: serde_json::Map::new(),
            }),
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

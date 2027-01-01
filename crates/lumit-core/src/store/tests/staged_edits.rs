use super::*;
use crate::anim::Animation;

fn volume(comp: Uuid, layer: Uuid, db: f64) -> Op {
    Op::SetLayerVolume {
        comp,
        layer,
        animation: Animation::Static(db),
        slot: None,
    }
}

fn volume_of(doc: &Document, comp: Uuid, layer: Uuid) -> Animation {
    doc.comp(comp)
        .and_then(|c| c.layers.iter().find(|l| l.id == layer))
        .map(|l| l.volume_db.animation.clone())
        .expect("the layer is there")
}

fn tick(store: &DocumentStore, ops: &[Op]) {
    store.stage_arm();
    for op in ops {
        store.commit(op.clone()).expect("a staged edit is taken");
    }
    store.stage_disarm();
}

fn staged(store: &DocumentStore) -> Arc<Document> {
    store.staged(true).expect("a stage is open").0
}

#[test]
fn a_staged_edit_never_reaches_the_document_its_history_or_anyone_listening() {
    let (store, comp, layer) = doc_with_layer();
    let heard = Arc::new(Mutex::new(0usize));
    let told = heard.clone();
    store.set_callback(Arc::new(move |_| *told.lock() += 1));
    let sent = Arc::new(Mutex::new(0usize));
    let tapped = sent.clone();
    store.share(false, Arc::new(move |_| *tapped.lock() += 1));
    let before = json(&store.snapshot());
    let revision = store.revision();
    let steps = store.journal_ops().len();

    tick(&store, &[volume(comp, layer, -6.0)]);
    for levels in [&[-7.0][..], &[-8.0, -9.0]] {
        store.stage_arm();
        let mut edit = store.begin_edit();
        for level in levels {
            edit = edit
                .stage(volume(comp, layer, *level))
                .expect("valid volume");
        }
        assert!(store.commit_edit(edit).is_some());
        store.stage_disarm();
        assert_eq!(store.revision(), revision);
    }

    assert_eq!(
        volume_of(&staged(&store), comp, layer),
        Animation::Static(-9.0)
    );
    assert_eq!(json(&store.snapshot()), before);
    assert_eq!(store.revision(), revision);
    assert_eq!(store.journal_ops().len(), steps);
    assert_eq!(*heard.lock(), 0);
    assert_eq!(*sent.lock(), 0);

    assert!(store.stage_end().is_some());
    assert!(store.staged(true).is_none());
    assert_eq!(json(&store.snapshot()), before);
    assert_eq!(store.revision(), revision);

    store
        .commit(volume(comp, layer, -3.0))
        .expect("a commit after the stage is a commit");
    assert_eq!(store.journal_ops().len(), steps + 1);
    assert_eq!(*heard.lock(), 1);
    assert_eq!(*sent.lock(), 1);
}

#[test]
fn each_tick_replaces_the_last_whoever_holds_the_older_ones() {
    let (store, comp, layer) = doc_with_layer();
    let base = volume_of(&store.snapshot(), comp, layer);
    let mut held = Vec::new();
    for i in 0..12 {
        let db = -f64::from(i);
        tick(&store, &[volume(comp, layer, db)]);
        let (doc, _) = store.staged(i % 3 != 2).unwrap_or_else(|| {
            held.clear();
            store.staged(true).expect("a copy when none is free")
        });
        assert_eq!(volume_of(&doc, comp, layer), Animation::Static(db));
        if i % 2 == 0 {
            held.push((doc, db));
        }
    }
    tick(
        &store,
        &[
            volume(comp, layer, -40.0),
            Op::RemoveItem { id: Uuid::nil() },
        ],
    );
    assert_eq!(
        volume_of(&staged(&store), comp, layer),
        Animation::Static(-40.0)
    );
    tick(&store, &[]);
    assert_eq!(volume_of(&staged(&store), comp, layer), base);
    assert_eq!(volume_of(&store.snapshot(), comp, layer), base);
    for (doc, db) in &held {
        assert_eq!(volume_of(doc, comp, layer), Animation::Static(*db));
    }
}

#[test]
fn an_edit_from_another_thread_mid_gesture_is_committed_and_kept() {
    let (store, comp, layer) = doc_with_layer();
    let store = Arc::new(store);
    tick(&store, &[volume(comp, layer, -6.0)]);
    store.stage_arm();
    let other = Arc::clone(&store);
    std::thread::spawn(move || {
        other
            .commit(Op::SetLayerPan {
                comp,
                layer,
                animation: Animation::Static(0.5),
                slot: None,
            })
            .expect("a background edit lands")
    })
    .join()
    .expect("the background edit finishes");
    store
        .commit(volume(comp, layer, -12.0))
        .expect("a staged edit is taken");
    store.stage_disarm();

    let pan = |doc: &Document| {
        doc.comp(comp)
            .and_then(|c| c.layers.iter().find(|l| l.id == layer))
            .map(|l| l.pan.animation.clone())
            .expect("the layer is there")
    };
    let doc = staged(&store);
    assert_eq!(pan(&doc), Animation::Static(0.5));
    assert_eq!(volume_of(&doc, comp, layer), Animation::Static(-12.0));
    store.stage_end();
    let committed = store.snapshot();
    assert_eq!(pan(&committed), Animation::Static(0.5));
    assert_ne!(volume_of(&committed, comp, layer), Animation::Static(-12.0));
    assert!(store.can_undo());
}

#[test]
fn a_staged_move_in_time_holds_the_sound_and_a_level_change_does_not() {
    let (store, comp, layer) = doc_with_layer();
    tick(&store, &[volume(comp, layer, -6.0)]);
    assert!(!store.stage_holds_sound());
    tick(
        &store,
        &[Op::SetLayerSpan {
            comp,
            layer,
            in_point: t(1, 1),
            out_point: t(11, 1),
            start_offset: t(1, 1),
        }],
    );
    assert!(store.stage_holds_sound());
    tick(&store, &[volume(comp, layer, -9.0)]);
    assert!(!store.stage_holds_sound());
    store.stage_end();
    assert!(!store.stage_holds_sound());
}

#[test]
fn an_edit_lands_over_a_file_relinked_since_it_began_and_not_over_another_edit() {
    let (store, comp, layer) = doc_with_layer();
    let id = Uuid::now_v7();
    let media = |path: &str| MediaRef {
        relative_path: path.into(),
        absolute_path: format!("/media/{path}"),
        fingerprint: None,
        extra: serde_json::Map::new(),
    };
    store
        .commit(Op::AddItem {
            index: 0,
            item: Box::new(ProjectItem::Footage(FootageItem {
                sequence: None,
                id,
                name: "shot".into(),
                media: media("lost.mp4"),
                extra: serde_json::Map::new(),
                colour_space: None,
                source_layer: None,
                interpretation: Default::default(),
            })),
        })
        .expect("footage goes in");
    let relink = |path: &str| {
        store
            .commit_apart(Op::SetMediaRef {
                id,
                media: Box::new(media(path)),
            })
            .expect("a relink lands")
    };
    let level = |db: f64| {
        store
            .begin_edit()
            .stage(volume(comp, layer, db))
            .expect("valid volume")
    };

    let edit = level(-6.0);
    relink("found.mp4");
    let (doc, revision) = store.commit_edit(edit).expect("the edit lands");
    assert_eq!(revision, store.revision());
    assert_eq!(volume_of(&doc, comp, layer), Animation::Static(-6.0));
    let base = store.snapshot();
    let relinked = relink("again.mp4");
    assert_eq!(volume_of(&relinked, comp, layer), Animation::Static(-6.0));
    assert!(store
        .commit_if_current(&base, volume(comp, layer, -9.0))
        .expect("valid volume"));
    let now = store.snapshot();
    assert!(matches!(&now.items[0], ProjectItem::Footage(f) if f.media == media("again.mp4")));
    assert_eq!(volume_of(&now, comp, layer), Animation::Static(-9.0));

    let late = level(-12.0);
    store.commit(volume(comp, layer, -3.0)).expect("an edit");
    assert!(store.commit_edit(late).is_none());
    assert_eq!(
        volume_of(&store.snapshot(), comp, layer),
        Animation::Static(-3.0)
    );
}

#[test]
fn a_tick_reads_back_its_own_edits_before_it_is_shown() {
    let (store, comp, layer) = doc_with_layer();
    let before = volume_of(&store.snapshot(), comp, layer);
    store.stage_arm();
    store
        .commit(volume(comp, layer, -6.0))
        .expect("a staged edit is taken");
    assert_eq!(
        volume_of(&store.stage_view(), comp, layer),
        Animation::Static(-6.0)
    );
    assert_eq!(volume_of(&store.snapshot(), comp, layer), before);
    store.stage_disarm();
    assert_eq!(
        volume_of(&store.stage_view(), comp, layer),
        Animation::Static(-6.0)
    );
    store.stage_end();
    assert_eq!(volume_of(&store.stage_view(), comp, layer), before);
}

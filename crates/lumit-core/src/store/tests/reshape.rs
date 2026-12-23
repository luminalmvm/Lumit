use super::*;

#[test]
fn undo_works_once_a_bus_is_gone_and_the_comp_is_shorter() {
    let secs = |s| CompTime(Rational::new(s, 1).unwrap());
    let mut comp = test_comp();
    let comp_id = comp.id;
    comp.duration = Duration(Rational::new(10, 1).unwrap());
    comp.work_area = Some((secs(6), secs(8)));
    let mut bus = test_layer(Uuid::now_v7());
    bus.kind = LayerKind::Null;
    bus.audio_only = true;
    let mut voice = test_layer(Uuid::now_v7());
    voice.audio_routes.output = Some(bus.id);
    let (bus_id, voice_id) = (bus.id, voice.id);
    comp.layers = vec![bus, voice];
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let store = DocumentStore::new(doc);
    let before = json(&store.snapshot());
    let edits = [
        Op::RemoveLayer {
            comp: comp_id,
            layer: bus_id,
        },
        Op::SetLayerRoutes {
            comp: comp_id,
            layer: voice_id,
            routes: Default::default(),
        },
        Op::SetCompSettings {
            comp: comp_id,
            name: comp.name,
            width: comp.width,
            height: comp.height,
            frame_rate: comp.frame_rate,
            duration: Duration(Rational::new(5, 1).unwrap()),
            background: comp.background,
        },
        Op::SetWorkArea {
            comp: comp_id,
            work_area: Some((secs(1), secs(3))),
        },
    ];
    let count = edits.len();
    for edit in edits {
        store.commit(edit).unwrap();
    }
    for _ in 0..count {
        store.undo().unwrap();
    }
    assert_eq!(json(&store.snapshot()), before);
}

#[test]
fn undo_takes_back_a_layer_added_locked() {
    let comp = test_comp();
    let comp_id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let store = DocumentStore::new(doc);
    let before = json(&store.snapshot());
    let mut layer = test_layer(Uuid::now_v7());
    layer.switches.locked = true;
    store
        .commit(Op::AddLayer {
            comp: comp_id,
            index: 0,
            layer: Box::new(layer),
        })
        .unwrap();
    let after = json(&store.snapshot());
    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before);
    store.redo().unwrap();
    assert_eq!(json(&store.snapshot()), after);
}

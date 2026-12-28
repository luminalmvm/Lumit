use super::*;

#[test]
fn an_item_is_used_when_some_comps_layer_names_it() {
    let footage = bare_footage("a.mp4", "a.mp4", "");
    let used_footage = footage.id;
    let idle_footage = bare_footage("b.mp4", "b.mp4", "");
    let idle_id = idle_footage.id;

    let solid = SolidDef {
        id: Uuid::now_v7(),
        name: "White".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 64,
        height: 64,
        extra: serde_json::Map::new(),
    };
    let solid_id = solid.id;

    let mut inner = bare_comp("Inner");
    let inner_id = inner.id;
    inner
        .layers
        .push(bare_layer(LayerKind::Footage { item: used_footage }));

    let mut outer = bare_comp("Outer");
    outer
        .layers
        .push(bare_layer(LayerKind::Precomp { comp: inner_id }));
    outer
        .layers
        .push(bare_layer(LayerKind::Solid { def: solid_id }));
    outer.layers.push(bare_layer(LayerKind::Adjustment));

    let mut doc = Document::new();
    doc.items.push(ProjectItem::Footage(footage));
    doc.items.push(ProjectItem::Footage(idle_footage));
    doc.items.push(ProjectItem::Solid(solid));
    doc.items.push(ProjectItem::Composition(inner.into()));
    doc.items.push(ProjectItem::Composition(outer.into()));

    let placed = doc.used_items();
    for item in &doc.items {
        assert_eq!(placed.contains(&item.id()), doc.item_is_used(item.id()));
    }
    assert!(doc.item_is_used(used_footage));
    assert!(doc.item_is_used(solid_id));
    assert!(
        doc.item_is_used(inner_id),
        "a comp placed as a layer is used"
    );
    assert!(!doc.item_is_used(idle_id), "nothing places this footage");
    assert!(
        !doc.item_is_used(doc.items[4].id()),
        "the outer comp is in nothing, however much is in it"
    );
    assert!(!doc.item_is_used(Uuid::now_v7()), "an id nobody knows");
}

#[test]
fn the_used_stretches_of_a_clip_are_joined_in_its_own_time() {
    let item = Uuid::now_v7();
    let layer = |start: i64, end: i64, offset: i64| {
        let mut layer = bare_layer(LayerKind::Footage { item });
        (layer.in_point, layer.out_point) = (secs(start), secs(end));
        layer.start_offset = secs(offset);
        layer
    };
    let mut comp = bare_comp("Comp");
    comp.layers = vec![layer(10, 14, 10), layer(3, 6, 0), layer(9, 10, 0)];
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));

    assert_eq!(doc.used_ranges()[&item], [(0.0, 6.0), (9.0, 10.0)]);
}

#[test]
fn asking_every_item_of_a_huge_project_is_cheap() {
    let mut doc = Document::new();
    let mut footage_ids = Vec::new();
    for n in 0..1_000 {
        let f = bare_footage(&format!("{n}.mp4"), &format!("{n}.mp4"), "");
        footage_ids.push(f.id);
        doc.items.push(ProjectItem::Footage(f));
    }
    for c in 0..100 {
        let mut comp = bare_comp(&format!("Comp {c}"));
        for l in 0..100 {
            comp.layers.push(bare_layer(LayerKind::Footage {
                item: footage_ids[(c * 100 + l) % footage_ids.len()],
            }));
        }
        doc.items.push(ProjectItem::Composition(comp.into()));
    }

    let sweep = || {
        let started = std::time::Instant::now();
        let placed = doc.used_items();
        let used = doc.items.iter().filter(|i| placed.contains(&i.id()));
        assert_eq!(
            used.count(),
            1_000,
            "every footage item is placed; no comp is"
        );
        started.elapsed()
    };
    let elapsed = (0..5).map(|_| sweep()).min().unwrap_or_default();
    assert!(
        elapsed < std::time::Duration::from_millis(250),
        "a whole-panel sweep took {elapsed:?}"
    );
}

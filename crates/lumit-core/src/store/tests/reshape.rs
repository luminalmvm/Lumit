use super::*;
use crate::anim::Property;

#[test]
fn cropping_a_comp_to_a_region_round_trips() {
    let store = DocumentStore::new(Document::new());
    let mut comp = test_comp();
    let comp_id = comp.id;
    let mut free = test_layer(Uuid::now_v7());
    free.transform.position_x = Property::fixed(960.0);
    free.transform.position_y = Property::fixed(540.0);
    let free_id = free.id;
    let mut child = test_layer(Uuid::now_v7());
    child.parent = Some(free_id);
    child.transform.position_x = Property::fixed(100.0);
    let child_id = child.id;
    comp.layers = vec![free, child];
    let mut outer = test_comp();
    outer.id = Uuid::now_v7();
    let outer_id = outer.id;
    let mut placed = test_layer(Uuid::now_v7());
    placed.kind = LayerKind::Precomp { comp: comp_id };
    placed.transform.anchor_x = Property::fixed(960.0);
    placed.transform.anchor_y = Property::fixed(540.0);
    placed.masks = vec![crate::mask::Mask::rectangle(300.0, 200.0, 100.0, 100.0)];
    placed.effects = vec![crate::fx::builtins::instantiate("twirl").unwrap()];
    placed.switches.locked = true;
    let placed_id = placed.id;
    let mut hung = test_layer(Uuid::now_v7());
    hung.parent = Some(placed_id);
    hung.transform.position_x = Property::fixed(100.0);
    hung.transform.position_y = Property::fixed(50.0);
    let hung_id = hung.id;
    outer.layers = vec![placed, hung];
    for (index, comp) in [comp, outer].into_iter().enumerate() {
        store
            .commit(Op::AddItem {
                index,
                item: Box::new(ProjectItem::Composition(comp.into())),
            })
            .unwrap();
    }
    let before = json(&store.snapshot());

    store
        .commit(Op::CropCompToRegion {
            comp: comp_id,
            x: 200.0,
            y: 100.0,
            width: 640,
            height: 480,
        })
        .unwrap();

    let doc = store.snapshot();
    let c = doc.comp(comp_id).unwrap();
    assert_eq!((c.width, c.height), (640, 480));
    assert_eq!(c.duration, test_comp().duration, "cropping is not a trim");
    let layer = |c: &Composition, id: Uuid| c.layers.iter().find(|l| l.id == id).cloned().unwrap();
    let free = layer(c, free_id);
    assert_eq!(free.transform.position_x.value_at(0.0), 760.0);
    assert_eq!(free.transform.position_y.value_at(0.0), 440.0);
    assert_eq!(
        layer(c, child_id).transform.position_x.value_at(0.0),
        100.0,
        "a parented layer moves with its parent, not on its own"
    );
    let outer = doc.comp(outer_id).unwrap();
    let placed = layer(outer, placed_id);
    assert_eq!(
        (
            placed.transform.anchor_x.value_at(0.0),
            placed.transform.anchor_y.value_at(0.0)
        ),
        (760.0, 440.0),
        "the picture stays where the comp is nested"
    );
    assert!(placed.switches.locked, "the lock goes back on");
    assert_eq!(placed.masks[0].path.vertices[0].pos, (100.0, 100.0));
    assert_eq!(placed.effects[0].float_at("centre_x", 0.0), Some(760.0));
    assert_eq!(placed.effects[0].float_at("centre_y", 0.0), Some(440.0));
    let hung = layer(outer, hung_id);
    assert_eq!(
        (
            hung.transform.position_x.value_at(0.0),
            hung.transform.position_y.value_at(0.0)
        ),
        (-100.0, -50.0),
        "a layer parented to the nesting layer stays where it was"
    );

    store.undo().unwrap();
    assert_eq!(json(&store.snapshot()), before, "one undo puts it all back");
}

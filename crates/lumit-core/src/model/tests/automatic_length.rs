use super::*;
use crate::ops::Op;
use crate::store::DocumentStore;

#[test]
fn a_work_area_shrinks_with_the_composition_and_comes_back() {
    let mut comp = bare_comp("Main");
    let mut layer = bare_layer(LayerKind::Footage {
        item: Uuid::now_v7(),
    });
    layer.out_point = secs(8);
    let (id, layer_id) = (comp.id, layer.id);
    comp.layers.push(layer);
    comp.follow_content();
    let area = Some((secs(1), secs(7)));
    comp.work_area = area;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let store = DocumentStore::new(doc);
    let held = || {
        let doc = store.snapshot();
        let comp = doc.comp(id).unwrap();
        (CompTime(comp.duration.0), comp.work_area)
    };
    let span = |out: i64| Op::SetLayerSpan {
        comp: id,
        layer: layer_id,
        in_point: secs(0),
        out_point: secs(out),
        start_offset: secs(0),
    };
    store.commit(span(4)).unwrap();
    assert_eq!(held(), (secs(4), Some((secs(1), secs(4)))));
    store.undo().unwrap();
    assert_eq!(held(), (secs(8), area));
    store.redo().unwrap();
    assert_eq!(held(), (secs(4), Some((secs(1), secs(4)))));
    store.undo().unwrap();
    assert_eq!(held(), (secs(8), area));
}

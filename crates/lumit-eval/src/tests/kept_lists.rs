use super::*;
use lumit_core::mask::{Mask, MaskMode, PathKeyframe};
use lumit_core::paint::PaintStroke;

fn masked_and_painted() -> Layer {
    let key = |n: i64| PathKeyframe {
        time: Rational::new(n, 2).unwrap(),
        path: Mask::rectangle(n as f64 * 10.5, 4.25, 100.0, 50.0).path,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut keyed = Mask::rectangle(0.0, 0.0, 100.0, 50.0);
    keyed.id = Uuid::from_u128(1);
    keyed.path_keys = (0..4).map(key).collect();
    keyed.feather = linear_retime(&[(0.0, 0.0), (2.0, 12.5)]);
    keyed.colour = Some([232, 212, 77]);
    let mut still = Mask::rectangle(40.0, 30.0, 20.5, 10.0);
    still.id = Uuid::from_u128(2);
    still.mode = MaskMode::Subtract;
    still.opacity = Property::fixed(62.5);
    let mut stroke = PaintStroke::new("Brush 1", vec![(0.0, 0.0), (100.5, 20.25)]);
    stroke.id = Uuid::from_u128(3);
    stroke.pressures = vec![0.5, 1.0];
    stroke.end = linear_retime(&[(0.0, 0.0), (2.0, 100.0)]);
    let mut layer = text_layer("", 0.0, 10.0, 0.0);
    layer.masks = vec![keyed, still];
    layer.paint = vec![stroke];
    layer
}

fn project(layer: Layer) -> (Arc<Document>, Uuid) {
    let comp = comp_with(vec![layer]);
    let id = comp.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    (Arc::new(doc), id)
}

#[test]
fn masks_and_paint_are_named_as_they_always_were() {
    let (doc, id) = project(masked_and_painted());
    let comp = doc.comp(id).unwrap();
    let copy = comp.clone();
    let names = |comp: &Composition| {
        [0.0, 0.75, 3.0].map(|t| {
            let mut h = blake3::Hasher::new();
            let (layer, quality) = (&comp.layers[0], Quality::default());
            let visited = &mut Vec::new();
            feed_layer(
                &mut h,
                &doc,
                comp,
                layer,
                t,
                t,
                quality,
                &StubStamper,
                visited,
            )
            .unwrap();
            h.finalize().to_hex().to_string()
        })
    };
    let expected = [
        "f7ce65d846c0db57a9cc25a7e375ee34bea110de53368f6abf2c9a12aa797e0b",
        "d1881122f01a20f2f28971affbd615950d68392299bfe5d5a20ab81d64d8ac98",
        "d837f7aff430507fb452a9a60fef9d7f77419cdcdecbec004cda53422c34f720",
    ];
    assert_eq!(names(&copy), expected);
    assert_eq!(names(comp), expected);
    assert_eq!(names(comp), expected, "read back");
}

#[test]
fn a_list_is_written_again_only_once_it_changes() {
    let (mut doc, id) = project(masked_and_painted());
    let written = std::cell::Cell::new(0);
    let named = |doc: &Document, layer: &Layer| {
        let mut h = blake3::Hasher::new();
        let write = |out: &mut Vec<u8>| {
            written.set(written.get() + 1);
            serde_json::to_writer(out, &layer.masks)
        };
        let of = (doc, doc.comp(id).unwrap(), layer);
        crate::kept_text::feed(&mut h, of, |l| l.masks.as_slice(), write);
        assert_eq!(
            h.finalize(),
            blake3::hash(&serde_json::to_vec(&layer.masks).unwrap())
        );
    };
    for edit in 1..=3 {
        let own = &mut Arc::make_mut(&mut doc).comp_mut(id).unwrap().layers[0];
        own.masks[0].path_keys[1].path.vertices[0].pos.0 = f64::from(edit);
        let layer = &doc.comp(id).unwrap().layers[0];
        named(&doc, layer);
        named(&doc, layer);
        assert_eq!(written.get(), edit);
    }
    let mut other = doc.comp(id).unwrap().layers[0].clone();
    let old = &doc.comp(id).unwrap().layers[0];
    other.masks[0].path_keys[0].path.vertices[0].pos.0 = -0.0;
    assert_eq!(old.masks, other.masks);
    assert_ne!(
        serde_json::to_vec(&old.masks).unwrap(),
        serde_json::to_vec(&other.masks).unwrap()
    );
    named(&doc, &other);
    assert_eq!(written.get(), 4, "a copy with masks of its own");
    crate::kept_text::forget_document(&doc);
    named(&doc, old);
    assert_eq!(written.get(), 5);
    crate::kept_text::clear();
    named(&doc, old);
    assert_eq!(written.get(), 6);
}

use super::*;
use lumit_core::paint::PaintStroke;

#[test]
fn a_keyed_stroke_names_each_frame_it_draws_and_a_plain_one_keeps_its_name() {
    let doc = Document::new();
    let mut stroke = PaintStroke::new("Brush 1", vec![(0.0, 0.0), (100.0, 0.0)]);
    let plain = vec![stroke.clone()];
    stroke.end = linear_retime(&[(0.0, 0.0), (2.0, 100.0)]);
    let mut layer = text_layer("", 0.0, 10.0, 0.0);
    layer.paint = vec![stroke];
    let comp = comp_with(vec![layer]);
    assert_ne!(key(&doc, &comp, 0.5), key(&doc, &comp, 1.0));
    assert_eq!(key(&doc, &comp, 3.0), key(&doc, &comp, 4.0));

    let mut hidden = comp.layers[0].clone();
    hidden.switches.visible = false;
    let mut shown = text_layer("shown", 0.0, 10.0, 0.0);
    shown.matte = Some(lumit_core::model::MatteRef {
        layer: hidden.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    let comp = comp_with(vec![shown, hidden]);
    assert_ne!(key(&doc, &comp, 0.5), key(&doc, &comp, 1.0));

    let mut fed = blake3::Hasher::new();
    let stored = serde_json::to_vec(&plain).unwrap();
    let mut layer = text_layer("", 0.0, 10.0, 0.0);
    layer.paint = plain;
    crate::paint_key::feed(&mut fed, &doc, &comp, &layer, 1.0);
    assert_eq!(fed.finalize(), blake3::hash(&stored));
}

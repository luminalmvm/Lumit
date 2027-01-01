use super::*;

#[test]
fn a_reacting_shape_is_named_by_the_sound_and_the_moment() {
    use lumit_core::reactions::{shapes, Ask, Hearing, Reaction};
    use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};
    struct Mix(u64);
    impl SourceStamper for Mix {
        fn stamp(&self, item: Uuid, lt: f64, native: bool) -> Option<(String, u64)> {
            StubStamper.stamp(item, lt, native)
        }
        fn heard_fingerprint(
            &self,
            _: &Arc<Document>,
            _: &Composition,
            _: Option<Uuid>,
        ) -> Option<u64> {
            Some(self.0)
        }
    }
    let item = ShapeItem::filled(
        "Box",
        lumit_core::mask::Mask::rectangle(1.0, 1.0, 8.0, 8.0).path,
        lumit_core::model::LinearColour::BLACK,
    );
    let port = shapes::port(item.id, "opacity");
    let mut layer = text_layer("shape", 0.0, 5.0, 0.0);
    layer.kind = LayerKind::Shape {
        contents: vec![ShapeEntry::Item(item)],
    };
    let mut comp = comp_with(vec![layer]);
    let doc = Arc::new(Document::new());
    let named = |comp: &Composition, mix: u64, t: f64| {
        comp_frame_key(&doc, comp, t, Quality::default(), &Mix(mix)).unwrap()
    };
    assert_eq!(named(&comp, 1, 1.0), named(&comp, 2, 2.0));

    let ask = Ask {
        reaction: Reaction::Pulse,
        hearing: Hearing::Comp,
        amount: None,
        at: 0.0,
    };
    comp.layers[0].graph = shapes::react(&comp, &comp.layers[0], &[&port], ask).unwrap();
    assert_ne!(named(&comp, 1, 1.0), named(&comp, 2, 1.0), "the mix");
    assert_ne!(named(&comp, 1, 1.0), named(&comp, 1, 2.0), "the moment");

    comp.layers[0].switches.fx = false;
    assert_eq!(named(&comp, 1, 1.0), named(&comp, 2, 2.0));
}

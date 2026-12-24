use lumit_core::anim::Property;
use lumit_core::model::TextDocument;
use lumit_core::text::{orientation::TextOrientation, TextAnimator};

use super::*;

#[test]
fn a_point_sits_on_each_letter_of_a_column_and_follows_its_tracking() {
    let points = |tracking: f64| {
        let mut animator = TextAnimator::new("Spread");
        animator.tracking = Property::fixed(tracking);
        let mut document = TextDocument {
            text: "HHH".into(),
            expression: None,
            keys: None,
            number: None,
            size: 50.0,
            fill: LinearColour([1.0; 4]),
            path: None,
            path_offset: Property::zero(),
            animators: vec![animator],
            style: Default::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        };
        document.paragraph.orientation = TextOrientation::Vertical;
        let mut doc = Document::new();
        let (id, ops) = lumit_core::edits::new_comp_ops(&doc, Default::default(), None);
        for op in &ops {
            lumit_core::ops::apply(&mut doc, op).unwrap();
        }
        let comp = doc.comp(id).unwrap().clone();
        let layer = lumit_core::edits::base_layer(
            "Column".into(),
            LayerKind::Text { document },
            comp.duration.0,
            TransformGroup::default(),
        );
        let e = lumit_core::fx::builtins::instantiate("text_to_points").unwrap();
        crate::build::points::text_carriage(&comp, &layer, &e, 0.0, &std::sync::Arc::new(doc)).0
    };
    let (set, spread) = (points(0.0), points(400.0));
    assert_eq!((set.len(), spread.len()), (3, 3));
    let step = |glyphs: &[lumit_core::fx::points::schedule::TextGlyph]| {
        assert!((glyphs[1].origin[0] - glyphs[0].origin[0]).abs() < 0.01);
        assert!((glyphs[0].end[1] - glyphs[0].origin[1]) > 10.0);
        glyphs[1].origin[1] - glyphs[0].origin[1]
    };
    let (close, wide) = (step(&set), step(&spread));
    assert!(close > 10.0, "{close}");
    assert!((wide - close - 20.0).abs() < 0.1, "{close} then {wide}");
}

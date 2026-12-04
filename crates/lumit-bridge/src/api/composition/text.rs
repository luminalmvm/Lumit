use lumit_core::model::{Composition, Layer};

pub(crate) fn starter(comp: &Composition, words: String) -> Layer {
    use lumit_core::anim::Property;
    use lumit_core::model::{LinearColour, TextDocument, TransformGroup};

    let document = TextDocument {
        text: words,
        expression: None,
        keys: None,
        number: None,
        size: 72.0,
        fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
        path: None,
        path_offset: lumit_core::anim::Property::zero(),
        animators: Vec::new(),
        style: Box::new(lumit_core::text::TextStyle {
            kerning: lumit_core::text::Kerning::Metrics,
            ..Default::default()
        }),
        paragraph: Default::default(),
        captions: None,
        extra: serde_json::Map::new(),
    };
    let line = lumit_text::layout(&lumit_text::TextBlock::of(&document, &document.text), false);

    crate::edits::base_layer(
        "Text".into(),
        lumit_core::model::LayerKind::Text { document },
        comp.duration.0,
        TransformGroup {
            anchor_x: Property::fixed(f64::from(line.width) * 0.5),
            anchor_y: Property::fixed(f64::from(line.height) * 0.5),
            position_x: Property::fixed(f64::from(comp.width) * 0.5),
            position_y: Property::fixed(f64::from(comp.height) * 0.5),
            ..TransformGroup::default()
        },
    )
}

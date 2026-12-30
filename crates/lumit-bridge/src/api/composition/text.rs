use lumit_core::model::{Composition, Layer};

pub(crate) fn at(
    comp: &Composition,
    document: crate::api::assets::BridgeTextDocument,
    x: f64,
    y: f64,
) -> Result<Layer, crate::api::BridgeError> {
    use lumit_core::anim::Property;
    use lumit_core::model::{LayerKind, TransformGroup};

    let document =
        crate::api::assets::document::text_document_of(document, lumit_core::time::Rational::ZERO)?;
    let empty = lumit_text::layout(&lumit_text::TextBlock::of(&document, ""), false);
    let start = empty.lines.first();
    let along = start
        .and_then(|line| line.carets.first())
        .copied()
        .unwrap_or(0.0);
    let at = start.map_or(0.0, |line| line.baseline);
    let [left, baseline] =
        lumit_text::vertical::point(&document.paragraph, at, along, 0.0).map(f64::from);
    Ok(crate::edits::base_layer(
        "Text".into(),
        LayerKind::Text { document },
        comp.duration.0,
        TransformGroup {
            anchor_x: Property::fixed(left),
            anchor_y: Property::fixed(baseline),
            position_x: Property::fixed(x),
            position_y: Property::fixed(y),
            ..TransformGroup::default()
        },
    ))
}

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

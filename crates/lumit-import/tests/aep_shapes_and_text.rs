//! A project saved by After Effects 2026 with shape and text layers in it,
//! read straight from the `.aep` and mapped.
//!
//! The rectangle is AskNK's test from his review: one shape crossing the frame
//! as it fades in, which arrived drawing nothing.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use lumit_core::model::{Document, Layer, LayerKind, ProjectItem};
use lumit_core::shape::modifier::{items, lowered, ModifierKind};

fn imported() -> Document {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/shapes-and-text.aep");
    let bundle = lumit_import::aep::open_aep(&file).expect("the project opens");
    lumit_import::map::map_capture(&bundle.capture).0
}

fn layer<'a>(doc: &'a Document, name: &str) -> &'a Layer {
    doc.items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(comp) => comp.layers.iter().find(|l| l.name == name),
            _ => None,
        })
        .expect("the layer is there")
}

#[test]
fn shape_contents_arrive_where_after_effects_draws_them() {
    let doc = imported();

    let LayerKind::Shape { contents } = &layer(&doc, "Rect").kind else {
        panic!("a shape layer");
    };
    assert_eq!(contents.len(), 2, "one fill and one stroke");
    // Room for the 8 px outline's mitres at After Effects' limit of 4: 16 px each side.
    let bounds = lumit_core::shape::contents_bounds(contents, 0.0).unwrap();
    assert_eq!(bounds, (-216.0, -116.0, 216.0, 116.0));
    let art = items(contents);
    assert!(art.iter().any(|item| item.fill.is_some()));
    assert!(art
        .iter()
        .any(|item| item.stroke_width.value_at(0.0) == 8.0));
    assert_eq!(art[0].path.vertices.len(), 8, "rounded corners");

    // The drawn path is in pixels, where a mask's points are fractions of the
    // layer, and its trim is keyed.
    let LayerKind::Shape { contents } = &layer(&doc, "Mix").kind else {
        panic!("a shape layer");
    };
    let art = lowered(contents);
    let path = art
        .iter()
        .find(|art| art.item.name == "Path 1")
        .expect("the drawn path");
    let xs: Vec<f64> = path.item.path.vertices.iter().map(|v| v.pos.0).collect();
    assert_eq!(xs, vec![-200.0, 0.0, 200.0]);
    let trim = path
        .mods
        .iter()
        .find_map(|m| match &m.kind {
            ModifierKind::Trim(trim) => Some(trim),
            _ => None,
        })
        .expect("a trim");
    assert_eq!(trim.end.value_at(2.0), 100.0);
    assert_eq!(trim.end.value_at(0.0), 0.0);
}

#[test]
fn text_layers_keep_their_words_and_how_they_are_set() {
    use lumit_core::text::TextAlign;

    let doc = imported();

    let LayerKind::Text { document } = &layer(&doc, "Title").kind else {
        panic!("a text layer");
    };
    assert_eq!(document.text, "Hello Lumit");
    assert_eq!(document.size, 100.0);
    assert_eq!(document.paragraph.align, TextAlign::Centre);
    assert_eq!(document.paragraph.box_width, 0.0);

    let LayerKind::Text { document } = &layer(&doc, "Caption").kind else {
        panic!("a text layer");
    };
    assert_eq!(document.text, "A second line of words in a box");
    assert_eq!(document.size, 48.0);
    assert_eq!(document.paragraph.box_width, 600.0);
    assert_eq!(document.style.tracking, 50.0);
    assert!(document.style.stroke_on);
    assert_eq!(document.style.stroke_width, 4.0);
}

#[test]
fn gradients_and_merged_paths_come_across() {
    let doc = imported();
    let LayerKind::Shape { contents } = &layer(&doc, "Mix").kind else {
        panic!("a shape layer");
    };

    let art = items(contents);
    let ramp = art
        .iter()
        .find(|item| item.gradient == 1)
        .expect("the gradient");
    let red = lumit_core::shape::colour::at(ramp.fill.as_ref().expect("a start"), 0.0).0;
    let blue = lumit_core::shape::colour::at(ramp.gradient_colour.as_ref().expect("an end"), 0.0).0;
    assert!(red[0] > 0.9 && red[2] < 0.1, "{red:?}");
    assert!(blue[2] > 0.9 && blue[0] < 0.1, "{blue:?}");
    assert_eq!(ramp.gradient_stops.len(), 1);
    assert_eq!(ramp.gradient_stops[0].position.value_at(0.0), 50.0);
    assert_eq!(ramp.gradient_stops[0].opacity.value_at(0.0), 50.0);

    let LayerKind::Shape { contents } = &layer(&doc, "Ops").kind else {
        panic!("a shape layer");
    };
    let combined: Vec<u32> = items(contents).iter().map(|item| item.combine).collect();
    assert!(
        combined.windows(2).any(|pair| pair == [0, 2]),
        "{combined:?}"
    );
}

#[test]
fn a_mask_stays_put_while_the_shape_under_it_grows() {
    let key = |t: f64, side: f64| serde_json::json!({ "t": t, "v": [side, side], "in_interp": "LINEAR", "out_interp": "LINEAR" });
    let flat = [[0.0, 0.0]; 3];
    let points = [[10.0, 10.0], [30.0, 10.0], [30.0, 30.0]];
    let capture: lumit_import::capture::Capture = serde_json::from_value(serde_json::json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Shapes" }],
        "comps": [{
            "id": 1, "width": 400, "height": 400, "fps": 25.0, "duration": 2.0,
            "layers": [{
                "index": 1, "name": "Box", "kind": "shape", "in_point": 0.0, "out_point": 2.0,
                "properties": [
                    { "match_name": "ADBE Mask Parade", "group": [{
                        "match_name": "ADBE Mask Atom", "mask": { "mode": "ADD" }, "group": [{
                            "match_name": "ADBE Mask Shape", "value_type": "shape", "value": {
                                "vertices": points, "in_tangents": flat,
                                "out_tangents": flat, "closed": true
                            }
                        }]
                    }] },
                    { "match_name": "ADBE Root Vectors Group", "group": [
                        { "match_name": "ADBE Vector Shape - Rect", "name": "Box", "group": [{
                            "match_name": "ADBE Vector Rect Size", "value_type": "point",
                            "keyframes": [key(0.0, 100.0), key(2.0, 300.0)]
                        }] },
                        { "match_name": "ADBE Vector Graphic - Fill", "name": "Fill 1", "group": [] }
                    ] }
                ]
            }]
        }]
    }))
    .unwrap();
    let doc = lumit_import::map::map_capture(&capture).0;
    let shape = layer(&doc, "Box");
    let LayerKind::Shape { contents } = &shape.kind else {
        panic!("a shape layer");
    };
    let at = |t: f64| {
        let corner = lumit_core::shape::contents_bounds(contents, t).unwrap();
        let first = shape.masks[0].path_at(t).vertices[0].pos;
        (first.0 + corner.0, first.1 + corner.1)
    };
    let start = at(0.0);
    for t in [0.4, 1.0, 1.96] {
        let now = at(t);
        assert!((now.0 - start.0).abs() < 0.02 && (now.1 - start.1).abs() < 0.02);
    }
}

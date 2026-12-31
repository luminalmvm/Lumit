#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Animation;
use lumit_core::mask::PathKeyframe;
use lumit_core::model::{Composition, Document, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::read_json::read_with_blank_numbers_as_zero;
use lumit_core::shape::ShapeItem;
use lumit_core::time::Rational;
use lumit_import::map::map_capture;
use lumit_import::report::{ImportReport, Reason};
use serde_json::{json, Value};

fn mapped(layers: &[Value]) -> (Document, ImportReport) {
    let capture = serde_json::from_value(json!({
        "items": [{ "id": 1, "kind": "comp", "name": "Main" }],
        "comps": [{
            "id": 1, "width": 1920, "height": 1080, "fps": 60.0, "duration": 10.0,
            "layers": layers
        }]
    }))
    .expect("the capture parses");
    map_capture(&capture)
}

fn comp(doc: &Document) -> &Composition {
    doc.items
        .iter()
        .find_map(|item| match item {
            ProjectItem::Composition(c) => Some(c),
            _ => None,
        })
        .expect("a composition")
}

fn art<'a>(doc: &'a Document, name: &str) -> &'a ShapeItem {
    let layer = comp(doc).layers.iter().find(|l| l.name == name);
    let LayerKind::Shape { contents } = &layer.expect("the layer").kind else {
        panic!("a shape layer");
    };
    lumit_core::shape::modifier::items(contents)[0]
}

fn growing(index: usize, name: &str, last_key: f64, out_point: f64) -> Value {
    let keys = |name: &str, to: f64| {
        json!({ "match_name": name, "keyframes": [
            { "t": 0.0, "v": [50.0, 50.0], "in_interp": "LINEAR", "out_interp": "LINEAR" },
            { "t": last_key, "v": [to, to], "in_interp": "LINEAR", "out_interp": "LINEAR" }
        ] })
    };
    json!({
        "index": index, "name": name, "kind": "shape", "in_point": 0.0, "out_point": out_point,
        "properties": [{ "match_name": "ADBE Root Vectors Group", "group": [
            { "match_name": "ADBE Vector Group", "group": [
                { "match_name": "ADBE Vectors Group", "group": [
                    { "match_name": "ADBE Vector Shape - Ellipse", "group": [
                        keys("ADBE Vector Ellipse Size", 100.0)
                    ] },
                    { "match_name": "ADBE Vector Graphic - Stroke", "group": [] }
                ] },
                { "match_name": "ADBE Vector Transform Group", "group": [
                    keys("ADBE Vector Scale", 100.0)
                ] }
            ] }
        ] }]
    })
}

fn told(report: &ImportReport) -> usize {
    let apart =
        |r: &Reason| matches!(r, Reason::ShapeOperatorApproximated { name } if name == "Keyframes");
    report.rows.iter().filter(|row| apart(&row.reason)).count()
}

fn every_frame(keys: &[PathKeyframe], seconds: i64) -> bool {
    let times = keys.iter().map(|key| key.time);
    times.eq((0..=seconds * 60).map(|n| Rational::new(n, 60).unwrap()))
}

#[test]
fn a_shape_with_keys_hours_apart_makes_a_bounded_number_of_keys() {
    let (doc, report) = mapped(&[
        growing(1, "Short", 2.0, 4.0),
        growing(2, "Seen for a moment", 10_000.0, 4.0),
        growing(3, "Seen throughout", 10_000.0, 10_000.0),
        growing(4, "Short after them", 2.0, 4.0),
    ]);
    for name in ["Short", "Short after them"] {
        assert!(every_frame(&art(&doc, name).path_keys, 2), "{name}");
    }
    assert!(every_frame(&art(&doc, "Seen for a moment").path_keys, 4));

    let long = art(&doc, "Seen throughout");
    let (first, last) = (&long.path_keys[0], long.path_keys.last().unwrap());
    assert!((100..=250_000).contains(&long.path_keys.len()));
    assert_eq!(first.time, Rational::ZERO);
    assert_eq!(last.time, Rational::new(10_000, 1).unwrap());
    let across = || last.path.vertices.iter().map(|v| v.pos.0);
    let width = across().fold(f64::MIN, f64::max) - across().fold(f64::MAX, f64::min);
    assert_eq!(width.round(), 100.0);
    let Animation::Keyframed(width) = &long.stroke_width.animation else {
        panic!("the outline grows");
    };
    assert!(width.len() <= 1_000_000);
    assert_eq!(told(&report), 2);
}

#[test]
fn keys_a_few_seconds_apart_are_still_one_to_a_frame() {
    let layers: Vec<Value> = (1..=20)
        .map(|n| growing(n, &n.to_string(), 10.0, 10.0))
        .collect();
    let (doc, report) = mapped(&layers);
    for n in 1..=20 {
        assert!(every_frame(&art(&doc, &n.to_string()).path_keys, 10));
    }
    assert_eq!(told(&report), 0);
}

#[test]
fn an_effect_value_with_too_many_levels_leaves_a_project_that_opens() {
    let deep = |levels: usize| (0..levels).fold(json!(1.0), |inside, _| json!([inside]));
    let layer = json!({
        "index": 1, "name": "Layer", "kind": "shape", "in_point": 0.0, "out_point": 4.0,
        "properties": [{ "match_name": "ADBE Effect Parade", "group": [
            { "match_name": "Acme Glow", "name": "Glow", "group": [
                { "match_name": "Acme Glow-0001", "value_type": "custom", "value": deep(3) },
                { "match_name": "Acme Glow-0002", "value_type": "custom", "value": deep(116) }
            ] }
        ] }]
    });
    let (doc, report) = mapped(&[layer]);
    let kept = &comp(&doc).layers[0].effects[0].extra["ae"]["params"];
    assert_eq!(kept[0]["value"], deep(3));
    assert_eq!(kept[1]["value"], Value::Null);
    let unread = |r: &Reason| matches!(r, Reason::PropertyUnreadable { match_name } if match_name == "Acme Glow-0002");
    assert!(report.rows.iter().any(|row| unread(&row.reason)));

    let saved = serde_json::to_string(&doc).unwrap();
    let opened: Result<Document, _> = read_with_blank_numbers_as_zero(&saved);
    assert!(opened.is_ok(), "{:?}", opened.err());
    let step = Op::Batch {
        ops: vec![Op::AddItem {
            index: 0,
            item: Box::new(doc.items[0].clone()),
        }],
    };
    let line = serde_json::to_string(&step).unwrap();
    let read: Result<Op, _> = read_with_blank_numbers_as_zero(&line);
    assert!(read.is_ok(), "{:?}", read.err());
}

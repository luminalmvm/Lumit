use super::*;
use crate::time::Rational;
use std::sync::Arc;

fn seconds(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

#[test]
fn a_composition_shorter_than_nothing_has_no_work_area() {
    let id = Uuid::now_v7();
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(Arc::new(
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": "Comp 1",
            "width": 1920,
            "height": 1080,
            "frame_rate": FrameRate::new(60, 1).unwrap(),
            "duration": Duration(seconds(30)),
            "background": LinearColour::BLACK,
            "layers": [],
        }))
        .unwrap(),
    )));
    let area = Op::SetWorkArea {
        comp: id,
        work_area: Some((CompTime(seconds(1)), CompTime(seconds(2)))),
    };
    let lasting = |length: Rational| Op::SetCompSettings {
        comp: id,
        name: "Comp 1".into(),
        width: 1920,
        height: 1080,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(length),
        background: LinearColour::BLACK,
    };
    let held = |doc: &Document| doc.comp(id).unwrap().work_area;

    apply(&mut doc, &area).unwrap();
    assert!(held(&doc).is_some());
    apply(&mut doc, &lasting(seconds(-5))).unwrap();
    assert_eq!(held(&doc), None);
    assert!(matches!(apply(&mut doc, &area), Err(OpError::InvalidSpan)));
    assert_eq!(held(&doc), None);
    apply(&mut doc, &lasting(seconds(30))).unwrap();
    apply(&mut doc, &area).unwrap();
    assert!(held(&doc).is_some());
}

use super::*;
use lumit_core::shape::ends::{StrokeEnds, BUTT, MITRE};

fn square(x: f64) -> ShapeItem {
    let path = BezierPath {
        vertices: vec![
            vertex(x, 10.0),
            vertex(x + 60.0, 10.0),
            vertex(x + 60.0, 70.0),
            vertex(x, 70.0),
        ],
        closed: true,
    };
    let white = LinearColour([1.0, 1.0, 1.0, 1.0]);
    let mut item = ShapeItem::filled("Square", path, white);
    item.stroke = item.fill.take();
    item.stroke_width = Property::fixed(8.0);
    item.stroke_ends = Some(Box::new(StrokeEnds::new(BUTT, MITRE)));
    item
}

fn exported(contents: Vec<ShapeEntry>, format: Format) -> Vec<u8> {
    let art = base_layer(
        "Art".into(),
        LayerKind::Shape { contents },
        r(1.0),
        TransformGroup::default(),
    );
    let main = comp("Main", 200, 200, 1, vec![art]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    let settings = Settings {
        format,
        ..Settings::default()
    };
    crate::export(&Arc::new(doc), id, &settings, &Stills)
        .unwrap()
        .bytes
}

fn drawn(trim: Option<f64>) -> String {
    let mut second = square(40.0);
    second.combine = 1;
    let mut contents = vec![ShapeEntry::Item(square(10.0)), ShapeEntry::Item(second)];
    if let Some(end) = trim {
        contents.push(ShapeEntry::Modifier(ShapeModifier {
            id: Uuid::now_v7(),
            name: "Trim".into(),
            kind: ModifierKind::Trim(Trim {
                start: Property::zero(),
                end: Property::fixed(end),
                offset: Property::zero(),
                extra: serde_json::Map::new(),
            }),
            own: false,
            hidden: false,
        }));
    }
    let svg = String::from_utf8(exported(contents, Format::Svg)).unwrap();
    let (_, after) = svg.split_once("<path d=\"").unwrap();
    after.split_once('"').unwrap().0.to_owned()
}

#[test]
fn a_combined_outline_keeps_its_first_corner() {
    let whole = drawn(None);
    assert!(whole.ends_with('Z'), "{whole}");
    let part = drawn(Some(50.0));
    assert!(!part.contains('Z'), "{part}");
}

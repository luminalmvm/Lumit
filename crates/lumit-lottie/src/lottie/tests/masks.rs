use super::*;

#[test]
fn an_svg_gives_a_mask_room_for_the_feather_an_expression_sets() {
    let width = |feather: Animation| {
        let art = ShapeItem::filled(
            "Card",
            Mask::rectangle(0.0, 0.0, 100.0, 100.0).path,
            LinearColour([1.0; 4]),
        );
        let contents = vec![ShapeEntry::Item(art)];
        let kind = LayerKind::Shape { contents };
        let mut card = base_layer("Card".into(), kind, r(1.0), at(0.0, 0.0));
        let mut mask = Mask::rectangle(10.0, 10.0, 80.0, 80.0);
        mask.feather.animation = feather;
        card.masks = vec![mask];
        let main = comp("Main", 200, 200, 1, vec![card]);
        let id = main.id;
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(main.into()));
        let settings = Settings {
            format: Format::Svg,
            ..Settings::default()
        };
        let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
        let svg = String::from_utf8(out.bytes).unwrap();
        let mask = svg.split("<mask ").nth(1).unwrap();
        let wide = mask.split(" width=\"").nth(1).unwrap();
        wide.split('"').next().unwrap().parse::<f64>().unwrap()
    };
    assert_eq!(
        width(Animation::Expression("20 * 2".into())),
        width(Animation::Static(40.0))
    );
}

#[test]
fn a_curved_path_reads_an_expression_on_its_other_row() {
    let square = BezierPath {
        vertices: vec![vertex(0.0, 0.0), vertex(20.0, 0.0), vertex(20.0, 20.0)],
        closed: true,
    };
    let kind = LayerKind::Shape {
        contents: vec![ShapeEntry::Item(ShapeItem::filled(
            "Square",
            square,
            LinearColour([1.0; 4]),
        ))],
    };
    let linear = |t: f64, v: f64| key(t, v, SideInterp::Linear, SideInterp::Linear);
    let tr = TransformGroup {
        motion_path: lumit_core::motion_path::MotionPath::Curved,
        position_x: keyed(vec![linear(0.0, 100.0), linear(2.0, 300.0)]),
        position_y: Property {
            animation: Animation::Expression("40 * time + 50".into()),
            extra: serde_json::Map::new(),
        },
        ..TransformGroup::default()
    };
    let dot = base_layer("Dot".into(), kind, r(2.0), tr);
    let main = comp("Main", 400, 400, 2, vec![dot]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    let settings = Settings {
        format: Format::Svg,
        ..Settings::default()
    };
    let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
    let svg = String::from_utf8(out.bytes).unwrap();
    let moved = svg.split("type=\"translate\"").nth(1).expect("a move");
    let places = moved.split("values=\"").nth(1).expect("places");
    let last = places
        .split('"')
        .next()
        .unwrap()
        .rsplit(';')
        .next()
        .unwrap();
    let y: f64 = last.rsplit([',', ' ']).next().unwrap().parse().unwrap();
    assert!((y - 130.0).abs() < 3.0, "{last}");
}

#[test]
fn an_svg_grows_the_hole_of_an_inverted_mask() {
    let operator = |inverted: bool| {
        let art = ShapeItem::filled(
            "Card",
            Mask::rectangle(0.0, 0.0, 100.0, 100.0).path,
            LinearColour([1.0; 4]),
        );
        let contents = vec![ShapeEntry::Item(art)];
        let kind = LayerKind::Shape { contents };
        let mut card = base_layer("Card".into(), kind, r(1.0), at(0.0, 0.0));
        let mut mask = Mask::rectangle(40.0, 40.0, 20.0, 20.0);
        mask.expansion = Property::fixed(5.0);
        mask.inverted = inverted;
        card.masks = vec![mask];
        let main = comp("Main", 200, 200, 1, vec![card]);
        let id = main.id;
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(main.into()));
        let settings = Settings {
            format: Format::Svg,
            ..Settings::default()
        };
        let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
        let svg = String::from_utf8(out.bytes).unwrap();
        let after = svg.split("<feMorphology operator=\"").nth(1).unwrap();
        after.split('"').next().unwrap().to_owned()
    };
    assert_eq!(operator(false), "dilate");
    assert_eq!(operator(true), "erode");
}

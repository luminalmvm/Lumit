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

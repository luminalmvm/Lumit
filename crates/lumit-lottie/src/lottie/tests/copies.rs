use lumit_core::fx::effects::template;
use lumit_core::template::{Control, ControlKind, Target, Template, Value as Set};

use super::*;
use crate::settings::TextMode;

#[test]
fn each_copy_of_a_template_keeps_its_own_words_and_timing() {
    let words = |text: &str| TextDocument {
        text: text.into(),
        expression: None,
        keys: None,
        number: None,
        size: 40.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: Vec::new(),
        captions: None,
        style: Box::default(),
        paragraph: Default::default(),
        extra: serde_json::Map::new(),
    };
    let kind = LayerKind::Text {
        document: words("Your name"),
    };
    let name = base_layer("Name".into(), kind, r(4.0), at(10.0, 50.0));
    let target = Target::Text { layer: name.id };
    let mut third = comp("Lower third", 400, 100, 4, vec![name]);
    let control = Control::new("name".into(), "Name".into(), ControlKind::Text, target);
    let made = Template {
        controls: vec![control],
        intro: Some(r(1.0)),
        outro: Some(r(3.0)),
        ..Template::default()
    };
    third.set_template(Some(&made));
    let copy = |label: &str, text: &str, seconds: f64| {
        let kind = LayerKind::Precomp { comp: third.id };
        let mut layer = base_layer(label.into(), kind, r(seconds), at(0.0, 0.0));
        let mut inst = template::instance_for(third.id, &made);
        let set = Set::Text(text.into());
        assert!(template::set_value(&mut inst, &made.controls[0], &set));
        layer.graph_inputs = Some(inst);
        layer
    };
    let layers = vec![copy("Long", "Ada", 8.0), copy("Short", "Grace", 1.0)];
    let main = comp("Main", 400, 100, 8, layers);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    doc.items.push(ProjectItem::Composition(third.into()));
    let doc = Arc::new(doc);
    let written = |doc: &Arc<Document>, id: Uuid, format: Format| {
        let settings = Settings {
            format,
            text: TextMode::Text,
            ..Settings::default()
        };
        let out = crate::export(doc, id, &settings, &Stills).unwrap();
        assert!(out.issues.iter().all(|i| doc.comp(i.comp).is_some()));
        String::from_utf8(out.bytes).unwrap()
    };
    let file = written(&doc, id, Format::Lottie);
    assert!(file.contains("Ada") && file.contains("Grace"));
    assert!(!file.contains("Your name"));
    let lottie: Value = serde_json::from_str(&file).unwrap();

    let file = written(&doc, id, Format::Svg);
    for (text, shown) in [("Ada", true), ("Grace", true), ("Your name", false)] {
        let kind = LayerKind::Text {
            document: words(text),
        };
        let alone = base_layer("Name".into(), kind, r(4.0), at(10.0, 50.0));
        let alone = comp("Alone", 400, 100, 4, vec![alone]);
        let id = alone.id;
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(alone.into()));
        let art = written(&Arc::new(doc), id, Format::Svg);
        let mut outlines = art.split(" d=\"").skip(1);
        let outline = outlines.next().and_then(|d| d.split('"').next()).unwrap();
        assert_eq!(file.contains(outline), shown, "{text}: {outline}");
    }

    let shows = |name: &str, frame: f64| play(&layer(&lottie["layers"], name)["tm"], frame)[0];
    for (frame, second) in [(15.0, 0.5), (30.0, 1.0), (120.0, 2.0), (210.0, 3.0)] {
        assert!((shows("Long", frame) - second).abs() < 1e-3, "at {frame}");
    }
    for (frame, second) in [(6.0, 0.4), (14.0, 14.0 / 15.0), (15.0, 3.0), (27.0, 3.8)] {
        assert!((shows("Short", frame) - second).abs() < 1e-2, "at {frame}");
    }
}

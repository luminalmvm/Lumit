use super::*;
use crate::settings::TextMode;
use lumit_core::captions::cues::{Cue, CueWord};
use lumit_core::captions::Captions;
use lumit_core::text::selector::{SelectorBasis, SelectorUnits};
use lumit_core::text::{Caps, TextAnimator};
use serde_json::json;

fn exported(document: TextDocument, text: TextMode) -> (Value, bool) {
    let title = base_layer(
        "Title".into(),
        LayerKind::Text { document },
        r(1.0),
        TransformGroup::default(),
    );
    let main = comp("Main", 400, 400, 1, vec![title]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    let settings = Settings {
        text,
        ..Settings::default()
    };
    let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
    let json: Value = serde_json::from_slice(&out.bytes).unwrap();
    let changed = crate::check::Outcome::Changed;
    let told = |i: &crate::check::Issue| i.reason == "text_animators" && i.outcome == changed;
    (
        layer(&json["layers"], "Title").clone(),
        out.issues.iter().any(told),
    )
}

fn words(animators: Vec<TextAnimator>) -> TextDocument {
    TextDocument {
        text: "Lumit".into(),
        expression: None,
        keys: None,
        number: None,
        size: 40.0,
        fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
        path: None,
        path_offset: Property::zero(),
        animators,
        captions: None,
        style: Box::default(),
        paragraph: Default::default(),
        extra: serde_json::Map::new(),
    }
}

#[test]
fn a_text_layers_letters_are_exported_as_they_are_set() {
    let mut off = TextAnimator::new("Off");
    off.position_y = Property::fixed(90.0);
    off.enabled = false;
    let mut half = TextAnimator::new("Half");
    half.position_y = Property::fixed(30.0);
    half.amount = Property::fixed(50.0);
    half.selector.basis = SelectorBasis::Lines;
    half.selector.units = SelectorUnits::Index;
    let mut document = words(vec![off, half.clone()]);
    document.style.caps = Caps::All;
    let (title, told) = exported(document, TextMode::Text);
    let animators = title["t"]["a"].as_array().unwrap();
    assert_eq!(animators.len(), 1);
    assert_eq!(animators[0]["s"]["a"]["k"], 50);
    assert_eq!(animators[0]["s"]["b"], 4);
    assert_eq!(animators[0]["s"]["r"], 2);
    assert_eq!(animators[0]["s"]["sm"]["k"], 0);
    assert_eq!(title["t"]["d"]["k"][0]["s"]["ca"], 1);
    assert!(!told);

    half.blur = Property::fixed(12.0);
    for mode in [TextMode::Text, TextMode::Shapes] {
        assert!(exported(words(vec![half.clone()]), mode).1, "{mode:?}");
    }
}

fn caption(words: &[&str], start: f64, offset: Option<[f64; 2]>) -> Cue {
    let step = 0.2;
    Cue {
        start: r(start),
        end: r(start + 0.4),
        words: words
            .iter()
            .enumerate()
            .map(|(i, w)| CueWord {
                text: (*w).into(),
                start: r(start + step * i as f64),
                end: r(start + step * (i + 1) as f64),
                speaker: None,
                emphasis: false,
            })
            .collect(),
        breaks: Vec::new(),
        label: None,
        dashes: false,
        item: None,
        offset,
        extra: serde_json::Map::new(),
    }
}

#[test]
fn a_caption_layers_captions_are_exported() {
    let mut document = words(Vec::new());
    document.text = String::new();
    document.captions = Some(Arc::new(Captions {
        source: None,
        cues: vec![
            caption(&["one"], 0.0, None),
            caption(&["later"], 0.5, Some([10.0, 60.0])),
        ],
        language: String::new(),
        limits: Default::default(),
        speakers: Vec::new(),
        extra: serde_json::Map::new(),
    }));

    let (title, _) = exported(document.clone(), TextMode::Text);
    let keys = title["t"]["d"]["k"].as_array().unwrap();
    let said: Vec<&str> = keys.iter().map(|k| k["s"]["t"].as_str().unwrap()).collect();
    assert_eq!(said, ["one", "", "later", ""]);

    let (title, _) = exported(document.clone(), TextMode::Shapes);
    let groups = title["shapes"].as_array().unwrap();
    assert_eq!(groups.len(), 2, "{groups:?}");
    let last = |g: &Value| g["it"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last(&groups[0])["p"]["k"], json!([10, 60]));
    assert_eq!(last(&groups[1])["p"]["k"], json!([0, 0]));

    let layer = base_layer(
        "Title".into(),
        LayerKind::Text { document },
        r(1.0),
        TransformGroup::default(),
    );
    let main = comp("Main", 400, 400, 1, vec![layer]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    let settings = Settings {
        format: Format::Svg,
        ..Settings::default()
    };
    let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
    let svg = String::from_utf8(out.bytes).unwrap();
    assert!(svg.contains("<path"), "{svg}");
    assert!(svg.contains("translate(10,60)"), "{svg}");
}

#[test]
fn a_text_layers_background_and_box_are_exported() {
    let mut document = words(Vec::new());
    document.style.plate_on = true;
    document.style.plate = LinearColour([1.0, 0.0, 0.0, 1.0]);
    let (title, _) = exported(document.clone(), TextMode::Shapes);
    let groups = title["shapes"].as_array().unwrap();
    assert_eq!(groups.len(), 6, "{groups:?}");
    let lowest = groups[5]["it"][0]["it"].as_array().unwrap();
    let kinds: Vec<&str> = lowest.iter().map(|i| i["ty"].as_str().unwrap()).collect();
    assert!(kinds.contains(&"rc") || kinds.contains(&"sh"), "{kinds:?}");
    let fill = lowest.iter().find(|i| i["ty"] == "fl").unwrap();
    assert_eq!(fill["c"]["k"][0], 1);
    assert_eq!(fill["c"]["k"][1], 0);

    let title = base_layer(
        "Title".into(),
        LayerKind::Text {
            document: document.clone(),
        },
        r(1.0),
        TransformGroup::default(),
    );
    let main = comp("Main", 400, 400, 1, vec![title]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(main.into()));
    let settings = Settings {
        format: crate::settings::Format::Svg,
        ..Settings::default()
    };
    let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
    let svg = String::from_utf8(out.bytes).unwrap().to_lowercase();
    assert!(svg.contains(&format!("#{:06x}", 0xff0000)), "{svg}");

    document.style.plate_on = false;
    document.style.fill_on = false;
    document.style.stroke_on = true;
    document.text = "one two three four".into();
    document.paragraph.box_width = 90.0;
    let (title, _) = exported(document, TextMode::Text);
    let said = &title["t"]["d"]["k"][0]["s"];
    let lines = said["t"].as_str().unwrap();
    assert!(lines.contains('\r'), "{lines:?}");
    assert_eq!(lines.replace('\r', " "), "one two three four");
    assert!(said.get("fc").is_none());
}

#[test]
fn styled_letters_move_in_an_svg() {
    let mut push = TextAnimator::new("Push");
    push.position_x = Property::fixed(5.0);
    push.position_y = Property::fixed(30.0);
    let mut document = words(vec![push]);
    document.text = "ab\ncd".into();
    document.style.kerning = lumit_core::text::Kerning::Metrics;
    document.paragraph.align = lumit_core::text::TextAlign::Centre;
    let pushed = |document: &TextDocument| {
        let title = base_layer(
            "Title".into(),
            LayerKind::Text {
                document: document.clone(),
            },
            r(1.0),
            TransformGroup::default(),
        );
        let main = comp("Main", 400, 400, 1, vec![title]);
        let id = main.id;
        let mut doc = Document::new();
        doc.items.push(ProjectItem::Composition(main.into()));
        let settings = Settings {
            format: crate::settings::Format::Svg,
            ..Settings::default()
        };
        let out = crate::export(&Arc::new(doc), id, &settings, &Stills).unwrap();
        assert!(out.issues.is_empty(), "{:?}", out.issues);
        let svg = String::from_utf8(out.bytes).unwrap();
        let at = |s: &str| -> Option<[f64; 2]> {
            let (x, y) = s.split(')').next()?.split_once(',')?;
            Some([x.parse().ok()?, y.parse().ok()?])
        };
        svg.split("<g opacity=\"1\">")
            .skip(1)
            .map(|letter| {
                let mut places = letter.split("translate(").skip(1).filter_map(at);
                let (to, from) = (places.next().unwrap(), places.next().unwrap());
                [to[0] + from[0], to[1] + from[1]]
            })
            .collect::<Vec<_>>()
    };
    let near = |got: Vec<[f64; 2]>, want: [f64; 2]| {
        assert_eq!(got.len(), 4, "{got:?}");
        for g in got {
            assert!(
                (g[0] - want[0]).abs() < 0.01 && (g[1] - want[1]).abs() < 0.01,
                "{g:?}"
            );
        }
    };
    near(pushed(&document), [5.0, 30.0]);
    document.paragraph.orientation = lumit_core::text::orientation::TextOrientation::Vertical;
    near(pushed(&document), [-30.0, 5.0]);
}

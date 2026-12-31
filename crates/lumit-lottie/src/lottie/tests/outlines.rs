use super::*;
use lumit_core::oklab;
use lumit_core::shape::colour;
use lumit_core::shape::ends::{StrokeEnds, BUTT, MITRE};
use lumit_core::shape::gradient::{StrokeGradient, LINEAR, RADIAL};
use lumit_core::shape::GradientStop;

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

const RED: [f32; 3] = [1.0, 0.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];

fn half_way() -> [f64; 3] {
    let mixed = oklab::mix(RED, BLUE, 0.5, oklab::OKLAB);
    crate::colour::rec709_display(mixed.map(f64::from))
}

fn near(got: &[f64], want: [f64; 3]) {
    for (g, w) in got.iter().zip(want) {
        assert!((g - w).abs() < 0.01, "{got:?}, not {want:?}");
    }
}

fn solid(rgb: [f32; 3]) -> [Property; 4] {
    colour::still(LinearColour([rgb[0], rgb[1], rgb[2], 1.0]))
}

fn number(tag: &str, name: &str) -> f64 {
    let (_, after) = tag.split_once(&format!(" {name}=\"")).unwrap();
    after.split_once('"').unwrap().0.parse().unwrap()
}

#[test]
fn a_shapes_gradients_are_exported_as_they_are_drawn() {
    let mut item = square(10.0);
    item.fill = Some(solid(RED));
    item.gradient = RADIAL;
    item.gradient_mixing = oklab::PROJECT;
    item.gradient_colour = Some(solid(BLUE));
    item.gradient_start_x = Property::fixed(40.0);
    item.gradient_start_y = Property::fixed(40.0);
    item.gradient_end_x = Property::fixed(80.0);
    item.gradient_end_y = Property::fixed(40.0);
    item.gradient_highlight = Property::fixed(50.0);
    item.gradient_highlight_angle = Property::fixed(90.0);
    item.stroke = Some(solid(RED));
    item.stroke_gradient = Some(StrokeGradient {
        kind: LINEAR,
        colour: Some(solid(BLUE)),
        start_x: Property::fixed(10.0),
        start_y: Property::fixed(10.0),
        end_x: Property::fixed(70.0),
        end_y: Property::fixed(10.0),
        start_opacity: Property::fixed(100.0),
        end_opacity: Property::fixed(100.0),
        start_position: Property::zero(),
        end_position: Property::fixed(100.0),
        midpoints: lumit_core::shape::gradient::middles(),
        highlight: Property::zero(),
        highlight_angle: Property::zero(),
        stops: Vec::new(),
        mixing: oklab::PROJECT,
        extra: serde_json::Map::new(),
    });
    let contents = vec![ShapeEntry::Item(item)];

    let svg = String::from_utf8(exported(contents.clone(), Format::Svg)).unwrap();
    assert!(svg.contains(" stroke=\"url(#"), "{svg}");
    let (_, radial) = svg.split_once("<radialGradient").unwrap();
    assert!((number(radial, "fx") - 40.0).abs() < 0.01);
    assert!((number(radial, "fy") - 60.0).abs() < 0.01);
    let [r, g, b] = half_way();
    let middle = crate::colour::hex([r, g, b]);
    assert_eq!(svg.matches(&middle).count(), 2, "{middle} in {svg}");

    let json: Value = serde_json::from_slice(&exported(contents, Format::Lottie)).unwrap();
    let group = &json["layers"][0]["shapes"][0]["it"];
    for ty in ["gf", "gs"] {
        let items = group.as_array().unwrap();
        let ramp = items.iter().find(|i| i["ty"] == ty).unwrap();
        let count = ramp["g"]["p"].as_u64().unwrap() as usize;
        let flat: Vec<f64> = serde_json::from_value(ramp["g"]["k"]["k"].clone()).unwrap();
        let mut stops = flat[..count * 4].chunks(4);
        near(&stops.find(|s| s[0] == 0.5).unwrap()[1..], half_way());
        if ty == "gf" {
            assert_eq!(ramp["h"]["k"], 50);
            assert_eq!(ramp["a"]["k"], 90);
        }
    }
}

#[test]
fn a_ramp_has_one_count_of_colours_while_a_stop_passes_a_moved_end() {
    let mut item = square(10.0);
    item.fill = Some(solid(RED));
    item.gradient = RADIAL;
    item.gradient_colour = Some(solid(BLUE));
    item.gradient_end_x = Property::fixed(80.0);
    item.gradient_start_position = Property::fixed(20.0);
    item.gradient_stops = vec![GradientStop {
        position: keyed(vec![
            key(0.0, 0.0, SideInterp::Linear, SideInterp::Linear),
            key(1.0, 50.0, SideInterp::Linear, SideInterp::Linear),
        ]),
        colour: solid(BLUE),
        opacity: Property::fixed(100.0),
        midpoint: 20.0,
    }];
    item.gradient_midpoints = [80.0, 100.0];
    let bytes = exported(vec![ShapeEntry::Item(item)], Format::Lottie);
    let json: Value = serde_json::from_slice(&bytes).unwrap();
    let group = json["layers"][0]["shapes"][0]["it"].as_array().unwrap();
    let ramp = &group.iter().find(|i| i["ty"] == "gf").unwrap()["g"];
    let count = ramp["p"].as_u64().unwrap() as usize;
    let keys = ramp["k"]["k"].as_array().unwrap();
    assert!(keys.len() > 1);
    for colours in keys.iter().filter_map(|k| k["s"].as_array()) {
        assert_eq!(colours.len(), keys[0]["s"].as_array().unwrap().len());
        let (stops, opacities) = colours.split_at(count * 4);
        for (list, width) in [(stops, 4), (opacities, 2)] {
            let places: Vec<f64> = list.chunks(width).map(|s| s[0].as_f64().unwrap()).collect();
            assert!(places.len() > 1 && places.is_sorted(), "{places:?}");
        }
    }
}

#[test]
fn a_keyed_colour_is_exported_through_the_colours_lumit_shows() {
    let mut item = square(10.0);
    item.stroke = None;
    let mut fill = solid(RED);
    for (channel, (from, to)) in fill.iter_mut().zip(RED.into_iter().zip(BLUE)) {
        *channel = keyed(vec![
            key(0.0, f64::from(from), SideInterp::Linear, SideInterp::Linear),
            key(1.0, f64::from(to), SideInterp::Linear, SideInterp::Linear),
        ]);
    }
    item.fill = Some(fill);
    let contents = vec![ShapeEntry::Item(item)];
    let json: Value = serde_json::from_slice(&exported(contents.clone(), Format::Lottie)).unwrap();
    let rate = json["fr"].as_f64().unwrap();
    let group = json["layers"][0]["shapes"][0]["it"].as_array().unwrap();
    let fill = group.iter().find(|i| i["ty"] == "fl").unwrap();
    near(&play(&fill["c"], rate / 2.0), half_way());
    let svg = String::from_utf8(exported(contents, Format::Svg)).unwrap();
    let [r, g, b] = half_way();
    assert!(svg.contains(&crate::colour::hex([r, g, b])), "{svg}");
}

#[test]
fn a_dashed_polygon_is_one_the_web_player_reads() {
    let mut polygon = square(10.0);
    polygon.primitive = Some(ShapePrimitive {
        kind: 2,
        outer_radius: Property::fixed(40.0),
        ..ball_layer_primitive()
    });
    polygon.dashes = [9.0, 4.0, 2.0, 4.0].map(Property::fixed).to_vec();
    let bytes = exported(vec![ShapeEntry::Item(polygon)], Format::Lottie);
    let file: Value = serde_json::from_slice(&bytes).unwrap();
    let parts = file["layers"][0]["shapes"][0]["it"].as_array().unwrap();
    let part = |ty: &str| parts.iter().find(|p| p["ty"] == ty).unwrap();
    assert!(part("sr").get("ir").is_none() && part("sr").get("is").is_none());
    let dashes = part("st")["d"].as_array().unwrap();
    let names: std::collections::HashSet<_> = dashes.iter().map(|d| d["nm"].as_str()).collect();
    assert_eq!(names.len(), 5);
}

#[test]
fn a_see_through_solid_keeps_its_opacity() {
    let def = lumit_core::model::SolidDef {
        id: Uuid::now_v7(),
        name: "Tint".into(),
        colour: LinearColour([1.0, 0.0, 0.0, 0.25]),
        width: 640,
        height: 360,
        extra: serde_json::Map::new(),
    };
    let kind = LayerKind::Solid { def: def.id };
    let layer = base_layer("Tint".into(), kind, r(1.0), at(0.0, 0.0));
    let main = comp("Main", 640, 360, 1, vec![layer]);
    let id = main.id;
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(def));
    doc.items.push(ProjectItem::Composition(main.into()));
    let out = crate::export(&Arc::new(doc), id, &Settings::default(), &Stills).unwrap();
    let made: Value = serde_json::from_slice(&out.bytes).unwrap();
    let drawn = made["layers"][0]["shapes"][0]["it"].as_array().unwrap();
    let fill = drawn.iter().find(|item| item["ty"] == "fl").unwrap();
    assert_eq!(fill["o"]["k"].as_f64(), Some(25.0));
}

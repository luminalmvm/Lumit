#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::f64::consts::PI;

use lumit_core::anim::{Animation, Property};
use lumit_core::model::{Composition, Layer, LayerKind, LightFalloff, LightKind, ProjectItem};
use lumit_core::time::{FrameRate, Rational};
use lumit_import::blender::import;

fn comp(fixture: &str) -> Composition {
    let path = format!("{}/tests/fixtures/{fixture}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let imported = import(&text, "fallback").unwrap();
    match imported.items.as_slice() {
        [ProjectItem::Composition(comp)] if comp.id == imported.comp => (**comp).clone(),
        other => panic!("expected one composition, got {other:?}"),
    }
}

fn layer<'a>(comp: &'a Composition, name: &str) -> &'a Layer {
    comp.layers.iter().find(|l| l.name == name).unwrap()
}

fn ends(p: &Property) -> ((Rational, f64), (Rational, f64)) {
    let Animation::Keyframed(keys) = &p.animation else {
        panic!("expected keys, got {:?}", p.animation);
    };
    let (first, last) = (keys.first().unwrap(), keys.last().unwrap());
    ((first.time, first.value), (last.time, last.value))
}

fn still(p: &Property) -> f64 {
    match p.animation {
        Animation::Static(v) => v,
        ref other => panic!("expected a fixed value, got {other:?}"),
    }
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-4, "{a} is not {b}");
}

fn keyed(p: &Property, first: f64, last: f64) {
    let ((t0, v0), (t1, v1)) = ends(p);
    assert_eq!(t0, Rational::ZERO);
    assert_eq!(t1, Rational::new(11, 24).unwrap());
    near(v0, first);
    near(v1, last);
}

#[test]
fn a_blender_export_becomes_a_comp_of_its_cameras_lights_and_nulls() {
    let comp = comp("blender-stock.jsx");
    assert_eq!(comp.name, "test");
    assert_eq!((comp.width, comp.height), (1920, 1080));
    assert_eq!(comp.frame_rate, FrameRate::new(24, 1).unwrap());
    assert_eq!(comp.duration.0, Rational::new(1, 2).unwrap());
    let names: Vec<&str> = comp.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Camera",
            "Area",
            "Spot",
            "Sun",
            "Point",
            "Floor_mark",
            "Target"
        ]
    );
    assert!(comp
        .layers
        .iter()
        .all(|l| l.in_point.0 == Rational::ZERO && l.out_point.0 == comp.duration.0));

    let camera = layer(&comp, "Camera");
    let t = &camera.transform;
    keyed(&t.position_x, 960.0, 1260.0);
    keyed(&t.position_y, 340.0, 240.0);
    keyed(&t.position_z, -800.0, -600.0);
    keyed(&t.orientation[0], -10.000002, -21.880235);
    keyed(&t.orientation[1], 0.0, -23.398963);
    keyed(&t.orientation[2], 0.0, -9.061593);
    let LayerKind::Camera { zoom, options, .. } = &camera.kind else {
        panic!("not a camera");
    };
    keyed(zoom, 1866.666667, 3733.333333);
    assert!(!options.two_node && !options.depth_of_field);

    for (name, kind, intensity) in [
        ("Point", LightKind::Point, 50_000.0 / (PI * PI)),
        ("Sun", LightKind::Parallel, 600.0 / PI),
        ("Spot", LightKind::Spot, 50_000.0 / (PI * PI)),
        ("Area", LightKind::Area, 200_000.0 / (PI * PI)),
    ] {
        let LayerKind::Light { light } = &layer(&comp, name).kind else {
            panic!("{name} is not a light");
        };
        assert_eq!(light.kind, kind, "{name}");
        near(still(&light.intensity), intensity);
        near(still(&light.colour[1]), 0.8);
        let falloff = if kind == LightKind::Parallel {
            LightFalloff::None
        } else {
            LightFalloff::InverseSquareClamped
        };
        assert_eq!(light.falloff, falloff, "{name}");
    }

    let target = layer(&comp, "Target");
    assert!(matches!(target.kind, LayerKind::Null) && target.switches.three_d);
    keyed(&target.transform.position_x, 960.0, 1160.0);
    keyed(&target.transform.position_z, 0.0, 100.0);
    near(
        still(&layer(&comp, "Floor_mark").transform.position_z),
        200.0,
    );

    let ours = self::comp("blender-cameras.jsx");
    let LayerKind::Camera { options, .. } = &layer(&ours, "Camera").kind else {
        panic!("not a camera");
    };
    assert!(options.depth_of_field);
    near(still(&options.focus_distance), 600.0);
    keyed(&options.aperture, 66.666668, 133.333336);
    keyed(&options.blur_level, 17.716535, 16.791045);
    let LayerKind::Light { light } = &layer(&ours, "Area").kind else {
        panic!("not a light");
    };
    near(still(&light.size[0]), 200.0);
    near(still(&light.size[1]), 100.0);
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::mesh_shape::MeshShape;
use lumit_core::model::{
    Document, EffectValue, Layer, LayerKind, LightDef, LightKind, LinearColour, ProjectItem,
    ShadowMode, SolidDef, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::time::Rational;
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 96;
const MIDDLE: f64 = SIZE as f64 / 2.0;

#[derive(Clone, Copy)]
struct Look {
    cloud: ShadowMode,
    sun_shadows: bool,
    lens: bool,
    shutter: bool,
}

const PLAIN: Look = Look {
    cloud: ShadowMode::On,
    sun_shadows: false,
    lens: false,
    shutter: false,
};

fn add(doc: &mut Document, comp: Uuid, layer: Layer) {
    let op = Op::AddLayer {
        comp,
        index: 0,
        layer: Box::new(layer),
    };
    apply(doc, &op).unwrap();
}

fn placed(
    doc: &Document,
    comp: Uuid,
    kind: LayerKind,
    anchor: f64,
    (x, y, z): (f64, f64, f64),
    scale: (f64, f64, f64),
) -> Layer {
    let duration = doc.comp(comp).unwrap().duration.0;
    let mut layer = lumit_core::edits::base_layer(
        "Layer".into(),
        kind,
        duration,
        TransformGroup {
            anchor_x: Property::fixed(anchor),
            anchor_y: Property::fixed(anchor),
            position_x: Property::fixed(MIDDLE + x),
            position_y: Property::fixed(MIDDLE + y),
            position_z: Property::fixed(z),
            scale_x: Property::fixed(scale.0),
            scale_y: Property::fixed(scale.1),
            scale_z: Property::fixed(scale.2),
            ..TransformGroup::default()
        },
    );
    layer.switches.three_d = true;
    layer
}

fn key(value: f64, seconds: i64) -> Keyframe {
    Keyframe {
        time: Rational::new(seconds, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    }
}

fn scene(look: Look) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let grey = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: grey,
        name: "Grey".into(),
        colour: LinearColour([0.2, 0.2, 0.2, 1.0]),
        width: 1000,
        height: 1000,
        extra: serde_json::Map::new(),
    }));
    let solid = LayerKind::Solid { def: grey };
    let wall = placed(
        &doc,
        comp,
        solid.clone(),
        500.0,
        (0.0, 0.0, 6000.0),
        (2000.0, 2000.0, 100.0),
    );
    add(&mut doc, comp, wall);

    let ball = LayerKind::Mesh {
        shape: MeshShape::Sphere,
    };
    let ball = placed(
        &doc,
        comp,
        ball,
        0.0,
        (1800.0, -1500.0, 3000.0),
        (1500.0, 1500.0, 1500.0),
    );
    add(&mut doc, comp, ball);

    let mut cloud = placed(
        &doc,
        comp,
        solid,
        500.0,
        (-200.0, 0.0, -2000.0),
        (400.0, 300.0, 200.0),
    );
    let mut rows = lumit_core::fx::builtins::instantiate("cloud").unwrap();
    for p in &mut rows.params {
        match p.id.as_str() {
            "coverage" => p.value = EffectValue::Float(Property::fixed(90.0)),
            "cloud_size" => p.value = EffectValue::Float(Property::fixed(2000.0)),
            "detail_size" => p.value = EffectValue::Float(Property::fixed(500.0)),
            "quality" => p.value = EffectValue::Choice(0),
            "endless" => p.value = EffectValue::Bool(false),
            _ => {}
        }
    }
    cloud.effects = vec![rows];
    cloud.transform.material.casts_shadows = look.cloud;
    add(&mut doc, comp, cloud);

    let sun = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Parallel,
            casts_shadows: look.sun_shadows,
            ..LightDef::default()
        }),
    };
    let at = (-3000.0, -4000.0, -30000.0);
    let sun = placed(&doc, comp, sun, 0.0, at, (100.0, 100.0, 100.0));
    add(&mut doc, comp, sun);

    let zoom = f64::from(SIZE);
    let mut options = lumit_core::camera_options::CameraOptions::fresh(zoom, (MIDDLE, MIDDLE, 0.0));
    options.depth_of_field = look.lens;
    options.focus_distance = Property::fixed(12000.0);
    options.aperture = Property::fixed(6000.0);
    let camera = LayerKind::Camera {
        zoom: Property::fixed(zoom),
        options: Box::new(options),
        solve_link: None,
        correction_base: None,
    };
    let at = (0.0, 0.0, -6000.0);
    let mut camera = placed(&doc, comp, camera, 0.0, at, (100.0, 100.0, 100.0));
    camera.switches.three_d = false;
    if look.shutter {
        camera.transform.position_x = Property {
            animation: Animation::Keyframed(vec![key(MIDDLE, 0), key(MIDDLE + 60000.0, 1)]),
            ..camera.transform.position_x
        };
    }
    add(&mut doc, comp, camera);

    let mut c = doc.comp(comp).unwrap().clone();
    c.motion_blur.enabled = look.shutter;
    for layer in &mut c.layers {
        layer.switches.motion_blur = look.shutter;
    }
    for item in &mut doc.items {
        if let ProjectItem::Composition(kept) = item {
            *kept = c.clone().into();
        }
    }
    (Arc::new(doc), comp)
}

fn draw(shared: &mut HeadlessRenderer, look: Look) -> Vec<u8> {
    let (doc, comp) = scene(look);
    let (rgba, ..) = shared.render_rgba(&doc, comp, 0, 1.0).unwrap();
    rgba
}

fn darker(open: &[u8], shaded: &[u8]) -> usize {
    open.chunks_exact(4)
        .zip(shaded.chunks_exact(4))
        .filter(|(o, s)| o[0] > s[0].saturating_add(20))
        .count()
}

fn edges(rgba: &[u8]) -> u64 {
    let row = SIZE as usize * 4;
    rgba.chunks_exact(row)
        .skip(SIZE as usize / 2)
        .flat_map(|r| r.chunks_exact(4).zip(r.chunks_exact(4).skip(1)))
        .map(|(a, b)| u64::from(a[0].abs_diff(b[0])).pow(2))
        .sum()
}

#[test]
fn a_cloud_shades_the_scene_and_blurs_in_front_of_it() {
    let Ok(mut shared) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut draw = |look: Look| draw(&mut shared, look);
    let hidden = Look {
        cloud: ShadowMode::Only,
        ..PLAIN
    };
    let open = draw(hidden);
    let shaded = draw(Look {
        sun_shadows: true,
        ..hidden
    });
    let shade = darker(&open, &shaded);
    let sharp = edges(&draw(PLAIN));
    let lens = edges(&draw(Look {
        lens: true,
        ..PLAIN
    }));
    let moving = edges(&draw(Look {
        shutter: true,
        ..PLAIN
    }));
    assert!((80..400).contains(&shade), "{shade} pixels in shadow");
    assert!(lens * 3 < sharp * 2, "still sharp: {lens} of {sharp}");
    assert!(moving * 3 < sharp * 2, "no smear: {moving} of {sharp}");
}

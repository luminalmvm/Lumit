#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::mask::{BezierPath, Mask, MaskMode, Vertex};
use lumit_core::model::{
    Document, EffectInstance, EffectValue, Layer, LayerKind, LightDef, LightKind, LinearColour,
    TextDocument, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};
use lumit_core::text::{
    orientation::TextOrientation, AnimatorAxis, ParagraphStyle, TextAlign, TextStyle,
};
use lumit_core::time::Rational;
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 320;

fn comp() -> (Document, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        ..CompSettings::default()
    };
    let (id, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    (doc, id)
}

fn add(doc: &mut Document, comp: Uuid, layer: Layer) {
    apply(
        doc,
        &Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        },
    )
    .unwrap();
}

fn base(doc: &Document, comp: Uuid, name: &str, kind: LayerKind) -> Layer {
    let duration = doc.comp(comp).unwrap().duration.0;
    let f = f64::from(SIZE);
    let mut layer = lumit_core::edits::base_layer(
        name.into(),
        kind,
        duration,
        TransformGroup {
            position_x: Property::fixed(f * 0.5),
            position_y: Property::fixed(f * 0.5),
            anchor_x: Property::fixed(f * 0.25),
            anchor_y: Property::fixed(f * 0.25),
            ..TransformGroup::default()
        },
    );
    layer.switches.three_d = true;
    layer
}

fn square() -> Vec<ShapeEntry> {
    let corner = |x: f64, y: f64| Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let path = BezierPath {
        vertices: vec![
            corner(0.0, 0.0),
            corner(160.0, 0.0),
            corner(160.0, 160.0),
            corner(0.0, 160.0),
        ],
        closed: true,
    };
    vec![ShapeEntry::Item(ShapeItem::filled(
        "Square",
        path,
        LinearColour([0.8, 0.2, 0.1, 1.0]),
    ))]
}

fn geometry(depth: f64, bevel: f64) -> Vec<Option<EffectInstance>> {
    let mut rows = lumit_core::fx::builtins::instantiate(lumit_core::extrude::MATCH_NAME).unwrap();
    for (id, value) in [("extrusion_depth", depth), ("bevel_depth", bevel)] {
        let p = rows.params.iter_mut().find(|p| p.id == id).unwrap();
        p.value = EffectValue::Float(Property::fixed(value));
    }
    vec![Some(rows)]
}

fn lit(doc: &mut Document, comp: Uuid) {
    let kind = LayerKind::Light {
        light: Box::new(LightDef {
            kind: LightKind::Parallel,
            ..LightDef::default()
        }),
    };
    let mut key = base(doc, comp, "Key", kind);
    let f = f64::from(SIZE);
    key.transform.position_x = Property::fixed(f * 0.2);
    key.transform.position_y = Property::fixed(f * 0.1);
    key.transform.position_z = Property::fixed(-f);
    add(doc, comp, key);
}

fn render(doc: Document, comp: Uuid) -> Vec<u8> {
    let doc = Arc::new(doc);
    let mut shared = HeadlessRenderer::shared().unwrap();
    let (rgba, ..) = shared.render_rgba(&doc, comp, 0, 1.0).unwrap();
    rgba
}

/// The box round the pixels that aren't the ground, as (left, top, right,
/// bottom). The ground is the corner's colour.
fn ink(rgba: &[u8]) -> (u32, u32, u32, u32) {
    let (mut a, mut b, mut c, mut d) = (SIZE, SIZE, 0, 0);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let at = ((y * SIZE + x) * 4) as usize;
            if rgba[at..at + 3]
                .iter()
                .zip(rgba)
                .any(|(p, g)| p.abs_diff(*g) > 24)
            {
                (a, b, c, d) = (a.min(x), b.min(y), c.max(x), d.max(y));
            }
        }
    }
    (a, b, c, d)
}

#[test]
fn nought_is_the_flat_picture() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let (mut doc, id) = comp();
    let kind = LayerKind::Shape { contents: square() };
    let layer = base(&doc, id, "Flat", kind);
    add(&mut doc, id, layer);
    let flat = render(doc, id);

    let (mut doc, id) = comp();
    let kind = LayerKind::Shape { contents: square() };
    let mut layer = base(&doc, id, "Nought", kind);
    layer.transform.material.geometry = geometry(0.0, 0.0);
    add(&mut doc, id, layer);
    assert_eq!(flat, render(doc, id));
}

#[test]
fn depth_keeps_the_front_and_shows_a_side() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let (mut doc, id) = comp();
    let mut flat = base(&doc, id, "Flat", LayerKind::Shape { contents: square() });
    add(&mut doc, id, flat.clone());
    let outline = ink(&render(doc, id));

    let (mut doc, id) = comp();
    flat.transform.material.geometry = geometry(80.0, 0.0);
    add(&mut doc, id, flat.clone());
    lit(&mut doc, id);
    let front = ink(&render(doc.clone(), id));
    for (a, b) in [
        (outline.0, front.0),
        (outline.1, front.1),
        (outline.2, front.2),
        (outline.3, front.3),
    ] {
        assert!(a.abs_diff(b) <= 1, "{outline:?} became {front:?}");
    }

    let layer = doc.comp_mut(id).unwrap().layers.iter_mut();
    for l in layer.filter(|l| l.name == "Flat") {
        l.transform.rotation_y = Property::fixed(40.0);
    }
    let turned = render(doc.clone(), id);
    let wide = ink(&turned);
    assert!(
        wide.2 - wide.0 > 160 * 3 / 4,
        "a turned solid shows little: {wide:?}"
    );
    let mut shades: Vec<u8> = turned.chunks_exact(4).map(|p| p[0]).collect();
    shades.sort_unstable();
    shades.dedup();
    assert!(shades.len() > 2, "one flat colour: {shades:?}");
}

#[test]
fn a_text_draws_and_an_empty_one_is_nothing() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let document = |text: &str| TextDocument {
        text: text.into(),
        expression: None,
        keys: None,
        number: None,
        size: 120.0,
        fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
        path: None,
        path_offset: Property::zero(),
        animators: Vec::new(),
        style: Box::default(),
        paragraph: Default::default(),
        captions: None,
        extra: serde_json::Map::new(),
    };
    for (text, shows) in [("Ae", true), ("", false)] {
        let (mut doc, id) = comp();
        let kind = LayerKind::Text {
            document: document(text),
        };
        let mut layer = base(&doc, id, "Title", kind);
        layer.transform.material.geometry = geometry(30.0, 4.0);
        add(&mut doc, id, layer);
        lit(&mut doc, id);
        let picture = render(doc, id);
        assert_eq!(ink(&picture).2 > 0, shows);
    }
}

#[test]
fn a_keyed_character_offset_changes_the_solid_letters() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let picture = |text: &str, offset: Property, frame: u64| {
        let (mut doc, id) = comp();
        let mut animator = lumit_core::text::TextAnimator::new("Offset");
        animator.character_offset = offset;
        let mut document = TextDocument {
            text: text.into(),
            expression: None,
            keys: None,
            number: None,
            size: 120.0,
            fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
            path: None,
            path_offset: Property::zero(),
            animators: Vec::new(),
            style: Box::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        };
        document.animators = vec![animator];
        let mut layer = base(&doc, id, "Title", LayerKind::Text { document });
        layer.transform.material.geometry = geometry(30.0, 4.0);
        add(&mut doc, id, layer);
        lit(&mut doc, id);
        let mut shared = HeadlessRenderer::shared().unwrap();
        let (rgba, ..) = shared.render_rgba(&Arc::new(doc), id, frame, 1.0).unwrap();
        rgba
    };
    let key = |second: i64, value: f64| Keyframe {
        time: Rational::new(second, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Hold,
    };
    let keyed = || Property {
        animation: Animation::Keyframed(vec![key(0, 0.0), key(1, 1.0)]),
        extra: serde_json::Map::new(),
    };
    let still = Property::zero;
    assert_eq!(picture("Ab", keyed(), 0), picture("Ab", still(), 0));
    assert_eq!(picture("Ab", keyed(), 60), picture("Bc", still(), 0));
}

#[test]
fn solid_letters_sliding_along_a_path_are_motion_blurred() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let key = |second: i64, value: f64| Keyframe {
        time: Rational::new(second, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let picture = |blurred: bool| {
        let (mut doc, id) = comp();
        let corner = |x: f64| Vertex {
            pos: (x, 100.0),
            tan_in: (0.0, 0.0),
            tan_out: (0.0, 0.0),
        };
        let mut line = lumit_core::mask::Mask::rectangle(0.0, 0.0, 300.0, 100.0);
        line.path = BezierPath {
            vertices: vec![corner(0.0), corner(300.0)],
            closed: false,
        };
        let document = TextDocument {
            text: "I".into(),
            expression: None,
            keys: None,
            number: None,
            size: 120.0,
            fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
            path: Some(line.id),
            path_offset: Property {
                animation: Animation::Keyframed(vec![key(0, 40.0), key(1, 1240.0)]),
                extra: serde_json::Map::new(),
            },
            animators: Vec::new(),
            style: Box::default(),
            paragraph: Default::default(),
            captions: None,
            extra: serde_json::Map::new(),
        };
        let mut layer = base(&doc, id, "Title", LayerKind::Text { document });
        layer.masks = vec![line];
        layer.switches.motion_blur = blurred;
        layer.transform.material.geometry = geometry(30.0, 4.0);
        add(&mut doc, id, layer);
        lit(&mut doc, id);
        doc.comp_mut(id).unwrap().motion_blur.enabled = true;
        let mut shared = HeadlessRenderer::shared().unwrap();
        let (rgba, ..) = shared.render_rgba(&Arc::new(doc), id, 4, 1.0).unwrap();
        rgba
    };
    let (sharp, blurred) = (picture(false), picture(true));
    assert!(ink(&sharp).2 > 0, "the letter draws");
    assert_ne!(sharp, blurred);
}

#[test]
fn overlapping_fills_keep_their_order_when_turned() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let corner = |x: f64, y: f64| Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let block = |x: f64, c: [f32; 4]| {
        let vertices = vec![
            corner(x, 0.0),
            corner(x + 120.0, 0.0),
            corner(x + 120.0, 120.0),
            corner(x, 120.0),
        ];
        let path = BezierPath {
            vertices,
            closed: true,
        };
        ShapeEntry::Item(ShapeItem::filled("Block", path, LinearColour(c)))
    };
    let contents = vec![
        block(0.0, [1.0, 0.0, 0.0, 1.0]),
        block(60.0, [0.0, 0.0, 1.0, 1.0]),
    ];
    let (mut doc, id) = comp();
    let mut layer = base(&doc, id, "Blocks", LayerKind::Shape { contents });
    layer.transform.anchor_x = Property::fixed(90.0);
    layer.transform.anchor_y = Property::fixed(60.0);
    layer.transform.rotation_y = Property::fixed(-30.0);
    layer.transform.material.geometry = geometry(10.0, 0.0);
    add(&mut doc, id, layer);
    let picture = render(doc, id);
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    let (r, b) = (picture[at], picture[at + 2]);
    assert!(b > r, "red came through blue: r {r}, b {b}");
}

#[test]
fn an_animated_title_stays_put_when_it_gains_depth() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let kind = |paragraph: &ParagraphStyle, tracking: f64, family: &str| LayerKind::Text {
        document: TextDocument {
            text: "Hold".into(),
            expression: None,
            keys: None,
            number: None,
            size: 60.0,
            fill: LinearColour([1.0, 1.0, 1.0, 1.0]),
            path: None,
            path_offset: Property::zero(),
            animators: vec![{
                let mut a = lumit_core::text::TextAnimator::new("Turned");
                a.rotation = Property::fixed(40.0);
                a.scale_x = Property::fixed(150.0);
                a.scale_y = Property::fixed(70.0);
                a.position_x = Property::fixed(18.0);
                a.position_y = Property::fixed(6.0);
                a.tracking = Property::fixed(tracking);
                a.axes.push(AnimatorAxis {
                    tag: "wght".into(),
                    value: Property::fixed(700.0),
                });
                a
            }],
            style: Box::new(TextStyle {
                family: family.into(),
                face: if family.is_empty() { "" } else { "Light" }.into(),
                ..TextStyle::default()
            }),
            paragraph: paragraph.clone(),
            captions: None,
            extra: serde_json::Map::new(),
        },
    };
    let centred = ParagraphStyle {
        align: TextAlign::Centre,
        ..ParagraphStyle::default()
    };
    let vertical = ParagraphStyle {
        orientation: TextOrientation::Vertical,
        ..ParagraphStyle::default()
    };
    let plain = ParagraphStyle::default();
    let mut slope = Mask::rectangle(0.0, 0.0, 1.0, 1.0);
    slope.mode = MaskMode::None;
    slope.path = BezierPath {
        vertices: [(10.0, 40.0), (190.0, 130.0)]
            .map(|pos| Vertex {
                pos,
                tan_in: (0.0, 0.0),
                tan_out: (0.0, 0.0),
            })
            .to_vec(),
        closed: false,
    };
    let on = |mut layer: Layer, path: bool| {
        if let (true, LayerKind::Text { document }) = (path, &mut layer.kind) {
            document.path = Some(slope.id);
            for a in &mut document.animators {
                a.position_x = Property::zero();
                a.position_y = Property::zero();
                a.scale_x = Property::fixed(100.0);
                a.scale_y = Property::fixed(100.0);
            }
            layer.masks = vec![slope.clone()];
        }
        layer
    };
    for (paragraph, tracking, path, family) in [
        (plain.clone(), 0.0, false, ""),
        (plain.clone(), 300.0, false, ""),
        (centred, 300.0, false, ""),
        (vertical.clone(), 0.0, false, ""),
        (vertical, 200.0, false, ""),
        (plain.clone(), 0.0, true, ""),
        (plain.clone(), 100.0, true, ""),
        (plain.clone(), 0.0, false, "Bahnschrift"),
        (plain, 40.0, true, "Bahnschrift"),
    ] {
        let (mut doc, id) = comp();
        let flat = base(&doc, id, "Flat", kind(&paragraph, tracking, family));
        let flat = on(flat, path);
        add(&mut doc, id, flat);
        let flat = ink(&render(doc, id));
        let (mut doc, id) = comp();
        let solid = base(&doc, id, "Solid", kind(&paragraph, tracking, family));
        let mut solid = on(solid, path);
        solid.transform.material.geometry = geometry(1.0, 0.0);
        add(&mut doc, id, solid);
        let solid = ink(&render(doc, id));
        for (a, b) in [
            (flat.0, solid.0),
            (flat.1, solid.1),
            (flat.2, solid.2),
            (flat.3, solid.3),
        ] {
            assert!(
                a.abs_diff(b) <= 3,
                "{paragraph:?} {tracking} {path} {family}: {flat:?} became {solid:?}"
            );
        }
    }
}

#[test]
fn the_camera_blurs_a_solid_off_its_focus() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let with_camera = |dof: bool| {
        let (mut doc, id) = comp();
        let kind = LayerKind::Shape { contents: square() };
        let mut layer = base(&doc, id, "Solid", kind);
        layer.transform.material.geometry = geometry(40.0, 0.0);
        add(&mut doc, id, layer);
        let zoom = lumit_core::camera::default_zoom(f64::from(SIZE));
        let mut options =
            lumit_core::camera_options::CameraOptions::fresh(zoom, (160.0, 160.0, 0.0));
        options.depth_of_field = dof;
        options.focus_distance = Property::fixed(zoom * 0.4);
        options.aperture = Property::fixed(60.0);
        let camera = LayerKind::Camera {
            zoom: Property::fixed(zoom),
            options: Box::new(options),
            solve_link: None,
            correction_base: None,
        };
        let mut lens = base(&doc, id, "Camera", camera);
        lens.switches.three_d = false;
        lens.transform.position_x = Property::fixed(160.0);
        lens.transform.position_y = Property::fixed(160.0);
        lens.transform.position_z = Property::fixed(-zoom);
        add(&mut doc, id, lens);
        render(doc, id)
    };
    let (sharp, soft) = (with_camera(false), with_camera(true));
    assert_ne!(sharp, soft, "the camera's blur left a solid as it was");
    let between = |p: &[u8]| {
        p.chunks_exact(4)
            .filter(|c| c[0] > 40 && c[0] < 160)
            .count()
    };
    assert!(between(&soft) > between(&sharp) * 2, "no soft edge");

    let (mut doc, id) = comp();
    let wide = vec![ShapeEntry::Item(ShapeItem::filled(
        "Wall",
        BezierPath {
            vertices: vec![
                Vertex {
                    pos: (0.0, 0.0),
                    tan_in: (0.0, 0.0),
                    tan_out: (0.0, 0.0),
                },
                Vertex {
                    pos: (4000.0, 0.0),
                    tan_in: (0.0, 0.0),
                    tan_out: (0.0, 0.0),
                },
                Vertex {
                    pos: (4000.0, 4000.0),
                    tan_in: (0.0, 0.0),
                    tan_out: (0.0, 0.0),
                },
                Vertex {
                    pos: (0.0, 4000.0),
                    tan_in: (0.0, 0.0),
                    tan_out: (0.0, 0.0),
                },
            ],
            closed: true,
        },
        LinearColour([0.8, 0.2, 0.1, 1.0]),
    ))];
    let mut wall = base(&doc, id, "Wall", LayerKind::Shape { contents: wide });
    wall.transform.anchor_x = Property::fixed(2000.0);
    wall.transform.anchor_y = Property::fixed(2000.0);
    wall.transform.material.geometry = geometry(40.0, 0.0);
    add(&mut doc, id, wall);
    let zoom = lumit_core::camera::default_zoom(f64::from(SIZE));
    let mut options = lumit_core::camera_options::CameraOptions::fresh(zoom, (160.0, 160.0, 0.0));
    options.depth_of_field = true;
    options.focus_distance = Property::fixed(zoom * 0.4);
    options.aperture = Property::fixed(60.0);
    let camera = LayerKind::Camera {
        zoom: Property::fixed(zoom),
        options: Box::new(options),
        solve_link: None,
        correction_base: None,
    };
    let mut lens = base(&doc, id, "Camera", camera);
    lens.switches.three_d = false;
    lens.transform.position_x = Property::fixed(160.0);
    lens.transform.position_y = Property::fixed(160.0);
    lens.transform.position_z = Property::fixed(-zoom);
    add(&mut doc, id, lens);
    let wall = render(doc, id);
    let red = |x: u32| wall[((SIZE / 2 * SIZE + x) * 4) as usize];
    assert_eq!(red(0), red(SIZE / 2), "the frame's edge faded");
}

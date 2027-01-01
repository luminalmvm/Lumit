#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
use lumit_core::edits::{base_layer, centred_transform, fresh_camera, new_comp_ops, CompSettings};
use lumit_core::fx::builtins::instantiate_for_raster;
use lumit_core::group::LayerGroup;
use lumit_core::model::{
    Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
    TextDocument, TransformGroup,
};
use lumit_core::ops::apply;
use lumit_core::scene_layer::SceneLayer;
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const W: u32 = 480;
const H: u32 = 270;
const AT: u64 = 24;
const WHOLE_VIEW: u32 = 8;
const SEED: u32 = 39_596;

fn blank() -> (Document, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: W,
        height: H,
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    (doc, comp)
}

fn clear(doc: &mut Document, w: u32, h: u32) -> (Uuid, Layer) {
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Clear".into(),
        colour: LinearColour([0.0; 4]),
        width: w,
        height: h,
        extra: Default::default(),
    }));
    let layer = base_layer(
        "Clear".into(),
        LayerKind::Solid { def },
        lumit_core::time::Rational::new(5, 1).unwrap(),
        centred_transform(f64::from(w), f64::from(h), W, H),
    );
    (def, layer)
}

fn words() -> Layer {
    let document = TextDocument {
        text: "Lumit".into(),
        expression: None,
        keys: None,
        number: None,
        size: 60.0,
        fill: LinearColour([0.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: Vec::new(),
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: Default::default(),
    };
    base_layer(
        "Words".into(),
        LayerKind::Text { document },
        lumit_core::time::Rational::new(5, 1).unwrap(),
        TransformGroup {
            position_x: Property::fixed(160.0),
            position_y: Property::fixed(100.0),
            ..TransformGroup::default()
        },
    )
}

fn put(e: &mut EffectInstance, rows: &[(&str, f64)]) {
    for (id, v) in rows {
        let row = e.params.iter_mut().find(|p| p.id == *id);
        row.unwrap_or_else(|| panic!("no row {id}")).value =
            EffectValue::Float(Property::fixed(*v));
    }
}

fn choose(e: &mut EffectInstance, id: &str, value: EffectValue) {
    e.params.iter_mut().find(|p| p.id == id).unwrap().value = value;
}

fn particles() -> EffectInstance {
    let mut e = instantiate_for_raster("particulate", f64::from(W), f64::from(H)).unwrap();
    put(
        &mut e,
        &[
            ("emitter_position_x", 170.0),
            ("emitter_position_y", 90.0),
            ("physical_rate", 400.0),
            ("particle_life", 3.0),
            ("particle_speed", 90.0),
            ("particle_size", 8.0),
            ("brightness", 0.0),
            ("glow", 0.0),
        ],
    );
    choose(&mut e, "seed", EffectValue::Seed(SEED));
    e
}

fn drawn(r: &mut HeadlessRenderer, doc: &Document, comp: Uuid) -> Vec<u8> {
    r.render_rgba(&Arc::new(doc.clone()), comp, AT, 1.0)
        .unwrap()
        .0
}

fn on_a_layer(mut layer: Layer, doc: &Document, comp: Uuid, e: &EffectInstance) -> Document {
    let mut doc = doc.clone();
    layer.effects = vec![e.clone()];
    doc.comp_mut(comp).unwrap().layers = vec![layer];
    doc
}

fn lit(px: &[u8], x: std::ops::Range<u32>, y: std::ops::Range<u32>) -> usize {
    y.flat_map(|y| x.clone().map(move |x| ((y * W + x) * 4) as usize))
        .filter(|&i| px[i..i + 3].iter().any(|v| *v > 24))
        .count()
}

fn furthest(a: &[u8], b: &[u8]) -> u8 {
    a.iter()
        .zip(b)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

#[test]
fn a_group_and_a_graph_draw_the_particles_a_layer_does() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let (def, plate) = clear(&mut doc, W, H);
    let (big, _) = clear(&mut doc, W + 200, H + 120);
    let e = particles();
    let layered = drawn(&mut r, &on_a_layer(plate.clone(), &doc, comp, &e), comp);
    assert!(lit(&layered, 0..W, 0..H) > 500, "the particles draw");

    let mut grouped = doc.clone();
    let to = grouped.comp_mut(comp).unwrap();
    to.groups = vec![LayerGroup {
        id: Uuid::now_v7(),
        name: "Group".into(),
        label: 0,
        position: None,
        pass_through: false,
        retime: None,
        members: vec![plate.id],
        effects: vec![e.clone()],
    }];
    to.layers = vec![plate];
    let seen = drawn(&mut r, &grouped, comp);
    assert!(
        furthest(&layered, &seen) <= 2,
        "a group draws what its layer would"
    );

    for (item, what) in [(def, "its own size"), (big, "a bigger picture")] {
        let read = GraphNode::Read {
            id: Uuid::now_v7(),
            item,
            custom_name: None,
        };
        let out = GraphNode::Output { id: Uuid::now_v7() };
        let wire = |from: Uuid, to: Uuid| GraphEdge {
            from,
            from_port: "output".into(),
            to,
            to_port: "input".into(),
        };
        let edges = vec![wire(read.id(), e.id), wire(e.id, out.id())];
        let mut graphed = doc.clone();
        graphed.comp_mut(comp).unwrap().graph = Some(CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![read, GraphNode::Fx(e.clone()), out],
            edges,
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        });
        let seen = drawn(&mut r, &graphed, comp);
        let by = furthest(&layered, &seen);
        assert!(by <= 2, "a box over {what} is {by} from the layer");
    }
}

fn whole_view(e: &mut EffectInstance) {
    choose(e, "seed", EffectValue::Seed(SEED));
    choose(e, "emitter_shape", EffectValue::Choice(WHOLE_VIEW));
    put(
        e,
        &[
            ("physical_rate", 3000.0),
            ("particle_life", 3.0),
            ("particle_speed", 0.0),
            ("particle_size", 4.0),
            ("motion_gravity", 0.0),
            ("turbulence", 0.0),
            ("brightness", 2.0),
        ],
    );
}

fn fills(px: &[u8], what: &str) {
    let (x, y) = (W / 3, H / 3);
    let ninths: Vec<usize> = (0..9)
        .map(|k| (x * (k % 3), y * (k / 3)))
        .map(|(x0, y0)| lit(px, x0..x0 + x, y0..y0 + y))
        .collect();
    let least = *ninths.iter().min().unwrap();
    let most = *ninths.iter().max().unwrap();
    assert!(least > 100 && most < least * 3, "{what}: {ninths:?}");
}

#[test]
fn whole_view_fills_what_the_camera_sees() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let (_, plate) = clear(&mut doc, W, H);
    let mut e = particles();
    whole_view(&mut e);
    for scale in [600.0, 100.0] {
        put(&mut e, &[("pixels_per_metre", scale)]);
        let flat = drawn(&mut r, &on_a_layer(plate.clone(), &doc, comp, &e), comp);
        fills(&flat, "flat on a layer");
    }
    let flat = drawn(&mut r, &on_a_layer(words(), &doc, comp, &e), comp);
    fills(&flat, "flat on words, off to one side");

    let mut layer = SceneLayer::Particles
        .make(doc.comp(comp).unwrap(), "Particles".into())
        .unwrap();
    whole_view(&mut layer.effects[0]);
    layer.transform.position_x = Property::fixed(900.0);
    layer.transform.rotation_y = Property::fixed(35.0);
    let mut camera = fresh_camera(doc.comp(comp).unwrap(), "Camera".into(), None);
    camera.transform.position_x = Property::fixed(4000.0);
    camera.transform.position_y = Property::fixed(-900.0);
    doc.comp_mut(comp).unwrap().layers = vec![camera, layer];
    for stays in [true, false] {
        let e = &mut doc.comp_mut(comp).unwrap().layers[1].effects[0];
        choose(e, "stay_behind", EffectValue::Bool(stays));
        let seen = drawn(&mut r, &doc, comp);
        fills(&seen, "in the scene, from far off to one side");
    }
}

#[test]
fn persistence_keeps_particles_on_their_words() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (doc, comp) = blank();
    let words = words();
    let mut e = particles();
    put(
        &mut e,
        &[
            ("emitter_position_x", 40.0),
            ("emitter_position_y", 30.0),
            ("particle_speed", 0.0),
            ("motion_gravity", 0.0),
            ("turbulence", 0.0),
        ],
    );
    let middle = |px: &[u8]| {
        let on: Vec<(f64, f64)> = (0..W * H)
            .filter(|i| px[(i * 4) as usize..][..3].iter().any(|v| *v > 24))
            .map(|i| (f64::from(i % W), f64::from(i / W)))
            .collect();
        assert!(!on.is_empty(), "the particles draw");
        let n = on.len() as f64;
        [
            on.iter().map(|p| p.0).sum::<f64>() / n,
            on.iter().map(|p| p.1).sum::<f64>() / n,
        ]
    };
    let once = middle(&drawn(
        &mut r,
        &on_a_layer(words.clone(), &doc, comp, &e),
        comp,
    ));
    put(&mut e, &[("persistence", 40.0)]);
    let kept = middle(&drawn(&mut r, &on_a_layer(words, &doc, comp, &e), comp));
    assert!(
        (0..2).all(|k| (once[k] - kept[k]).abs() < 2.0),
        "{once:?} with nothing kept, {kept:?} with Persistence"
    );
}

#[test]
fn a_later_system_draws_its_pictures_as_large_as_the_first() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let (_, plate) = clear(&mut doc, W / 4, H / 4);
    let (white, mut picture) = clear(&mut doc, W / 4, H / 4);
    for item in &mut doc.items {
        if let ProjectItem::Solid(s) = item {
            if s.id == white {
                s.colour = LinearColour([1.0; 4]);
            }
        }
    }
    picture.switches.visible = false;
    let mut quiet = particles();
    put(&mut quiet, &[("physical_rate", 0.0)]);
    let mut tile = instantiate_for_raster("tile", f64::from(W), f64::from(H)).unwrap();
    put(
        &mut tile,
        &[("output_width", 300.0), ("output_height", 300.0)],
    );
    let mut stamped = particles();
    put(
        &mut stamped,
        &[
            ("emitter_position_x", 60.0),
            ("emitter_position_y", 33.0),
            ("particle_size", 12.0),
            ("physical_rate", 60.0),
            ("brightness", 1.0),
            ("particle_speed", 10.0),
            ("motion_gravity", 0.0),
            ("turbulence", 0.0),
        ],
    );
    choose(&mut stamped, "particle_shape", EffectValue::Choice(2));
    let mut spread = stamped.clone();
    choose(&mut spread, "particle_shape", EffectValue::Choice(0));
    choose(&mut spread, "emitter_shape", EffectValue::Choice(5));
    put(
        &mut spread,
        &[
            ("particle_size", 4.0),
            ("physical_rate", 900.0),
            ("particle_speed", 0.0),
        ],
    );
    for (what, row, mut system) in [
        ("sprite", "sprite_layer", stamped),
        ("emitter", "physical_emitter_layer", spread),
    ] {
        choose(&mut system, row, EffectValue::Layer(Some(picture.id)));
        for solid in [false, true] {
            let mut light = |before: &[&EffectInstance], scale: f32| {
                let mut doc = doc.clone();
                let mut layer = plate.clone();
                layer.switches.three_d = solid;
                layer.effects = before.iter().map(|e| (*e).clone()).collect();
                layer.effects.push(system.clone());
                for e in &mut layer.effects {
                    if e.effect.match_name == "particulate" {
                        choose(e, "in_scene", EffectValue::Bool(solid));
                    }
                }
                doc.comp_mut(comp).unwrap().layers = vec![layer, picture.clone()];
                let (px, w, h) = r.render_rgba(&Arc::new(doc), comp, AT, scale).unwrap();
                let sum: f64 = px.chunks(4).map(|p| f64::from(p[0])).sum();
                sum / f64::from(w * h)
            };
            let alone = light(&[], 1.0);
            assert!(alone > 1.0, "the {what} system draws: {alone}");
            for (after, seen) in [
                ("another system", light(&[&quiet], 1.0)),
                ("another system, at half size", light(&[&quiet], 0.5)),
                ("two systems", light(&[&quiet, &quiet], 1.0)),
                ("Tile", light(&[&tile], 1.0)),
            ] {
                let wider = after == "Tile" && !solid && seen > alone;
                assert!(
                    wider || (seen / alone - 1.0).abs() < 0.08,
                    "{what}, in the scene {solid}: {seen} after {after}, {alone} alone"
                );
            }
        }
    }
}

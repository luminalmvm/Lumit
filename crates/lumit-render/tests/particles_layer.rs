#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::fx::effects::particulate::{
    rows::STAY_BEHIND, rows_hits::HIT_ALL, systems::set_bool,
};
use lumit_core::fx::particle_presets::PRESETS;
use lumit_core::model::{
    Document, EffectValue, Layer, LayerKind, LinearColour, SolidDef, TextDocument, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::scene_layer::SceneLayer;
use lumit_core::time::Rational;
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const W: u32 = 640;
const H: u32 = 360;
const AT: u64 = 40;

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

fn particles(doc: &Document, comp: Uuid) -> Layer {
    let mut layer = SceneLayer::Particles
        .make(doc.comp(comp).unwrap(), "Particles".into())
        .unwrap();
    put(
        &mut layer,
        &[
            ("particle_life", 10.0),
            ("particle_speed", 60.0),
            ("particle_size", 6.0),
            ("physical_rate", 200.0),
            ("brightness", 0.0),
        ],
    );
    layer
}

fn jump(from: f64, to: f64) -> Property {
    let key = |num: i64, value: f64| Keyframe {
        time: Rational::new(num, 60).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(38, from), key(39, to)]),
        extra: Default::default(),
    }
}

fn drawn(r: &mut HeadlessRenderer, doc: &Document, comp: Uuid, layer: Layer) -> Vec<u8> {
    let mut doc = doc.clone();
    let layer = Box::new(layer);
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer,
    };
    apply(&mut doc, &add).unwrap();
    r.render_rgba(&Arc::new(doc), comp, AT, 1.0).unwrap().0
}

fn lit(px: &[u8], x: std::ops::Range<u32>) -> usize {
    (0..H)
        .flat_map(|y| x.clone().map(move |x| ((y * W + x) * 4) as usize))
        .filter(|&i| px[i..i + 3].iter().any(|v| *v > 40))
        .count()
}

#[test]
fn a_particles_layer_draws_as_a_clear_solid_does_and_leaves_its_particles_behind() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let still = particles(&doc, comp);
    let seen = drawn(&mut r, &doc, comp, still.clone());
    assert!(lit(&seen, 0..W) > 100, "a Particles layer draws");

    let mut carried = still.clone();
    set_bool(&mut carried.effects[0], STAY_BEHIND, false);
    assert!(
        seen == drawn(&mut r, &doc, comp, carried.clone()),
        "Stay behind changes nothing on a layer that never moves"
    );

    let def = Uuid::now_v7();
    let clear = SolidDef {
        id: def,
        name: "Clear".into(),
        colour: LinearColour([0.0; 4]),
        width: W,
        height: H,
        extra: Default::default(),
    };
    let item = Box::new(lumit_core::model::ProjectItem::Solid(clear));
    apply(&mut doc, &Op::AddItem { index: 0, item }).unwrap();
    let place = centred_transform(f64::from(W), f64::from(H), W, H);
    let mut solid = base_layer(
        "Clear".into(),
        LayerKind::Solid { def },
        still.out_point.0,
        place,
    );
    solid.id = still.id;
    solid.switches.three_d = true;
    solid.effects = still.effects.clone();
    assert!(
        seen == drawn(&mut r, &doc, comp, solid),
        "a Null host draws what a clear solid does"
    );

    let mut moved = still;
    moved.transform.position_x = jump(160.0, 520.0);
    let left = drawn(&mut r, &doc, comp, moved);
    carried.transform.position_x = jump(160.0, 520.0);
    let taken = drawn(&mut r, &doc, comp, carried);
    let old = 0..W / 2;
    assert!(
        lit(&left, old.clone()) > 100,
        "particles born before the layer moved stay where they were"
    );
    assert!(
        lit(&taken, old.clone()) * 20 < lit(&left, old),
        "without Stay behind they go along with the layer"
    );
}

fn put(layer: &mut Layer, rows: &[(&str, f64)]) {
    for (id, v) in rows {
        let row = layer.effects[0].params.iter_mut().find(|p| p.id == *id);
        row.unwrap_or_else(|| panic!("no row {id}")).value =
            EffectValue::Float(Property::fixed(*v));
    }
}

fn lit_under(px: &[u8], y: u32) -> usize {
    let from = (y * W * 4) as usize;
    lit(&[&vec![0; from], &px[from..]].concat(), 200..440)
}

#[test]
fn particles_bounce_off_a_3d_shape_and_light_it() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let mut cube = lumit_core::mesh_shape::mesh_layer(doc.comp(comp).unwrap(), 0).unwrap();
    cube.transform.position_y = Property::fixed(280.0);
    cube.transform.scale_x = Property::fixed(200.0);
    cube.transform.scale_y = Property::fixed(30.0);
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer: Box::new(cube),
    };
    apply(&mut doc, &add).unwrap();
    let made = particles(&doc, comp);
    let with = |hits: bool, brightness: f64, glow: f64| {
        let mut layer = made.clone();
        layer.transform.position_y = Property::fixed(140.0);
        put(
            &mut layer,
            &[
                ("motion_gravity", 200.0),
                ("physical_rate", 1000.0),
                ("brightness", brightness),
                ("floor_glow", glow),
            ],
        );
        set_bool(&mut layer.effects[0], HIT_ALL, hits);
        layer
    };
    let through = drawn(&mut r, &doc, comp, with(false, 0.0, 0.0));
    let stopped = drawn(&mut r, &doc, comp, with(true, 0.0, 0.0));
    assert!(
        lit_under(&through, 330) > 50,
        "with nothing to hit they fall past it"
    );
    assert!(
        lit_under(&stopped, 330) * 20 < lit_under(&through, 330),
        "the cube stops them"
    );
    let bright = drawn(&mut r, &doc, comp, with(true, 3.0, 4.0));
    let dimmest = (245..256)
        .flat_map(|y| (310..330).map(move |x| ((y * W + x) * 4) as usize))
        .map(|i| bright[i])
        .min();
    assert!(dimmest > Some(245), "no gap where they rest on it");
    doc.comp_mut(comp).unwrap().layers[0].transform.position_z = Property::fixed(160.0);
    let shone = drawn(&mut r, &doc, comp, with(true, 3.0, 4.0));
    let unlit = drawn(&mut r, &doc, comp, with(true, 3.0, 0.0));
    let front = |px: &[u8]| -> u64 {
        (280..305)
            .flat_map(|y| (240..400).map(move |x| ((y * W + x) * 4) as usize))
            .map(|i| u64::from(px[i]))
            .sum()
    };
    assert!(front(&shone) > front(&unlit), "their light lands on it");
}

#[test]
fn a_level_layer_to_hit_below_is_the_floor_instead() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let (mut doc, comp) = blank();
    let mut layer = particles(&doc, comp);
    layer.transform.position_y = Property::fixed(100.0);
    put(
        &mut layer,
        &[("motion_gravity", 200.0), ("floor_height", 180.0)],
    );
    set_bool(&mut layer.effects[0], "floor_on", true);
    let held = drawn(&mut r, &doc, comp, layer.clone());
    assert_eq!(lit_under(&held, 230), 0, "Floor holds them");

    let def = Uuid::now_v7();
    let item = Box::new(lumit_core::model::ProjectItem::Solid(SolidDef {
        id: def,
        name: "Ground".into(),
        colour: LinearColour([0.0; 4]),
        width: 2000,
        height: 2000,
        extra: Default::default(),
    }));
    apply(&mut doc, &Op::AddItem { index: 0, item }).unwrap();
    let mut ground = base_layer(
        "Ground".into(),
        LayerKind::Solid { def },
        layer.out_point.0,
        centred_transform(2000.0, 2000.0, W, H),
    );
    ground.switches.three_d = true;
    ground.transform.position_y = Property::fixed(300.0);
    ground.transform.rotation_x = Property::fixed(90.0);
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer: Box::new(ground),
    };
    apply(&mut doc, &add).unwrap();
    let falling = drawn(&mut r, &doc, comp, layer);
    assert!(lit_under(&falling, 230) > 50, "the layer is the floor now");
}

fn spark_over_gas(r: &mut HeadlessRenderer, gas: &[(&str, f64)], brightness: f64) -> [Vec<f32>; 2] {
    let (mut doc, comp) = blank();
    let mut smoke = SceneLayer::Smoke
        .make(doc.comp(comp).unwrap(), "Smoke".into())
        .unwrap();
    put(&mut smoke, &[("emit_size", 120.0), ("pre_run", 0.3)]);
    put(&mut smoke, gas);
    let mut sparks = particles(&doc, comp);
    sparks.transform.position_z = Property::fixed(-300.0);
    put(&mut sparks, &[("brightness", brightness)]);
    [smoke, sparks].map(|layer| {
        let layer = Box::new(layer);
        let add = Op::AddLayer {
            comp,
            index: 0,
            layer,
        };
        apply(&mut doc, &add).unwrap();
        let full = lumit_render::plan::Quality {
            display_scale: 1.0,
            divisor: 1,
            ..Default::default()
        };
        let shown = r.render_preview_linear(&Arc::new(doc.clone()), comp, AT, full);
        let seen_as = |p: &[f32]| 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        shown.unwrap().0.chunks_exact(4).map(seen_as).collect()
    })
}

#[test]
fn sparks_show_over_smoke_and_never_darken_the_fire_behind_them() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fire = [("temperature", 100.0), ("fuel", 100.0)];
    let [alone, both] = spark_over_gas(&mut r, &fire, -2.0);
    let gained = || alone.iter().zip(&both).map(|(a, b)| b - a);
    assert!(alone.iter().any(|v| *v > 0.8), "the fire is bright");
    assert!(gained().any(|v| v > 0.05), "the sparks draw");
    let least = gained().fold(0.0, f32::min);
    assert!(least > -0.05, "a spark took {least} from the fire");

    let smoke = [("temperature", 30.0), ("fuel", 0.0), ("density", 300.0)];
    let [alone, both] = spark_over_gas(&mut r, &smoke, 0.0);
    let bright = |v: &[f32]| v.iter().filter(|v| **v > 0.6).count();
    let (hidden, shown) = (bright(&alone), bright(&both));
    assert!(shown > hidden + 500, "thick smoke hid them: {shown}");
}

fn title(preset: &str, three_d: bool) -> Layer {
    let document = TextDocument {
        text: "Lumit".into(),
        expression: None,
        keys: None,
        number: None,
        size: 120.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: Property::zero(),
        animators: Vec::new(),
        style: Default::default(),
        paragraph: Default::default(),
        captions: None,
        extra: Default::default(),
    };
    let mut layer = base_layer(
        "Title".into(),
        LayerKind::Text { document },
        Rational::new(5, 1).unwrap(),
        TransformGroup {
            position_x: Property::fixed(180.0),
            position_y: Property::fixed(140.0),
            ..TransformGroup::default()
        },
    );
    layer.switches.three_d = three_d;
    let text = PRESETS.iter().find(|p| p.1 == preset).unwrap().2;
    layer.effects = lumit_core::preset::instantiated(&lumit_core::preset::from_json(text).unwrap());
    lumit_core::fx::builtins::backfill_builtin_params(&mut layer.effects);
    if preset == "Glitter coat" {
        put(&mut layer, &[("physical_rate", 96_000.0)]);
    }
    layer
}

#[test]
fn a_title_preset_draws_on_3d_text_as_it_does_on_flat_text() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    for preset in ["Bubble up", "Glitter coat"] {
        let [flat, deep] = [false, true].map(|three_d| {
            let (doc, comp) = blank();
            let px = drawn(&mut r, &doc, comp, title(preset, three_d));
            [0..W / 2, W / 2..W].map(|half| lit(&px, half))
        });
        for (flat, deep) in flat.into_iter().zip(deep) {
            assert!(flat > 200, "{preset}: {flat} lit when flat");
            assert!(
                deep.abs_diff(flat) < flat / 5,
                "{preset}: {deep} lit in 3D, {flat} when flat"
            );
        }
    }
}

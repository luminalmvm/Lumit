#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::fx::effects::particulate::{rows::STAY_BEHIND, systems::set_bool};
use lumit_core::model::{Document, EffectValue, Layer, LayerKind, LinearColour, SolidDef};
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
    for (id, v) in [
        ("particle_life", 10.0),
        ("particle_speed", 60.0),
        ("particle_size", 6.0),
        ("physical_rate", 200.0),
        ("brightness", 0.0),
    ] {
        let row = layer.effects[0].params.iter_mut().find(|p| p.id == id);
        row.unwrap_or_else(|| panic!("no row {id}")).value = EffectValue::Float(Property::fixed(v));
    }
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

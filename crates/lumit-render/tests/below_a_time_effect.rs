#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::fx::builtins::instantiate;
use lumit_core::group::LayerGroup;
use lumit_core::mask::Mask;
use lumit_core::model::{
    Document, EffectInstance, EffectValue, Layer, LayerKind, LinearColour, ProjectItem, SolidDef,
};
use lumit_core::ops::{apply, Op};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 64;

fn solid(doc: &mut Document, comp: Uuid, (w, h): (u32, u32), colour: [f32; 4]) -> Layer {
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour(colour),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let size = f64::from(SIZE);
    base_layer(
        "Layer".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(size, size, w, h),
    )
}

#[derive(Clone, Copy, PartialEq)]
enum On {
    Layer,
    LayerWithMatte,
    Group,
}

fn drawn(r: &mut HeadlessRenderer, effect: &EffectInstance, above: bool, on: On) -> Vec<f32> {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        background: [0.0; 4],
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let mut shape = solid(&mut doc, comp, (20, 28), [1.0; 4]);
    shape.switches.visible = false;
    shape.transform.position_x = Property::fixed(40.0);
    shape.masks.push(Mask::rectangle(0.0, 0.0, 10.0, 28.0));
    let mut moved = solid(&mut doc, comp, (40, 40), [0.1, 0.4, 0.7, 1.0]);
    moved.transform.position_x = Property::fixed(42.0);
    moved.transform.position_y = Property::fixed(26.0);
    moved.masks.push(Mask::rectangle(8.0, 8.0, 24.0, 24.0));
    if above {
        moved.effects.push(instantiate("motion_blur").unwrap());
    }
    let mut effect = effect.clone();
    if on == On::LayerWithMatte {
        let row = effect.params.iter_mut().find(|p| p.id == "matte").unwrap();
        row.value = EffectValue::Layer(Some(shape.id));
    }
    let mut groups = Vec::new();
    if on == On::Group {
        groups.push(LayerGroup {
            id: Uuid::now_v7(),
            name: "Group".into(),
            label: 0,
            position: None,
            pass_through: true,
            retime: None,
            members: vec![moved.id],
            effects: vec![effect],
        });
    } else {
        moved.effects.push(effect);
    }
    for (index, layer) in [moved, shape].into_iter().enumerate() {
        let layer = Box::new(layer);
        apply(&mut doc, &Op::AddLayer { comp, index, layer }).unwrap();
    }
    doc.comp_mut(comp).unwrap().groups = groups;
    r.render_preview_linear(&Arc::new(doc), comp, 3, Default::default())
        .unwrap()
        .0
}

fn gap(a: &[f32], b: &[f32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max)
}

fn same_below(name: &str, on: On) {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let effect = instantiate(name).unwrap();
    let mut off = effect.clone();
    off.enabled = false;
    let alone = drawn(&mut r, &effect, false, on);
    let none = drawn(&mut r, &off, false, on);
    assert!(gap(&alone, &none) > 0.2, "{name} does nothing here");
    let below = drawn(&mut r, &effect, true, on);
    let off = alone
        .chunks_exact(4)
        .zip(below.chunks_exact(4))
        .filter(|(a, b)| gap(a, b) > 0.02)
        .count();
    assert!(off <= 4, "{name} moved in {off} pixels");
}

#[test]
fn a_matte_lands_where_its_layer_is() {
    same_below("invert", On::LayerWithMatte);
}

#[test]
fn a_map_stretched_to_fit_fits_the_layer() {
    same_below("set_matte", On::LayerWithMatte);
}

#[test]
fn a_stroke_follows_the_layers_mask() {
    same_below("stroke", On::Layer);
}

#[test]
fn a_pass_through_group_still_reaches_the_layer() {
    same_below("invert", On::Group);
}

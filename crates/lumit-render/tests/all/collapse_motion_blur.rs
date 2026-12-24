#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Animation;
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::model::{Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef};
use lumit_core::ops::{apply, Op};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 48;
const BOX: u32 = 8;

fn comp(doc: &mut Document) -> Uuid {
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        background: [0.0; 4],
        ..CompSettings::default()
    };
    let (id, ops) = new_comp_ops(doc, settings, None);
    for op in &ops {
        apply(doc, op).unwrap();
    }
    id
}

fn push(doc: &mut Document, comp: Uuid, layer: Layer) {
    let index = doc.comp(comp).unwrap().layers.len();
    let layer = Box::new(layer);
    apply(doc, &Op::AddLayer { comp, index, layer }).unwrap();
}

fn solid(doc: &mut Document, comp: Uuid, edit: impl Fn(&mut Layer)) {
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([0.9, 0.5, 0.2, 1.0]),
        width: BOX,
        height: BOX,
        extra: serde_json::Map::new(),
    }));
    let mut layer = base_layer(
        "Solid".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(f64::from(BOX), f64::from(BOX), SIZE, SIZE),
    );
    layer.switches.motion_blur = true;
    edit(&mut layer);
    push(doc, comp, layer);
}

fn frame(r: &mut HeadlessRenderer, doc: &Document, comp: Uuid) -> Vec<f32> {
    r.render_preview_linear(&Arc::new(doc.clone()), comp, 1, Default::default())
        .unwrap()
        .0
}

#[test]
fn an_expression_fades_a_collapsed_precomp() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let mut doc = Document::new();
    let inner = comp(&mut doc);
    let parent = comp(&mut doc);
    solid(&mut doc, inner, |_| {});
    let whole = f64::from(SIZE);
    let mut placed = base_layer(
        "Inner".into(),
        LayerKind::Precomp { comp: inner },
        doc.comp(parent).unwrap().duration.0,
        centred_transform(whole, whole, SIZE, SIZE),
    );
    placed.switches.collapse = true;
    let faded = Animation::Expression("thisComp.width".into());
    let opacity = &mut placed.transform.opacity;
    opacity.set_animation(faded);
    opacity.set_expression_language(lumit_core::expression::script::Language::JavaScript);
    push(&mut doc, parent, placed);
    let alpha = frame(&mut r, &doc, parent)[(24 * SIZE as usize + 24) * 4 + 3];
    assert!((alpha - 0.48).abs() < 0.01, "{alpha}");
}

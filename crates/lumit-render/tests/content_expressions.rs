#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::{Animation, Property};
use lumit_core::edits::{base_layer, centred_transform, new_comp_ops, CompSettings};
use lumit_core::model::{
    Document, Layer, LayerKind, LinearColour, ProjectItem, SolidDef, TextDocument,
};
use lumit_core::ops::{apply, Op};
use lumit_core::text::TextAnimator;
use lumit_core::time::FrameRate;
use lumit_render::headless::HeadlessRenderer;
use lumit_render::plan::Quality;
use std::sync::Arc;
use uuid::Uuid;

const SIZE: u32 = 64;

fn project(edit: impl FnOnce(&mut Layer)) -> (Arc<Document>, Uuid) {
    let mut doc = Document::new();
    let settings = CompSettings {
        width: SIZE,
        height: SIZE,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        ..CompSettings::default()
    };
    let (comp, ops) = new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "White".into(),
        colour: LinearColour([1.0; 4]),
        width: SIZE,
        height: SIZE,
        extra: serde_json::Map::new(),
    }));
    let side = f64::from(SIZE);
    let mut layer = base_layer(
        "Layer".into(),
        LayerKind::Solid { def },
        doc.comp(comp).unwrap().duration.0,
        centred_transform(side, side, SIZE, SIZE),
    );
    layer.masks = vec![lumit_core::mask::Mask::rectangle(16.0, 16.0, 32.0, 32.0)];
    edit(&mut layer);
    let layer = Box::new(layer);
    let add = Op::AddLayer {
        comp,
        index: 0,
        layer,
    };
    apply(&mut doc, &add).unwrap();
    (Arc::new(doc), comp)
}

#[test]
fn expressions_on_masks_and_text_animators_follow_the_time() {
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let by = |line: &str| Property {
        animation: Animation::Expression(line.into()),
        ..Property::zero()
    };
    let words = |row: Property| {
        project(|layer| {
            let mut animator = TextAnimator::new("Slide");
            animator.position_x = row;
            let document = TextDocument {
                text: "Lumit".into(),
                expression: None,
                keys: None,
                number: None,
                size: 20.0,
                fill: LinearColour([1.0; 4]),
                path: None,
                path_offset: Property::zero(),
                animators: vec![animator],
                style: Default::default(),
                paragraph: Default::default(),
                captions: None,
                extra: serde_json::Map::new(),
            };
            layer.masks.clear();
            layer.transform = centred_transform(0.0, 0.0, SIZE, SIZE);
            layer.kind = LayerKind::Text { document };
        })
    };
    let mask = |row: Property| project(|layer| layer.masks[0].opacity = row);
    let cases = [
        [
            mask(by("time * comp_width")),
            mask(Property::fixed(32.0)),
            mask(by("0")),
        ],
        [
            words(by("time * 20.0")),
            words(Property::fixed(10.0)),
            words(Property::zero()),
        ],
    ];
    for case in cases {
        let [driven, typed, first] = case.map(|(doc, comp)| {
            let quality = Quality::default();
            let key = [0, 30].map(|frame| r.frame_key(&doc, comp, frame, quality));
            let (pixels, ..) = r.render_preview(&doc, comp, 30, quality, 1.0).unwrap();
            (pixels, key[0] != key[1])
        });
        assert!(driven.0 == typed.0);
        assert!(driven.0 != first.0);
        assert!(driven.1 && !typed.1);
    }
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::mask::{BezierPath, Vertex};
use lumit_core::model::{Document, EffectValue, LayerKind, LinearColour, TransformGroup};
use lumit_core::ops::{apply, Op};
use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;

const SIZE: u32 = 320;

fn square() -> Vec<ShapeEntry> {
    let corner = |x: f64, y: f64| Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let path = BezierPath {
        vertices: vec![
            corner(0.0, 0.0),
            corner(80.0, 0.0),
            corner(80.0, 80.0),
            corner(0.0, 80.0),
        ],
        closed: true,
    };
    vec![ShapeEntry::Item(ShapeItem::filled(
        "Square",
        path,
        LinearColour([1.0, 1.0, 1.0, 1.0]),
    ))]
}

enum Effect<'a> {
    Transform(&'a [(&'a str, f64)]),
    SourceRed,
    Loop { placed: bool },
}

fn ink(room: bool, effect: Effect<'_>) -> Option<(u32, u32, u32, u32)> {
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
    let duration = doc.comp(comp).unwrap().duration.0;
    let mut layer = lumit_core::edits::base_layer(
        "Square".into(),
        LayerKind::Shape { contents: square() },
        duration,
        TransformGroup {
            position_x: Property::fixed(160.0),
            position_y: Property::fixed(160.0),
            anchor_x: Property::fixed(40.0),
            anchor_y: Property::fixed(40.0),
            ..TransformGroup::default()
        },
    );
    let loops = matches!(effect, Effect::Loop { .. });
    let effect = match effect {
        Effect::Transform(rows) => {
            let mut transform = lumit_core::fx::builtins::instantiate("transform").unwrap();
            for (id, value) in rows {
                let p = transform.params.iter_mut().find(|p| p.id == *id).unwrap();
                p.value = EffectValue::Float(Property::fixed(*value));
            }
            transform
        }
        Effect::SourceRed | Effect::Loop { .. } => {
            let mut source = lumit_core::edits::base_layer(
                "Source".into(),
                LayerKind::Shape { contents: square() },
                duration,
                layer.transform.clone(),
            );
            source.transform.position_x = Property::fixed(200.0);
            source.switches.visible = false;
            let own = matches!(effect, Effect::Loop { placed: false });
            let name = if loops { "time_loop" } else { "set_channels" };
            let mut channels = lumit_core::fx::builtins::instantiate(name).unwrap();
            for p in &mut channels.params {
                match p.id.as_str() {
                    "duration" => p.value = EffectValue::Float(Property::fixed(0.4)),
                    "source" if own => {}
                    "source" => p.value = EffectValue::Layer(Some(source.id)),
                    "red_from" => p.value = EffectValue::Choice(5),
                    _ => {}
                }
            }
            apply(
                &mut doc,
                &Op::AddLayer {
                    comp,
                    index: 0,
                    layer: Box::new(source),
                },
            )
            .unwrap();
            channels
        }
    };
    layer.effects = vec![effect];
    layer.switches.effect_room = room;
    apply(
        &mut doc,
        &Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        },
    )
    .unwrap();
    let mut shared = HeadlessRenderer::shared().unwrap();
    let frame = if loops { 30 } else { 0 };
    let doc = Arc::new(doc);
    let (rgba, ..) = shared.render_rgba(&doc, comp, frame, 1.0).unwrap();
    let mut found = None;
    for y in 0..SIZE {
        for x in 0..SIZE {
            if rgba[((y * SIZE + x) * 4) as usize] > 128 {
                let (a, b, c, d) = found.unwrap_or((x, y, x, y));
                found = Some((a.min(x), b.min(y), c.max(x), d.max(y)));
            }
        }
    }
    found
}

#[test]
fn effect_room_keeps_what_an_effect_moves_past_the_art() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let centre = [("anchor_x", 40.0), ("anchor_y", 40.0), ("position_y", 40.0)];
    let slide = [centre.as_slice(), &[("position_x", 140.0)]].concat();
    assert_eq!(ink(false, Effect::Transform(&slide)), None);
    let (left, top, right, bottom) = ink(true, Effect::Transform(&slide)).unwrap();
    assert!(
        left.abs_diff(220) <= 1 && right.abs_diff(299) <= 1,
        "{left} {right}"
    );
    assert!(
        top.abs_diff(120) <= 1 && bottom.abs_diff(199) <= 1,
        "{top} {bottom}"
    );

    let turn = [
        centre.as_slice(),
        &[("position_x", 40.0), ("rotation", 45.0)],
    ]
    .concat();
    assert_eq!(
        ink(false, Effect::Transform(&turn)),
        Some((120, 120, 199, 199))
    );
    let (left, top, right, bottom) = ink(true, Effect::Transform(&turn)).unwrap();
    for (edge, at) in [(left, 104), (top, 104), (right, 216), (bottom, 216)] {
        assert!(edge.abs_diff(at) <= 2, "{left} {top} {right} {bottom}");
    }
    assert_eq!(ink(false, Effect::SourceRed), Some((120, 120, 199, 199)));
    assert_eq!(ink(true, Effect::SourceRed), Some((160, 120, 199, 199)));
    for (placed, right) in [(false, 199), (true, 239)] {
        let looped = ink(true, Effect::Loop { placed });
        assert_eq!(looped, Some((120, 120, right, 199)), "placed: {placed}");
    }
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::anim::Property;
use lumit_core::edits::{new_comp_ops, CompSettings};
use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use lumit_core::mask::{BezierPath, Vertex};
use lumit_core::model::{
    Document, EffectValue, LayerKind, LinearColour, ProjectItem, SolidDef, TransformGroup,
};
use lumit_core::ops::{apply, Op};
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::shape::{modifier::ShapeEntry, ShapeItem};
use lumit_render::headless::HeadlessRenderer;
use std::sync::Arc;
use uuid::Uuid;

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

fn solid_scene() -> (Document, Uuid) {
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
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Solid".into(),
        colour: LinearColour([1.0, 1.0, 1.0, 1.0]),
        width: 80,
        height: 80,
        extra: serde_json::Map::new(),
    }));
    let layer = lumit_core::edits::base_layer(
        "Solid".into(),
        LayerKind::Solid { def },
        duration,
        TransformGroup {
            position_x: Property::fixed(160.0),
            position_y: Property::fixed(160.0),
            anchor_x: Property::fixed(40.0),
            anchor_y: Property::fixed(40.0),
            ..TransformGroup::default()
        },
    );
    doc.comp_mut(comp).unwrap().layers.insert(0, layer);
    (doc, comp)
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
    lit(doc, comp, if loops { 30 } else { 0 })
}

fn lit(doc: Document, comp: Uuid, frame: u64) -> Option<(u32, u32, u32, u32)> {
    let mut shared = HeadlessRenderer::shared().unwrap();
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    Solid,
    Precomp,
    Clip,
}

#[test]
fn a_reactions_transform_keeps_a_picture_past_its_edges() {
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let grown = |on: On, marked: bool| {
        let (mut doc, comp) = solid_scene();
        let mut transform = lumit_core::fx::builtins::instantiate("transform").unwrap();
        for p in &mut transform.params {
            let value = match p.id.as_str() {
                "anchor_x" | "anchor_y" | "position_x" | "position_y" => 40.0,
                "scale_x" | "scale_y" => 150.0,
                _ => continue,
            };
            p.value = EffectValue::Float(Property::fixed(value));
        }
        if marked {
            let key = lumit_core::reactions::ROOM_KEY.to_owned();
            transform.extra.insert(key, true.into());
        }
        let small = CompSettings {
            width: 80,
            height: 80,
            ..CompSettings::default()
        };
        let (inner, ops) = new_comp_ops(&doc, small, None);
        for op in &ops {
            apply(&mut doc, op).unwrap();
        }
        let mut full = doc.comp(comp).unwrap().layers[0].clone();
        for p in [
            &mut full.transform.position_x,
            &mut full.transform.position_y,
        ] {
            *p = Property::fixed(40.0);
        }
        doc.comp_mut(inner).unwrap().layers.insert(0, full);
        let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
        match on {
            On::Solid => layer.effects = vec![transform],
            On::Precomp => {
                layer.kind = LayerKind::Precomp { comp: inner };
                layer.effects = vec![transform];
            }
            On::Clip => {
                let r = |n: i64| lumit_core::time::Rational::new(n, 1).unwrap();
                let source = ClipSource::Comp(inner);
                let mut clip = Clip::new(source, r(0), r(1), r(0), r(1));
                let frame = (f64::from(SIZE), f64::from(SIZE));
                let placed = PicturePlacement::new((80.0, 80.0), frame, Sizing::Original);
                clip.placement = Some(Box::new(placed));
                let still = lumit_core::fx::builtins::instantiate("math").unwrap();
                clip.graph = Some(Box::new(LayerGraph {
                    edges: vec![Edge {
                        from: OutputRef::Driver {
                            node: still.id,
                            port: "value".into(),
                        },
                        to: InputRef::Param {
                            node: NodeRef::Effect(transform.id),
                            port: "rotation".into(),
                        },
                    }],
                    nodes: vec![still],
                    ..Default::default()
                }));
                clip.effects = vec![transform];
                layer.kind = LayerKind::Sequence {
                    clips: vec![clip].into(),
                };
                layer.transform = TransformGroup::default();
            }
        }
        lit(doc, comp, 0).unwrap()
    };
    for on in [On::Solid, On::Precomp, On::Clip] {
        assert_eq!(grown(on, false), (120, 120, 199, 199), "{on:?}");
        let (left, top, right, bottom) = grown(on, true);
        for (edge, at) in [(left, 100), (top, 100), (right, 219), (bottom, 219)] {
            assert!(
                edge.abs_diff(at) <= 1,
                "{on:?} {left} {top} {right} {bottom}"
            );
        }
    }
}

#[test]
fn a_wire_on_a_stroke_draws_it_wider_around_the_same_middle() {
    use lumit_core::reactions::shapes;
    if HeadlessRenderer::shared().is_err() {
        lumit_gpu::no_adapter();
        return;
    }
    let (mut doc, comp) = solid_scene();
    let mut contents = square();
    let [ShapeEntry::Item(item)] = contents.as_mut_slice() else {
        panic!("one item");
    };
    item.stroke = Some([1.0; 4].map(Property::fixed));
    let port = shapes::port(item.id, "stroke_width");
    let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
    layer.kind = LayerKind::Shape { contents };
    assert_eq!(lit(doc.clone(), comp, 0), Some((120, 120, 199, 199)));

    let mut math = lumit_core::fx::builtins::instantiate("math").unwrap();
    for p in &mut math.params {
        match p.id.as_str() {
            "operation" => p.value = EffectValue::Choice(0),
            "a" => p.value = EffectValue::Float(Property::fixed(40.0)),
            "b" => p.value = EffectValue::Float(Property::fixed(0.0)),
            _ => {}
        }
    }
    let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
    layer.graph.edges.push(Edge {
        from: OutputRef::Driver {
            node: math.id,
            port: "value".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Source,
            port,
        },
    });
    layer.graph.nodes.push(math);
    assert_eq!(lit(doc.clone(), comp, 0), Some((100, 100, 219, 219)));

    doc.comp_mut(comp).unwrap().layers[0].switches.fx = false;
    assert_eq!(lit(doc, comp, 0), Some((120, 120, 199, 199)));
}

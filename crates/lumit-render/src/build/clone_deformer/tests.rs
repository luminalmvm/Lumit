use super::*;
use lumit_core::fx::builtins::instantiate;
use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
use lumit_core::model::{Document, EffectInstance, EffectValue, LayerKind, LinearColour};
use lumit_core::ops::{apply, Op};

fn set(e: &mut EffectInstance, id: &str, v: EffectValue) {
    e.params.iter_mut().find(|p| p.id == id).unwrap().value = v;
}

fn number(v: f64) -> EffectValue {
    EffectValue::Float(lumit_core::anim::Property::fixed(v))
}

type Outline = lumit_core::fx::effects::clone_deformer::Outline;

fn rounded(radius: f64, wired: Option<f64>) -> Outline {
    copied(radius, wired, 0.0, false)
}

fn copied(radius: f64, wired: Option<f64>, art_x: f64, older: bool) -> Outline {
    let mut doc = Document::new();
    let settings = lumit_core::edits::CompSettings::default();
    let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let path = lumit_core::mask::Mask::rectangle(0.0, 0.0, 200.0, 100.0).path;
    let white = LinearColour([1.0; 4]);
    let contents = vec![lumit_core::shape::modifier::ShapeEntry::Item(
        lumit_core::shape::ShapeItem::filled("Box", path, white),
    )];
    let end = doc.comp(comp).unwrap().duration.0;
    let shape = |name: &str| {
        let kind = LayerKind::Shape {
            contents: contents.clone(),
        };
        lumit_core::edits::base_layer(name.into(), kind, end, Default::default())
    };
    let mut art = shape("art");
    art.transform.position_x = lumit_core::anim::Property::fixed(art_x);
    let mut owner = shape("owner");
    let mut grid = instantiate("grid").unwrap();
    set(&mut grid, "columns", number(1.0));
    set(&mut grid, "rows", number(1.0));
    let mut copies = instantiate("clone_to_points").unwrap();
    set(&mut copies, "clone_layer", EffectValue::Layer(Some(art.id)));
    let mut round = instantiate("clone_deformer").unwrap();
    set(&mut round, "mode", EffectValue::Choice(1));
    set(&mut round, "deformer", EffectValue::Choice(2));
    set(&mut round, "radius", number(radius));
    let mut graph = LayerGraph::default();
    graph.edges.push(Edge {
        from: OutputRef::EffectData {
            effect: grid.id,
            port: "points".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(copies.id),
            port: "points".into(),
        },
    });
    if let Some(v) = wired {
        let mut remap = instantiate("remap").unwrap();
        set(&mut remap, "out_low", number(v));
        set(&mut remap, "out_high", number(v));
        graph.edges.push(Edge {
            from: OutputRef::Driver {
                node: remap.id,
                port: "value".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(round.id),
                port: "radius".into(),
            },
        });
        graph.nodes.push(remap);
    }
    owner.graph = graph;
    owner.effects = vec![grid, copies, round];
    let id = owner.id;
    for layer in [art, owner] {
        let layer = Box::new(layer);
        let index = 0;
        apply(&mut doc, &Op::AddLayer { comp, index, layer }).unwrap();
    }
    if older {
        lumit_core::fx::builtins::keep_unplaced_copies(&mut doc, |_| true);
    }
    let doc = Arc::new(doc);
    let comp = doc.comp(comp).unwrap();
    let owner = comp.layers.iter().find(|l| l.id == id).unwrap();
    let flat = lumit_core::fx::points::Projection::FLAT;
    let none = lumit_core::fx::drivers::NO_CLONE;
    let (shapes, _) = carriage(&doc, comp, owner, 2, 0.0, 0.0, flat, &Silence, none);
    shapes.unwrap().result.clone().unwrap()
}

struct Silence;

impl lumit_core::fx::registry::AudioTap for Silence {
    fn samples(&self, _: uuid::Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }
}

#[test]
fn a_wire_into_the_radius_rounds_the_outlines() {
    assert_ne!(rounded(0.0, None), rounded(20.0, None));
    assert_eq!(rounded(0.0, Some(20.0)), rounded(20.0, None));
}

#[test]
fn an_older_projects_outlines_stay_where_their_layer_was_not_read() {
    let at = |x, older| copied(0.0, None, x, older);
    assert_eq!(at(-5000.0, true), at(0.0, true));
    assert_ne!(at(-5000.0, false), at(0.0, false));
}

#[test]
fn a_masked_title_is_cut_out_at_its_own_size() {
    let title = lumit_core::model::TextDocument {
        text: "HEH".into(),
        expression: None,
        keys: None,
        number: None,
        size: 40.0,
        fill: LinearColour([1.0; 4]),
        path: None,
        path_offset: lumit_core::anim::Property::zero(),
        animators: vec![lumit_core::text::TextAnimator::new("A")],
        captions: None,
        style: Box::default(),
        paragraph: Default::default(),
        extra: Default::default(),
    };
    let block = lumit_text::TextBlock::of(&title, "HEH");
    let drawn = lumit_text::rasterise(&block, &[lumit_core::text::GlyphXform::default(); 3]);
    let drawn = [drawn.width as f32, drawn.height as f32];

    let mut doc = Document::new();
    let settings = lumit_core::edits::CompSettings::default();
    let (comp, ops) = lumit_core::edits::new_comp_ops(&doc, settings, None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let end = doc.comp(comp).unwrap().duration.0;
    let layer = |name: &str, kind| {
        lumit_core::edits::base_layer(name.into(), kind, end, Default::default())
    };
    let mut words = layer("words", LayerKind::Text { document: title });
    words.masks = vec![lumit_core::mask::Mask::rectangle(0.0, 0.0, 30.0, 30.0)];
    let mut owner = layer("owner", LayerKind::Shape { contents: vec![] });
    let mut cut = instantiate("clone_deformer").unwrap();
    set(
        &mut cut,
        lumit_core::fx::effects::clone_deformer::BOOLEAN_LAYER,
        EffectValue::Layer(Some(words.id)),
    );
    owner.effects = vec![cut];
    let id = owner.id;
    for layer in [words, owner] {
        let layer = Box::new(layer);
        let index = 0;
        apply(&mut doc, &Op::AddLayer { comp, index, layer }).unwrap();
    }
    let doc = Arc::new(doc);
    let comp = doc.comp(comp).unwrap();
    let owner = comp.layers.iter().find(|l| l.id == id).unwrap();
    let flat = lumit_core::fx::points::Projection::FLAT;
    let none = lumit_core::fx::drivers::NO_CLONE;
    let (_, boolean) = carriage(&doc, comp, owner, 0, 0.0, 0.0, flat, &Silence, none);
    assert_eq!(boolean.unwrap().size, drawn);
}

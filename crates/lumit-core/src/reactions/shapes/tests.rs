#![allow(clippy::unwrap_used, clippy::panic)]
use super::super::tests::{scene, Hits};
use super::super::{live, Hearing, Reaction};
use super::*;
use crate::mask::Mask;
use crate::model::{art_shift, LinearColour, ProjectItem};
use crate::reactions::live::Dial;

fn drawn() -> (Composition, Uuid) {
    let mut comp = scene();
    let square = Mask::rectangle(10.0, 10.0, 40.0, 40.0).path;
    let mut item = ShapeItem::filled("Box", square, LinearColour::BLACK);
    item.stroke = Some([1.0; 4].map(Property::fixed));
    item.stroke_width = Property::fixed(4.0);
    let id = item.id;
    let mut layer = crate::edits::null_layer(&comp);
    layer.kind = LayerKind::Shape {
        contents: vec![ShapeEntry::Item(item)],
    };
    comp.layers.push(layer);
    (comp, id)
}

fn reacting(comp: &mut Composition, port: &str, reaction: Reaction) {
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: None,
        at: 0.0,
    };
    let mut graph = react(comp, &comp.layers[0], &[port], ask).unwrap();
    crate::reactions::tests::at_once(&mut graph);
    graph.validate(&[]).unwrap();
    comp.layers[0].graph = graph;
}

fn at(comp: &Composition, t: f64) -> Layer {
    let mut doc = Document::new();
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    let doc = Arc::new(doc);
    let comp = doc.comp(comp.id).unwrap();
    moved(&doc, comp, t, &Hits).layers[0].clone()
}

fn item(layer: &Layer) -> &ShapeItem {
    match contents(layer) {
        Some([ShapeEntry::Item(item)]) => item,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_stroke_grows_on_top_of_its_own_width_and_the_art_stays_put() {
    let (mut comp, id) = drawn();
    reacting(&mut comp, &port(id, "stroke_width"), Reaction::Pulse);
    let width = |t| item(&at(&comp, t)).stroke_width.value_at(t);
    assert_eq!([0.5, 1.2, 1.7].map(width), [4.0, 14.0, 4.0]);
    assert_eq!(art_shift(&at(&comp, 1.2), 1.2), (-5.0, -5.0));
    assert_eq!(art_shift(&at(&comp, 1.7), 1.7), (0.0, 0.0));
    assert_eq!(item(&comp.layers[0]).stroke_width, Property::fixed(4.0));

    comp.layers[0].switches.fx = false;
    assert_eq!(item(&at(&comp, 1.2)).stroke_width.value_at(1.2), 4.0);
}

#[test]
fn an_outline_steps_through_colours_and_keeps_its_own() {
    let (mut comp, id) = drawn();
    let port = port(id, "stroke_colour");
    reacting(&mut comp, &port, Reaction::Step);
    let graph = &comp.layers[0].graph;
    let red = [[1.0, 0.0, 0.0]];
    comp.layers[0].graph = colours::paint(graph, SUBJECT, &port, &red).unwrap();
    let colour = |t| {
        let layer = at(&comp, t);
        let c = item(&layer).stroke.as_ref().unwrap();
        c.each_ref().map(|p| p.value_at(t))
    };
    assert_eq!(colour(0.5), [1.0; 4]);
    assert_eq!(colour(1.2), [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(colour(2.2), [1.0; 4]);
}

#[test]
fn a_shapes_reaction_is_tuned_swapped_and_removed_like_any_other() {
    let (mut comp, id) = drawn();
    let port = port(id, "opacity");
    reacting(&mut comp, &port, Reaction::Pulse);
    let graph = &comp.layers[0].graph;
    let now = live::live(graph, SUBJECT, &port).unwrap();
    assert_eq!(
        (now.reaction, now.amount),
        (Some(Reaction::Pulse), Some(-50.0))
    );
    let next = live::tune(&comp, graph, SUBJECT, &port, Dial::Amount, -80.0).unwrap();
    let next = live::swap(&comp, &next, (SUBJECT, None), &port, Reaction::Bounce, 0.0).unwrap();
    let now = live::live(&next, SUBJECT, &port).unwrap();
    assert_eq!(
        (now.reaction, now.amount),
        (Some(Reaction::Bounce), Some(-80.0))
    );
    let bare = live::remove(&next, SUBJECT, &port).unwrap();
    assert!(bare.nodes.is_empty() && bare.edges.is_empty());
}

#[test]
fn every_wire_follows_a_copied_shape() {
    let (id, copy) = (Uuid::now_v7(), Uuid::now_v7());
    let mut wire = port(id, "fill_colour");
    relink(&mut wire, |held| {
        assert_eq!(*held, id);
        *held = copy;
    });
    assert_eq!(parse(&wire), Some((copy, "fill_colour")));
}

#[test]
fn a_deleted_shape_takes_its_reaction_and_undo_brings_both_back() {
    let (mut comp, id) = drawn();
    reacting(&mut comp, &port(id, "opacity"), Reaction::Pulse);
    let (scene, was) = (comp.id, comp.layers[0].clone());
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Composition(comp.into()));
    let gone = crate::ops::Op::SetShapeContents {
        comp: scene,
        layer: was.id,
        contents: Vec::new(),
    };
    let back = crate::ops::apply(&mut doc, &gone).unwrap();
    let left = &doc.comp(scene).unwrap().layers[0].graph;
    assert!(left.nodes.is_empty() && left.edges.is_empty());
    crate::ops::apply(&mut doc, &back).unwrap();
    assert_eq!(doc.comp(scene).unwrap().layers[0], was);
}

#![allow(clippy::unwrap_used)]
use std::sync::Arc;

use super::super::tests::{scene, Hits};
use super::super::{react as react_on, Hearing};
use super::*;
use crate::expression::ExpressionContext;
use crate::fx::builtins;
use crate::fx::drivers::resolve_drivers_in;
use crate::fx::params::{ParamId, Value};
use crate::model::{Document, ProjectItem};

const WHITE: [f64; 4] = [1.0, 1.0, 1.0, 1.0];

fn glowing(reaction: Reaction) -> (EffectInstance, LayerGraph) {
    let mut glow = builtins::instantiate("glow").unwrap();
    set_colour(&mut glow, "tint", WHITE);
    let ask = Ask {
        reaction,
        hearing: Hearing::Comp,
        amount: None,
        at: 0.0,
    };
    let mut graph = react_on(&scene(), &LayerGraph::default(), &glow, &["tint"], ask).unwrap();
    crate::reactions::tests::at_once(&mut graph);
    graph.validate(std::slice::from_ref(&glow)).unwrap();
    (glow, graph)
}

fn shown(glow: &EffectInstance, graph: &LayerGraph, t: f64) -> [f32; 4] {
    let comp = scene();
    let id = comp.id;
    let mut document = Document::new();
    document.items.push(ProjectItem::Composition(comp.into()));
    let context = Arc::new(ExpressionContext {
        document: Arc::new(document),
        comp: Some(id),
        layer: None,
        comp_time: t,
        current_depth: 0,
        inputs: None,
    });
    let stack = std::slice::from_ref(glow);
    let found = resolve_drivers_in(graph, t, context, Some(&Hits), Some(stack));
    match found.param(NodeRef::Effect(glow.id), ParamId::new("tint")) {
        Some(Value::Colour(c)) => c,
        _ => [-1.0; 4],
    }
}

const RED: [f64; 3] = [1.0, 0.0, 0.0];
const BLUE: [f64; 3] = [0.0, 0.0, 1.0];
const W: [f32; 4] = [1.0; 4];
const R: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const B: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

#[test]
fn a_step_walks_the_list_and_comes_back_to_the_rows_own_colour() {
    let (glow, graph) = glowing(Reaction::Step);
    let graph = paint(&graph, glow.id, "tint", &[RED, BLUE]).unwrap();
    let seen = [0.5, 1.2, 1.8, 2.2, 3.2, 4.2].map(|t| shown(&glow, &graph, t));
    assert_eq!(seen, [W, R, R, B, W, R]);
}

#[test]
fn a_pulse_goes_to_the_colour_and_back_and_a_swap_keeps_the_list() {
    let (glow, graph) = glowing(Reaction::Step);
    let graph = paint(&graph, glow.id, "tint", &[RED]).unwrap();
    for to in [Reaction::Pulse, Reaction::Gate] {
        let next = live::swap(&scene(), &graph, (glow.id, None), "tint", to, 0.0).unwrap();
        next.validate(std::slice::from_ref(&glow)).unwrap();
        let now = live::live(&next, glow.id, "tint").unwrap();
        assert_eq!(
            (now.reaction, now.colours),
            (Some(to), vec![[1.0, 0.0, 0.0, 1.0]])
        );
        assert_eq!([0.5, 1.2, 1.8].map(|t| shown(&glow, &next, t)), [W, R, W]);
        assert!(live::remove(&next, glow.id, "tint")
            .unwrap()
            .nodes
            .is_empty());
    }
    assert!(live::swap(
        &scene(),
        &graph,
        (glow.id, None),
        "tint",
        Reaction::Bounce,
        0.0
    )
    .is_err());
}

#[test]
fn a_moving_colour_of_the_row_still_shows_in_silence() {
    let (mut glow, graph) = glowing(Reaction::Pulse);
    set_colour(&mut glow, "tint", [0.2, 0.4, 0.6, 1.0]);
    assert_eq!(shown(&glow, &graph, 0.5), [0.2, 0.4, 0.6, 1.0]);
}

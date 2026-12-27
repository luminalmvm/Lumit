use uuid::Uuid;

use super::live::{self, into};
use super::{out, set_number, Ask, Chain, Reaction, ReactionError};
use crate::anim::Property;
use crate::fx::drivers::colour_cycle::COLOUR_PORT;
use crate::fx::drivers::colour_steps::{COLOURS, MATCH_NAME, POSITION, START};
use crate::graph::{Edge, LayerGraph, NodeRef};
use crate::model::{EffectInstance, EffectValue};

pub const PART: &str = "colours";
const FIRST_STEPS: usize = 3;
const ALIKE: f64 = 0.35;

#[must_use]
pub fn takes(reaction: Reaction) -> bool {
    feed(reaction).is_some()
}

fn feed(reaction: Reaction) -> Option<(&'static str, bool)> {
    match reaction {
        Reaction::Pulse => Some(("level", true)),
        Reaction::Gate => Some(("gate", true)),
        Reaction::Step => Some(("count", false)),
        _ => None,
    }
}

fn colour(node: &EffectInstance, row: &str) -> Option<[f64; 4]> {
    node.colour_at(row, 0.0)
}

fn set_colour(node: &mut EffectInstance, row: &str, to: [f64; 4]) {
    for p in node.params.iter_mut().filter(|p| p.id == row) {
        p.value = EffectValue::Colour(to.map(Property::fixed));
    }
}

fn count(node: &EffectInstance) -> usize {
    node.float_at("count", 0.0)
        .unwrap_or(1.0)
        .clamp(1.0, COLOURS.len() as f64) as usize
}

#[must_use]
pub(super) fn listed(node: &EffectInstance) -> Vec<[f64; 4]> {
    let rows = COLOURS.iter().take(count(node));
    rows.filter_map(|row| colour(node, row)).collect()
}

fn list(node: &mut EffectInstance, colours: &[[f64; 4]]) -> Result<(), ReactionError> {
    for (row, to) in COLOURS.iter().zip(colours) {
        set_colour(node, row, *to);
    }
    set_number(node, "count", colours.len().clamp(1, COLOURS.len()) as f64)
}

fn unlike(node: &EffectInstance, own: [f64; 4]) -> Vec<[f64; 4]> {
    let far = |c: &[f64; 4]| {
        let gaps = c.iter().zip(own).take(3).map(|(a, b)| (a - b).abs());
        gaps.fold(0.0, f64::max) > ALIKE
    };
    let all = COLOURS.iter().filter_map(|row| colour(node, row));
    all.filter(far)
        .map(|[r, g, b, _]| [r, g, b, own[3]])
        .collect()
}

pub(super) fn react(
    graph: &LayerGraph,
    target: NodeRef,
    (port, own): (&str, [f64; 4]),
    ask: Ask,
) -> Result<LayerGraph, ReactionError> {
    let (from, blend) = feed(ask.reaction).ok_or(ReactionError::NoControl)?;
    let mut chain = Chain {
        reaction: ask.reaction,
        nodes: Vec::new(),
        edges: Vec::new(),
    };
    let ear = super::band(graph, &mut chain, ask.hearing)?;
    let id = chain.mint(MATCH_NAME, PART, &[("mixes", f64::from(blend))])?;
    let node = chain.nodes.last_mut().ok_or(ReactionError::NotBuilt)?;
    set_colour(node, START, own);
    let most = if blend { 1 } else { FIRST_STEPS };
    let first: Vec<_> = unlike(node, own).into_iter().take(most).collect();
    list(node, &first)?;
    chain.wire(out(ear, from), id, POSITION);
    let to = into(target, port);
    let mut graph = graph.clone();
    graph.edges.retain(|e| e.to != to);
    let from = out(id, COLOUR_PORT);
    chain.edges.push(Edge { from, to });
    graph.nodes.extend(chain.nodes);
    graph.edges.extend(chain.edges);
    Ok(graph)
}

pub(super) fn swap(
    graph: &LayerGraph,
    steps: Uuid,
    band: Uuid,
    reaction: Reaction,
) -> Result<LayerGraph, ReactionError> {
    let (from, blend) = feed(reaction).ok_or(ReactionError::NoControl)?;
    let mut next = graph.clone();
    let node = next.nodes.iter_mut().find(|n| n.id == steps);
    let node = node.ok_or(ReactionError::NotBuilt)?;
    live::mark(node, reaction, PART);
    set_number(node, "mixes", f64::from(blend))?;
    match reaction {
        Reaction::Gate => set_number(node, "count", 1.0)?,
        Reaction::Step if count(node) == 1 => set_number(node, "count", FIRST_STEPS as f64)?,
        _ => {}
    }
    let to = into(NodeRef::Driver(steps), POSITION);
    next.edges.retain(|e| e.to != to);
    let from = out(band, from);
    next.edges.push(Edge { from, to });
    Ok(next)
}

pub fn paint(
    graph: &LayerGraph,
    subject: Uuid,
    port: &str,
    colours: &[[f64; 3]],
) -> Result<LayerGraph, ReactionError> {
    if colours.is_empty() || colours.len() > COLOURS.len() {
        return Err(ReactionError::NoControl);
    }
    let steps = live::steps_of(graph, subject, port).ok_or(ReactionError::NoControl)?;
    let mut next = graph.clone();
    let node = next.nodes.iter_mut().find(|n| n.id == steps);
    let node = node.ok_or(ReactionError::NotBuilt)?;
    let alpha = colour(node, START).map_or(1.0, |c| c[3]);
    let colours: Vec<_> = colours
        .iter()
        .map(|[r, g, b]| [*r, *g, *b, alpha])
        .collect();
    list(node, &colours)?;
    Ok(next)
}

#[cfg(test)]
mod tests;

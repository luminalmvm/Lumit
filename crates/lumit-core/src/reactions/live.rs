use std::sync::Arc;

use serde_json::json;
use uuid::Uuid;

use super::{colours, react, set_number, shapes, wire, Ask, Hearing, Reaction, ReactionError, Row};
use crate::anim::{Animation, Property};
use crate::expression::ExpressionContext;
use crate::fx::drivers::audio_level::{SOURCE_LAYER, SOURCE_THIS_COMP};
use crate::fx::drivers::colour_steps::START;
use crate::fx::drivers::frequency_band;
use crate::fx::drivers::hit_shape::{self, Side};
use crate::fx::params::Value;
use crate::graph::{InputRef, LayerGraph, NodeRef, OutputRef};
use crate::model::{Composition, EffectInstance, EffectValue};

const MARK: &str = "reaction";
pub(super) const SHAPE: &str = "shape";
const LONGEST: f64 = 60.0;
const MOST_STEPS: f64 = 64.0;
const FASTEST: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dial {
    Amount,
    Speed,
    Steps,
    Base,
    Attack,
    Release,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    pub reaction: Option<Reaction>,
    pub band: Uuid,
    pub amount: Option<f64>,
    pub speed: Option<f64>,
    pub steps: Option<f64>,
    pub base: Option<f64>,
    pub attack: Option<f64>,
    pub release: Option<f64>,
    pub curves: Option<[Property; 2]>,
    pub rows: Vec<String>,
    pub shared: bool,
    pub colours: Vec<[f64; 4]>,
    pub on: bool,
    pub parts: Vec<Uuid>,
}

pub(super) fn mark(node: &mut EffectInstance, reaction: Reaction, part: &str) {
    let told = json!({ "kind": reaction.id(), "part": part });
    node.extra.insert(MARK.to_owned(), told);
}

fn adding(node: &EffectInstance) -> bool {
    marked(node).is_some_and(|(_, part)| part == super::OWN || part == colours::PART)
}

fn only_row<'a>(graph: &'a LayerGraph, adder: &EffectInstance) -> Option<(NodeRef, &'a String)> {
    let mut rows = graph
        .edges
        .iter()
        .filter_map(|e| match (&e.from, &e.to) {
            (
                OutputRef::Driver { node, .. },
                InputRef::Param {
                    node: on @ (NodeRef::Effect(_) | NodeRef::Source),
                    port,
                },
            ) if *node == adder.id => Some((*on, port)),
            _ => None,
        })
        .filter(|_| adding(adder));
    rows.next().filter(|_| rows.next().is_none())
}

#[must_use]
pub fn adds(graph: &LayerGraph, node: &EffectInstance) -> bool {
    only_row(graph, node).is_some()
}

#[must_use]
pub fn own(
    graph: &LayerGraph,
    stack: Option<&[EffectInstance]>,
    context: &Arc<ExpressionContext>,
    adder: &EffectInstance,
    t: f64,
) -> Option<(&'static str, Value)> {
    let (on, port) = only_row(graph, adder)?;
    let NodeRef::Effect(effect) = on else {
        let comp = context.document.comp(context.comp?)?;
        let layer = comp.layers.iter().find(|l| Some(l.id) == context.layer)?;
        let own = shapes::own(layer, port, t, context)?;
        let socket = match own {
            Value::Colour(_) => START,
            _ => "b",
        };
        return Some((socket, own));
    };
    let value = |e: &EffectInstance, t: f64| match e.param(port)? {
        EffectValue::Colour(_) => {
            let own = e.colour_in(port, t, context)?;
            Some((START, Value::Colour(own.map(|v| v as f32))))
        }
        _ => {
            let own = e.float_at_with_context(port, t, Arc::clone(context))?;
            Some(("b", Value::Float(own as f32)))
        }
    };
    if let Some(boxes) = stack {
        return value(boxes.iter().find(|e| e.id == effect)?, t);
    }
    let home = super::home(context, effect)?;
    value(home.effect, t - home.since)
}

fn marked(node: &EffectInstance) -> Option<(Reaction, &str)> {
    let told = node.extra.get(MARK)?;
    let kind = Reaction::from_id(told.get("kind")?.as_str()?)?;
    Some((kind, told.get("part")?.as_str()?))
}

fn knobs(part: &str, dial: Dial) -> &'static [(&'static str, f64)] {
    match (part, dial) {
        ("ends", Dial::Base) => &[("out_low", 1.0)],
        ("ends", Dial::Amount) => &[("out_high", 1.0)],
        ("base", Dial::Base) => &[("b", 1.0)],
        ("swing" | "arc", Dial::Amount) => &[("maximum", 1.0), ("minimum", -1.0)],
        ("flash", Dial::Amount) => &[("maximum", 1.0)],
        ("swing" | "flash" | "wander", Dial::Speed) => &[("frequency", 1.0)],
        ("phase", Dial::Speed) => &[("b", 360.0)],
        ("size" | "rate", Dial::Amount) => &[("b", 1.0)],
        ("steps", Dial::Steps) => &[("b", 1.0)],
        ("turn", Dial::Steps) => &[("input_2", 1.0)],
        ("turn" | "climb" | "bounce", Dial::Amount) => &[("input_3", 1.0)],
        ("bounce", Dial::Speed) => &[("input_4", 1.0)],
        (SHAPE, Dial::Amount) => &[("amount", 1.0)],
        (SHAPE, Dial::Attack) => &[("attack", 1.0)],
        (SHAPE, Dial::Release) => &[("release", 1.0)],
        _ => &[],
    }
}

pub(super) fn into(node: NodeRef, port: &str) -> InputRef {
    let port = port.to_owned();
    InputRef::Param { node, port }
}

fn fed_by(graph: &LayerGraph, to: &InputRef) -> Option<Uuid> {
    match graph.wire_into(to)? {
        OutputRef::Driver { node, .. } => Some(*node),
        _ => None,
    }
}

fn above(graph: &LayerGraph, tail: Uuid) -> Vec<Uuid> {
    let mut found = vec![tail];
    let mut at = 0;
    while let Some(id) = found.get(at).copied() {
        at += 1;
        for edge in &graph.edges {
            let (OutputRef::Driver { node: from, .. }, InputRef::Param { node, .. }) =
                (&edge.from, &edge.to)
            else {
                continue;
            };
            if *node == NodeRef::Driver(id) && !found.contains(from) {
                found.push(*from);
            }
        }
    }
    found
}

fn held(graph: &LayerGraph, node: &EffectInstance, port: &str) -> Option<f64> {
    if fed_by(graph, &into(NodeRef::Driver(node.id), port)).is_some() {
        return None;
    }
    match node.param(port)? {
        EffectValue::Float(p) => match p.animation {
            Animation::Static(v) => Some(v),
            _ => None,
        },
        _ => None,
    }
}

fn read(graph: &LayerGraph, chain: &[Uuid], dial: Dial) -> Option<f64> {
    let (node, part, (port, by)) = chain.iter().find_map(|id| {
        let node = graph.node(*id)?;
        let (_, part) = marked(node)?;
        Some((node, part, knobs(part, dial).first()?))
    })?;
    let value = held(graph, node, port)? / by;
    Some(match (part, dial) {
        ("ends", Dial::Amount) => value - held(graph, node, "out_low")?,
        ("rate" | "turn", Dial::Amount) => value * read(graph, chain, Dial::Steps)?,
        _ => value,
    })
}

fn write(graph: &mut LayerGraph, chain: &[Uuid], dial: Dial, value: f64) {
    for node in graph.nodes.iter_mut().filter(|n| chain.contains(&n.id)) {
        let Some(part) = marked(node).map(|(_, part)| part.to_owned()) else {
            continue;
        };
        for (port, by) in knobs(&part, dial) {
            let _ = set_number(node, port, value * by);
        }
    }
}

#[must_use]
pub fn subject(effect: Uuid) -> NodeRef {
    if effect == shapes::SUBJECT {
        NodeRef::Source
    } else {
        NodeRef::Effect(effect)
    }
}

fn tail_of(graph: &LayerGraph, effect: Uuid, port: &str) -> Option<Uuid> {
    fed_by(graph, &into(subject(effect), port))
}

fn band_in(graph: &LayerGraph, chain: &[Uuid]) -> Option<Uuid> {
    chain.iter().copied().find(|id| {
        graph
            .node(*id)
            .is_some_and(|n| n.effect.match_name == frequency_band::MATCH_NAME)
    })
}

struct Found {
    reaction: Option<Reaction>,
    band: Uuid,
    chain: Vec<Uuid>,
    rows: Vec<(String, Uuid)>,
}

fn find(graph: &LayerGraph, effect: Uuid, port: &str) -> Option<Found> {
    let tail = tail_of(graph, effect, port)?;
    let mut chain = above(graph, tail);
    let band = band_in(graph, &chain)?;
    chain.retain(|id| *id != band);
    let ending = graph.node(tail).filter(|n| !adding(n) || adds(graph, n));
    let reaction = ending.and_then(marked).map(|(kind, _)| kind);
    let ours = |id: &Uuid| {
        graph
            .node(*id)
            .and_then(marked)
            .is_some_and(|(kind, _)| Some(kind) == reaction)
    };
    let reaction = reaction.filter(|_| chain.iter().all(ours));
    let mut rows = Vec::new();
    for edge in &graph.edges {
        let (OutputRef::Driver { node: from, .. }, InputRef::Param { node, port: row }) =
            (&edge.from, &edge.to)
        else {
            continue;
        };
        if *node != subject(effect) {
            continue;
        }
        let own = row == port;
        let same = reaction.is_some() && above(graph, *from).iter().any(|id| chain.contains(id));
        if own || same {
            rows.push((row.clone(), *from));
        }
    }
    for (_, from) in &rows {
        for id in above(graph, *from) {
            if id != band && !chain.contains(&id) {
                chain.push(id);
            }
        }
    }
    Some(Found {
        reaction,
        band,
        chain,
        rows,
    })
}

fn part_in<'a>(graph: &'a LayerGraph, chain: &[Uuid], named: &str) -> Option<&'a EffectInstance> {
    let mut nodes = chain.iter().filter_map(|id| graph.node(*id));
    nodes.find(|n| marked(n).is_some_and(|(_, part)| part == named))
}

fn painter<'a>(graph: &'a LayerGraph, chain: &[Uuid]) -> Option<&'a EffectInstance> {
    part_in(graph, chain, colours::PART)
}

pub(super) fn steps_of(graph: &LayerGraph, effect: Uuid, port: &str) -> Option<Uuid> {
    let found = find(graph, effect, port)?;
    painter(graph, &found.chain).map(|n| n.id)
}

#[must_use]
pub fn live(graph: &LayerGraph, effect: Uuid, port: &str) -> Option<Live> {
    let found = find(graph, effect, port)?;
    let of = |dial| found.reaction.and_then(|_| read(graph, &found.chain, dial));
    let one_tail = found.rows.iter().all(|(_, from)| *from == found.rows[0].1);
    let shared = graph.edges.iter().any(|e| {
        matches!((&e.from, &e.to),
            (OutputRef::Driver { node: from, .. }, InputRef::Param { node, .. })
                if *from == found.band
                    && !matches!(node, NodeRef::Driver(id) if found.chain.contains(id)))
    });
    let parts = match found.reaction {
        Some(_) => found.chain.iter().copied().chain([found.band]).collect(),
        None => Vec::new(),
    };
    Some(Live {
        parts,
        on: found.rows.iter().all(|(_, tail)| {
            let tail = graph.node(*tail);
            tail.is_none_or(|n| n.enabled)
        }),
        reaction: found.reaction,
        band: found.band,
        amount: of(Dial::Amount),
        speed: of(Dial::Speed),
        steps: of(Dial::Steps),
        base: of(Dial::Base).filter(|_| one_tail),
        attack: of(Dial::Attack),
        release: of(Dial::Release),
        curves: found
            .reaction
            .and_then(|_| part_in(graph, &found.chain, SHAPE))
            .map(|n| Side::BOTH.map(|side| hit_shape::curve(n, side))),
        shared,
        colours: painter(graph, &found.chain).map_or_else(Vec::new, colours::listed),
        rows: found.rows.into_iter().map(|(row, _)| row).collect(),
    })
}

pub fn tune(
    comp: &Composition,
    graph: &LayerGraph,
    effect: Uuid,
    port: &str,
    dial: Dial,
    value: f64,
) -> Result<LayerGraph, ReactionError> {
    let found = find(graph, effect, port).ok_or(ReactionError::NoBand)?;
    let reaction = found.reaction.ok_or(ReactionError::NoControl)?;
    let chain = &found.chain;
    let now = |dial| read(graph, chain, dial);
    if now(dial).is_none() || !value.is_finite() {
        return Err(ReactionError::NoControl);
    }
    let mut next = graph.clone();
    match dial {
        Dial::Speed => {
            let top = match reaction {
                Reaction::Strobe => comp.frame_rate.fps() / 4.0,
                _ => FASTEST,
            };
            write(&mut next, chain, dial, value.clamp(0.0, top));
        }
        Dial::Attack | Dial::Release => {
            write(&mut next, chain, dial, value.clamp(0.0, LONGEST));
        }
        Dial::Steps => {
            let steps = value.round().clamp(2.0, MOST_STEPS);
            write(&mut next, chain, dial, steps);
            if let Some(amount) = now(Dial::Amount) {
                write(&mut next, chain, Dial::Amount, amount / steps);
            }
        }
        Dial::Amount => {
            for (_, tail) in &found.rows {
                let low = graph
                    .node(*tail)
                    .filter(|n| marked(n).is_some_and(|(_, part)| part == "ends"))
                    .and_then(|n| held(graph, n, "out_low"));
                if let Some(low) = low {
                    write(&mut next, &[*tail], dial, low + value);
                }
            }
            let plain: Vec<Uuid> = chain
                .iter()
                .copied()
                .filter(|id| {
                    let node = graph.node(*id).and_then(marked);
                    node.is_some_and(|(_, part)| part != "ends")
                })
                .collect();
            let each = now(Dial::Steps).unwrap_or(1.0);
            write(&mut next, &plain, dial, value / each);
        }
        Dial::Base => {
            let amount = now(Dial::Amount);
            write(&mut next, chain, dial, value);
            let ends = |id: &Uuid| {
                let node = graph.node(*id).and_then(marked);
                node.is_some_and(|(_, part)| part == "ends")
            };
            let ends: Vec<Uuid> = chain.iter().copied().filter(ends).collect();
            if let (Some(amount), false) = (amount, ends.is_empty()) {
                write(&mut next, &ends, Dial::Amount, value + amount);
            }
        }
    }
    Ok(next)
}

pub fn switch(
    graph: &LayerGraph,
    effect: Uuid,
    port: &str,
    on: bool,
) -> Result<LayerGraph, ReactionError> {
    let found = find(graph, effect, port).ok_or(ReactionError::NoBand)?;
    let mut next = graph.clone();
    for node in &mut next.nodes {
        if found.rows.iter().any(|(_, tail)| *tail == node.id) {
            node.enabled = on;
        }
    }
    Ok(next)
}

pub fn bend(
    graph: &LayerGraph,
    effect: Uuid,
    port: &str,
    side: Side,
    to: &Property,
) -> Result<LayerGraph, ReactionError> {
    let found = find(graph, effect, port).ok_or(ReactionError::NoBand)?;
    let shape = part_in(graph, &found.chain, SHAPE).map(|n| n.id);
    let mut next = graph.clone();
    let node = next.nodes.iter_mut().find(|n| Some(n.id) == shape);
    let bent = node.is_some_and(|node| hit_shape::bend(node, side, to));
    bent.then_some(next).ok_or(ReactionError::NoControl)
}

pub fn swap(
    comp: &Composition,
    graph: &LayerGraph,
    (effect, target): (Uuid, Option<&EffectInstance>),
    port: &str,
    reaction: Reaction,
    at: f64,
) -> Result<LayerGraph, ReactionError> {
    let found = find(graph, effect, port).ok_or(ReactionError::NoBand)?;
    if let Some(steps) = painter(graph, &found.chain) {
        return colours::swap(graph, steps.id, found.band, reaction);
    }
    let amount = found
        .reaction
        .and_then(|_| read(graph, &found.chain, Dial::Amount));
    let ask = Ask {
        reaction,
        hearing: Hearing::Band(found.band),
        amount,
        at,
    };
    let row = |(port, tail): &(String, Uuid)| {
        let amount = amount?;
        let base = read(graph, &[*tail], Dial::Base)?;
        Some(Row {
            port: port.clone(),
            base,
            amount,
            own: false,
        })
    };
    let bases: Option<Vec<Row>> = found.rows.iter().map(row).collect();
    let shape = |(port, _): &(String, Uuid)| Row {
        port: port.clone(),
        base: 0.0,
        amount: amount.unwrap_or(10.0),
        own: true,
    };
    let bases = match bases {
        None if effect == shapes::SUBJECT => Some(found.rows.iter().map(shape).collect()),
        bases => bases,
    };
    let mut next = match bases {
        Some(rows) => wire(comp.frame_rate.fps(), graph, effect, rows, ask)?,
        None => {
            let effect = target.ok_or(ReactionError::NoControl)?;
            let rows: Vec<&str> = found.rows.iter().map(|(row, _)| row.as_str()).collect();
            react(comp, graph, effect, &rows, ask)?
        }
    };
    let tails = found.rows.iter().map(|(_, from)| *from).collect();
    clear(&mut next, tails);
    Ok(next)
}

pub fn remove(graph: &LayerGraph, effect: Uuid, port: &str) -> Result<LayerGraph, ReactionError> {
    let found = find(graph, effect, port).ok_or(ReactionError::NoBand)?;
    let mut next = graph.clone();
    next.edges.retain(|e| {
        !found
            .rows
            .iter()
            .any(|(row, _)| e.to == into(subject(effect), row))
    });
    let tails = found.rows.iter().map(|(_, from)| *from).collect();
    clear(&mut next, tails);
    Ok(next)
}

pub(super) fn forget(graph: &mut LayerGraph, mut idle: Vec<Uuid>) {
    idle.retain(|id| graph.node(*id).and_then(marked).is_some());
    clear(graph, idle);
}

fn clear(graph: &mut LayerGraph, mut idle: Vec<Uuid>) {
    while let Some(id) = idle.pop() {
        let feeds = |e: &crate::graph::Edge| matches!(&e.from, OutputRef::Driver { node, .. } if *node == id);
        if graph.edges.iter().any(feeds) || graph.node(id).is_none() {
            continue;
        }
        let own = NodeRef::Driver(id);
        graph.edges.retain(|e| match (&e.from, &e.to) {
            (OutputRef::Driver { node: from, .. }, InputRef::Param { node, .. })
                if *node == own =>
            {
                idle.push(*from);
                false
            }
            (_, InputRef::Param { node, .. }) => *node != own,
            _ => true,
        });
        graph.nodes.retain(|n| n.id != id);
        graph.layout.retain(|(node, _)| *node != own);
        graph.widths.retain(|(node, _)| *node != own);
        graph.exposed.retain(|node| *node != own);
        for group in &mut graph.groups {
            group.members.retain(|node| *node != own);
        }
        graph.groups.retain(|group| !group.members.is_empty());
        graph.looks.retain(|node| node != own);
    }
}

pub fn aim(
    graph: &LayerGraph,
    band: Uuid,
    layer: Option<Uuid>,
) -> Result<LayerGraph, ReactionError> {
    let mut next = graph.clone();
    let node = next
        .nodes
        .iter_mut()
        .find(|n| n.id == band && n.effect.match_name == frequency_band::MATCH_NAME)
        .ok_or(ReactionError::NoBand)?;
    let source = match layer {
        Some(_) => SOURCE_LAYER,
        None => SOURCE_THIS_COMP,
    };
    set_number(node, "source", f64::from(source))?;
    for row in node.params.iter_mut().filter(|p| p.id == "audio") {
        row.value = EffectValue::Layer(layer);
    }
    Ok(next)
}

pub fn shape_band(node: &mut EffectInstance, rows: &[(&str, f64)], unless_at: Option<f64>) {
    for (row, value) in rows {
        let now = unless_at.and_then(|at| node.float_at(row, at));
        if now.is_some_and(|now| (now - value).abs() < 1e-6) {
            continue;
        }
        for p in node.params.iter_mut().filter(|p| p.id == *row) {
            p.value = EffectValue::Float(Property::fixed(*value));
        }
    }
}

#[cfg(test)]
mod tests;

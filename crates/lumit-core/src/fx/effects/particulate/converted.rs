use super::convert::{rule, Rule, KEY};
use crate::fx::builtins::schema;
use crate::model::{Document, EffectInstance};
use serde_json::{json, Value};

const NOTE: &str = "classic_converted";

fn notes(e: &EffectInstance, list: &str) -> Vec<String> {
    (e.extra.get(KEY))
        .and_then(|c| c.get(list))
        .and_then(Value::as_array)
        .map(|l| {
            l.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn lost(e: &EffectInstance) -> Vec<String> {
    let mut all = notes(e, "lost");
    all.extend(notes(e, "wires"));
    all.extend(notes(e, "expressions"));
    all.extend(notes(e, "drivers"));
    all
}

enum Move {
    Direct(&'static str),
    Via(&'static str, Box<EffectInstance>, &'static str),
    Drop,
}

fn moved(e: &mut EffectInstance, port: &str) -> Option<Move> {
    use super::convert::Law;
    use crate::model::EffectValue;
    let saved = e.extra.get(KEY)?;
    if !super::convert::is_physical(e) {
        return None;
    }
    let adapt = |new, op, input, value| {
        let mut math = crate::fx::builtins::instantiate("math")?;
        let mut h = blake3::Hasher::new_derive_key("lumit particulate conversion");
        h.update(e.id.as_bytes());
        h.update(port.as_bytes());
        let mut id = [0; 16];
        h.finalize_xof().fill(&mut id);
        math.id = uuid::Uuid::from_bytes(id);
        for p in &mut math.params {
            if p.id == "operation" {
                p.value = EffectValue::Choice(op);
            } else if p.id != input {
                p.value = EffectValue::Float(crate::anim::Property::fixed(value));
            }
        }
        Some(Move::Via(new, Box::new(math), input))
    };
    let new = match rule(port)? {
        Rule::Rename(new) => Some(Move::Direct(new)),
        Rule::Map(new, Law::Add(k)) => adapt(new, 0, "a", k),
        Rule::Map(new, Law::Times(k)) => adapt(new, 2, "a", k),
        Rule::Map(new, Law::AtLeast(k)) => adapt(new, 5, "a", k),
        Rule::Map(new, Law::Ground) => saved
            .get("half_height")
            .and_then(Value::as_f64)
            .and_then(|half| adapt(new, 1, "b", half)),
        _ => None,
    };
    if let Some(new) = new {
        return Some(new);
    }
    if let Some(list) = e
        .extra
        .get_mut(KEY)
        .and_then(Value::as_object_mut)
        .map(|c| c.entry("wires").or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut)
    {
        list.push(json!(port));
    }
    Some(Move::Drop)
}

pub fn prune(graph: &mut crate::graph::LayerGraph, effects: &mut [EffectInstance]) {
    use crate::graph::{Edge, InputRef, NodeRef, OutputRef};
    let mut extra = Vec::new();
    graph.edges.retain_mut(|edge| {
        let InputRef::Param {
            node: NodeRef::Effect(id),
            port,
        } = &mut edge.to
        else {
            return true;
        };
        let Some(e) = effects.iter_mut().find(|e| e.id == *id) else {
            return true;
        };
        match moved(e, port) {
            None => {}
            Some(Move::Direct(new)) => *port = new.to_owned(),
            Some(Move::Via(new, math, input)) => {
                let node = math.id;
                graph.nodes.push(*math);
                extra.push(Edge {
                    from: edge.from.clone(),
                    to: InputRef::Param {
                        node: NodeRef::Driver(node),
                        port: input.to_owned(),
                    },
                });
                edge.from = OutputRef::Driver {
                    node,
                    port: "value".into(),
                };
                *port = new.to_owned();
            }
            Some(Move::Drop) => return false,
        }
        true
    });
    graph.edges.extend(extra);
    graph.prune_rows(effects);
}

pub fn rewire_comp(graph: &mut crate::comp_graph::CompGraph) {
    use crate::comp_graph::{GraphEdge, GraphNode};
    let mut extra = Vec::new();
    let (nodes, edges) = (&mut graph.nodes, &mut graph.edges);
    edges.retain_mut(|edge| {
        let found = nodes.iter_mut().find_map(|node| match node {
            GraphNode::Fx(e) if e.id == edge.to => Some(e),
            _ => None,
        });
        match found.and_then(|e| moved(e, &edge.to_port)) {
            None => {}
            Some(Move::Direct(new)) => edge.to_port = new.to_owned(),
            Some(Move::Via(new, math, input)) => {
                let id = math.id;
                nodes.push(GraphNode::Fx(*math));
                extra.push(GraphEdge {
                    to: id,
                    to_port: input.to_owned(),
                    ..edge.clone()
                });
                edge.from = id;
                edge.from_port = "value".to_owned();
                edge.to_port = new.to_owned();
            }
            Some(Move::Drop) => return false,
        }
        true
    });
    edges.extend(extra);
}

fn layer_effects(doc: &Document) -> impl Iterator<Item = &EffectInstance> {
    use crate::model::ProjectItem;
    (doc.items.iter())
        .filter_map(|item| match item {
            ProjectItem::Composition(c) => Some(c),
            _ => None,
        })
        .flat_map(|c| c.layers.iter().flat_map(crate::planes::sources::worn))
}

#[must_use]
pub fn pending(doc: &Document) -> Vec<uuid::Uuid> {
    layer_effects(doc)
        .filter(|e| super::convert::will_convert(e))
        .map(|e| e.id)
        .collect()
}

fn tally<'a>(all: impl Iterator<Item = &'a EffectInstance>, fresh: &[uuid::Uuid]) -> [usize; 2] {
    let done: Vec<_> = all.filter(|e| fresh.contains(&e.id)).collect();
    [
        done.len(),
        done.iter().filter(|e| !lost(e).is_empty()).count(),
    ]
}

pub fn note(doc: &mut Document, fresh: &[uuid::Uuid]) {
    doc.extra.remove(NOTE);
    if fresh.is_empty() {
        return;
    }
    use crate::graph::{InputRef, NodeRef, OutputRef};
    use crate::model::ProjectItem;
    for item in &mut doc.items {
        let ProjectItem::Composition(comp) = item else {
            continue;
        };
        let comp = std::sync::Arc::make_mut(comp);
        let taps: Vec<_> = comp
            .layers
            .iter()
            .flat_map(|l| &l.graph.nodes)
            .filter(|n| n.effect.match_name == "layer_points")
            .filter_map(|n| n.layer_ref("source"))
            .collect();
        for layer in &mut comp.layers {
            let graph = &layer.graph;
            let mut tapped = taps.contains(&layer.id);
            for e in &mut layer.effects {
                if !fresh.contains(&e.id) {
                    continue;
                }
                let sampled = graph.edges.iter().any(|edge| {
                    matches!(&edge.from, OutputRef::EffectData { effect, port }
                        if *effect == e.id && port == "points")
                        && matches!(&edge.to, InputRef::Param { node: NodeRef::Driver(id), .. }
                            if graph.nodes.iter().any(|n| n.id == *id && n.effect.match_name == "points_sample"))
                });
                if tapped || sampled {
                    if let Some(saved) = e.extra.get_mut(KEY).and_then(Value::as_object_mut) {
                        saved.insert("drivers".to_owned(), json!(["Bake points"]));
                    }
                    tapped = false;
                }
            }
        }
    }
    let tally = json!(tally(layer_effects(doc), fresh));
    doc.extra.insert(NOTE.to_owned(), tally);
}

#[must_use]
pub fn counted(
    effects: &mut [EffectInstance],
    migrate: impl FnOnce(&mut [EffectInstance]),
) -> Vec<u32> {
    let fresh: Vec<_> = (effects.iter())
        .filter(|e| super::convert::will_convert(e))
        .map(|e| e.id)
        .collect();
    migrate(effects);
    let made = tally(effects.iter(), &fresh);
    made.iter().map_while(|n| u32::try_from(*n).ok()).collect()
}

#[must_use]
pub fn take_note(doc: &mut Document) -> Vec<u32> {
    let tally = doc.extra.remove(NOTE).unwrap_or_default();
    let at = |k: usize| {
        tally
            .get(k)
            .and_then(Value::as_u64)
            .and_then(|v| u32::try_from(v).ok())
    };
    [0, 1].into_iter().map_while(at).collect()
}

#[must_use]
pub fn badge(e: &EffectInstance) -> (Option<String>, Option<String>) {
    let lost = lost(e);
    if lost.is_empty() {
        return (None, None);
    }
    let rows = schema("particulate").map(|s| s.params).unwrap_or_default();
    let label = |id: &String| {
        rows.iter()
            .find(|p| p.id == id.as_str())
            .map_or_else(|| id.clone(), |p| p.label.to_owned())
    };
    let words: Vec<_> = lost.iter().map(label).collect();
    (Some("classic_lost".to_owned()), Some(words.join(", ")))
}

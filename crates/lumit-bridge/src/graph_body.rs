use crate::api::BridgeError;
use lumit_core::comp_graph::{
    ports_of, CompGraph, GraphEdge, GraphInput, GraphNode, InputKind, NODE_GRAPH,
};
use lumit_core::fx::{
    builtins,
    effects::node_graph,
    params::Unit,
    schema::{FxCategory, PortType},
};
use lumit_core::graph::{Edge, InputRef, NodeGroup, NodeRef, OutputRef};
use lumit_core::model::{Document, EffectInstance, Layer};
use lumit_core::preset::{comp_group_from_graph, comp_group_instantiated};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

type Result<T> = std::result::Result<T, BridgeError>;
type Socket = (Uuid, String);

struct Body {
    graph: CompGraph,
    ids: Vec<Uuid>,
    feeds: BTreeMap<String, Vec<Socket>>,
    exit: Socket,
}

fn fresh(
    source: &CompGraph,
    selected: &[Uuid],
    name: &str,
    at: [f64; 2],
    grouped: bool,
) -> (CompGraph, BTreeMap<Uuid, Uuid>) {
    let mut preset = comp_group_from_graph(source, name, 0, selected);
    if preset.layout.iter().all(|p| *p == [0.0, 0.0]) {
        for (i, p) in preset.layout.iter_mut().enumerate() {
            p[0] = i as f64 * 280.0;
        }
    }
    let added = comp_group_instantiated(&preset, at);
    let ids: BTreeMap<_, _> = preset
        .nodes
        .iter()
        .zip(&added.nodes)
        .map(|(old, n)| (old.id(), n.id()))
        .collect();
    let mut graph = CompGraph::new_with_output();
    graph.nodes = added.nodes;
    graph.edges = added.edges;
    graph.layout = added.layout;
    graph.ties = added.ties;
    graph.groups = added.inner;
    if grouped && !added.group.members.is_empty() {
        graph.groups.insert(0, added.group);
    }
    for (&old, &id) in &ids {
        if let Some((_, w)) = source.widths.iter().find(|(k, _)| *k == old) {
            graph.widths.push((id, *w));
        }
        if source.exposed.contains(&old) {
            graph.exposed.push(id);
        }
        graph.looks.set_colour(id, source.looks.colour(old));
        graph
            .looks
            .set_collapsed(id, source.looks.is_collapsed(old));
    }
    (graph, ids)
}

fn unpack(doc: &Document, fx: &EffectInstance, grouped: bool, at: [f64; 2]) -> Result<Body> {
    let source = node_graph::comp_of(fx)
        .and_then(|id| doc.comp(id))
        .ok_or(BridgeError::InvalidComp)?;
    let inner = source.graph.as_ref().ok_or(BridgeError::InvalidComp)?;
    let default =
        builtins::instantiate_for_raster(NODE_GRAPH, 1.0, 1.0).ok_or(BridgeError::InvalidEffect)?;
    if !fx.enabled
        || !fx.sample_temporally
        || fx.params.iter().any(|p| {
            node_graph::DECLARED_IDS.contains(&p.id.as_str()) && !default.params.contains(p)
        })
    {
        return Err(BridgeError::InvalidEffect);
    }
    let mut local = inner.clone();
    if inner
        .inputs()
        .any(|i| node_graph::DECLARED_IDS.contains(&i.id.as_str()))
    {
        return Err(BridgeError::InvalidEffect);
    }
    let projection = inner.project(&node_graph::overrides_of(fx, inner, None));
    for f in projection
        .effects
        .into_iter()
        .chain(projection.drivers.nodes)
    {
        if let Some(node) = local.nodes.iter_mut().find(|n| n.id() == f.id) {
            *node = GraphNode::Fx(f);
        }
    }
    let members: Vec<_> = local
        .nodes
        .iter()
        .filter(|n| matches!(n, GraphNode::Fx(_) | GraphNode::Read { .. }))
        .map(GraphNode::id)
        .collect();
    let (graph, ids) = fresh(
        &local,
        &members,
        fx.custom_name.as_deref().unwrap_or(&source.name),
        at,
        grouped,
    );
    let mut feeds = BTreeMap::new();
    let mut picture = false;
    for node in &inner.nodes {
        let GraphNode::Input { id, input } = node else {
            continue;
        };
        let key = if input.kind == InputKind::Picture && !picture {
            picture = true;
            "input".to_owned()
        } else {
            input.id.clone()
        };
        let targets = inner
            .edges
            .iter()
            .filter(|w| w.from == *id)
            .filter_map(|w| Some((*ids.get(&w.to)?, w.to_port.clone())))
            .collect();
        feeds.insert(key, targets);
    }
    let output = inner.output_id().ok_or(BridgeError::InvalidComp)?;
    let (end, port) = inner
        .wire_into(output, "input")
        .ok_or(BridgeError::InvalidEffect)?;
    let exit = (
        *ids.get(end).ok_or(BridgeError::InvalidEffect)?,
        port.to_owned(),
    );
    Ok(Body {
        feeds,
        exit,
        ids: graph.nodes.iter().map(GraphNode::id).collect(),
        graph,
    })
}

fn extend_group<T: Copy + PartialEq>(members: &mut Vec<T>, wrapper: T, added: &[T]) {
    if let Some(index) = members.iter().position(|k| *k == wrapper) {
        members.splice(index..=index, added.iter().copied());
    }
}

fn make_room<T: Copy + PartialEq>(
    layout: &mut [(T, [f64; 2])],
    wrapper: T,
    body: &CompGraph,
    at: [f64; 2],
) {
    let span = body
        .layout
        .iter()
        .map(|(_, pos)| pos[0] - at[0])
        .fold(0.0, f64::max);
    for (id, pos) in layout {
        if *id != wrapper && pos[0] > at[0] {
            pos[0] += span;
        }
    }
}

pub(crate) fn into_graph(
    doc: &Document,
    host: &mut CompGraph,
    wrapper: Uuid,
    grouped: bool,
    at: [f64; 2],
) -> Result<Vec<Uuid>> {
    let Some(GraphNode::Fx(fx)) = host.node(wrapper) else {
        return Err(BridgeError::InvalidEffect);
    };
    let Body {
        mut graph,
        ids,
        feeds,
        exit,
    } = unpack(doc, fx, grouped, at)?;
    let mut edges = Vec::new();
    for mut edge in host.edges.drain(..) {
        if edge.to == wrapper {
            let targets = feeds.get(&edge.to_port);
            if targets.is_none() && edge.to_port == "input" {
                continue;
            }
            for (to, port) in targets.ok_or(BridgeError::InvalidEffect)? {
                edges.push(GraphEdge {
                    to: *to,
                    to_port: port.clone(),
                    ..edge.clone()
                });
            }
        } else {
            if edge.from == wrapper {
                (edge.from, edge.from_port) = exit.clone();
            }
            edges.push(edge);
        }
    }
    edges.append(&mut graph.edges);
    host.edges = edges;
    host.nodes.retain(|n| n.id() != wrapper);
    make_room(&mut host.layout, wrapper, &graph, at);
    host.nodes.extend(graph.nodes);
    host.layout.retain(|(id, _)| *id != wrapper);
    host.widths.retain(|(id, _)| *id != wrapper);
    host.exposed.retain(|id| *id != wrapper);
    host.looks.retain(|id| id != wrapper);
    for group in &mut host.groups {
        extend_group(&mut group.members, wrapper, &ids);
    }
    host.layout.extend(graph.layout);
    host.widths.extend(graph.widths);
    host.exposed.extend(graph.exposed);
    host.groups.extend(graph.groups);
    host.ties.extend(graph.ties);
    host.looks.colours.extend(graph.looks.colours);
    host.looks.collapsed.extend(graph.looks.collapsed);
    host.validate(Some(doc))
        .map_err(|_| BridgeError::InvalidEffect)?;
    Ok(ids)
}

pub(crate) fn into_stack(
    doc: &Document,
    layer: &mut Layer,
    wrapper: Uuid,
    grouped: bool,
    at: [f64; 2],
) -> Result<Vec<Uuid>> {
    let index = layer
        .effects
        .iter()
        .position(|f| f.id == wrapper)
        .ok_or(BridgeError::InvalidEffect)?;
    let Body {
        graph,
        ids,
        feeds,
        exit,
    } = unpack(doc, &layer.effects[index], grouped, at)?;
    let mut wrapper_fx = layer.effects[index].clone();
    node_graph::refresh(&mut wrapper_fx, doc);
    let mut projection = graph.project(&[]);
    for picture in node_graph::inputs_of(&wrapper_fx)
        .iter()
        .filter(|input| input.kind == InputKind::Picture)
        .skip(1)
    {
        let Some(feed) = feeds.get(&picture.id) else {
            continue;
        };
        let row = wrapper_fx.params.iter().find(|p| p.id == picture.id);
        for (target, port) in feed {
            let param = projection
                .effects
                .iter_mut()
                .find(|f| f.id == *target)
                .and_then(|f| f.params.iter_mut().find(|p| p.id == *port))
                .ok_or(BridgeError::NotAStackEffect)?;
            if !matches!(
                param.value,
                lumit_core::model::EffectValue::Layer(_) | lumit_core::model::EffectValue::Clip(_)
            ) {
                return Err(BridgeError::NotAStackEffect);
            }
            param.value = row.map_or(lumit_core::model::EffectValue::Layer(None), |v| {
                v.value.clone()
            });
        }
    }
    let mut chain = Vec::new();
    let mut head = exit.0;
    if exit.1 != "output" || projection.effects.len() + projection.drivers.nodes.len() != ids.len()
    {
        return Err(BridgeError::NotAStackEffect);
    }
    loop {
        let i = projection
            .effects
            .iter()
            .position(|f| f.id == head)
            .ok_or(BridgeError::NotAStackEffect)?;
        let fx = projection.effects.remove(i);
        if builtins::def(&fx.effect.match_name)
            .is_none_or(|def| def.schema().category == FxCategory::Compositing)
        {
            return Err(BridgeError::NotAStackEffect);
        }
        chain.push(fx);
        match graph.wire_into(head, "input") {
            Some((from, "output")) => head = *from,
            _ => break,
        }
    }
    if !projection.effects.is_empty()
        || !feeds
            .get("input")
            .is_some_and(|ports| ports.iter().any(|(id, p)| *id == head && p == "input"))
    {
        return Err(BridgeError::NotAStackEffect);
    }
    chain.reverse();
    let host = &mut layer.graph;
    let reference = |id| {
        if projection.drivers.nodes.iter().any(|f| f.id == id) {
            NodeRef::Driver(id)
        } else {
            NodeRef::Effect(id)
        }
    };
    let members: Vec<_> = ids.iter().copied().map(reference).collect();
    let old = NodeRef::Effect(wrapper);
    let mut edges = Vec::new();
    for mut edge in host.edges.drain(..) {
        match &edge.to {
            InputRef::Param { node, port } if *node == old => {
                for (id, p) in feeds.get(port).ok_or(BridgeError::InvalidEffect)? {
                    edges.push(Edge {
                        from: edge.from.clone(),
                        to: InputRef::Param {
                            node: reference(*id),
                            port: p.clone(),
                        },
                    });
                }
                continue;
            }
            InputRef::Matte { effect } if *effect == wrapper => {
                return Err(BridgeError::InvalidEffect)
            }
            _ => {}
        }
        if let OutputRef::EffectOutput { effect } = &mut edge.from {
            if *effect == wrapper {
                *effect = exit.0;
            }
        }
        edges.push(edge);
    }
    if let Some(targets) = feeds.get("input") {
        for (id, p) in targets {
            if p == "matte" {
                let from = index
                    .checked_sub(1)
                    .and_then(|i| layer.effects.get(i))
                    .map_or(OutputRef::SourceMatte, |fx| OutputRef::EffectOutput {
                        effect: fx.id,
                    });
                edges.push(Edge {
                    from,
                    to: InputRef::Matte { effect: *id },
                });
            } else if p != "input" || *id != head {
                return Err(BridgeError::NotAStackEffect);
            }
        }
    }
    let mut used = chain.len().saturating_sub(1) + projection.drivers.edges.len();
    for edge in graph.edges.iter().filter(|w| w.to_port == "matte") {
        let from = match edge.from_port.as_str() {
            "output" => OutputRef::EffectOutput { effect: edge.from },
            "key" => OutputRef::EffectKey { effect: edge.from },
            _ => return Err(BridgeError::NotAStackEffect),
        };
        edges.push(Edge {
            from,
            to: InputRef::Matte { effect: edge.to },
        });
        used += 1;
    }
    if used != graph.edges.len() {
        return Err(BridgeError::NotAStackEffect);
    }
    edges.extend(projection.drivers.edges);
    host.edges = edges;
    make_room(&mut host.layout, old, &graph, at);
    for group in &mut host.groups {
        extend_group(&mut group.members, old, &members);
    }
    for g in graph.groups {
        host.groups.push(NodeGroup {
            name: g.name,
            colour: g.colour,
            members: g.members.into_iter().map(reference).collect(),
        });
    }
    host.layout
        .extend(graph.layout.into_iter().map(|(id, p)| (reference(id), p)));
    host.widths
        .extend(graph.widths.into_iter().map(|(id, w)| (reference(id), w)));
    host.exposed
        .extend(graph.exposed.into_iter().map(reference));
    host.looks.colours.extend(
        graph
            .looks
            .colours
            .into_iter()
            .map(|(id, c)| (reference(id), c)),
    );
    host.looks
        .collapsed
        .extend(graph.looks.collapsed.into_iter().map(reference));
    host.ties.extend(graph.ties);
    host.nodes.append(&mut projection.drivers.nodes);
    layer.effects.splice(index..=index, chain);
    let wanted = host.edges.len();
    host.prune_to(&layer.effects);
    if host.edges.len() != wanted {
        return Err(BridgeError::InvalidEffect);
    }
    host.validate(&layer.effects)
        .map_err(|_| BridgeError::InvalidEffect)?;
    Ok(ids)
}

pub(crate) fn selection(
    doc: &Document,
    source: &CompGraph,
    members: &[Uuid],
    name: &str,
) -> Result<CompGraph> {
    let (mut graph, ids) = fresh(source, members, name, [380.0, 320.0], false);
    let mut exits = BTreeSet::new();
    let mut inputs = BTreeMap::new();
    let mut incoming = source
        .edges
        .iter()
        .filter(|e| ids.contains_key(&e.to) && !ids.contains_key(&e.from))
        .collect::<Vec<_>>();
    incoming.sort_by_key(|e| e.to_port != "input");
    for edge in incoming {
        let key = (edge.from, edge.from_port.clone());
        let target = *ids.get(&edge.to).ok_or(BridgeError::InvalidEffect)?;
        let (id, port) = if let Some(pair) = inputs.get(&key) {
            *pair
        } else {
            let from = source.node(edge.from).ok_or(BridgeError::InvalidEffect)?;
            let socket = ports_of(source, from, Some(doc))
                .1
                .into_iter()
                .find(|p| p.id == edge.from_port)
                .ok_or(BridgeError::InvalidEffect)?;
            let kind = match socket.ty {
                PortType::Image => InputKind::Picture,
                PortType::Number => InputKind::Number,
                PortType::Colour => InputKind::Colour,
                _ => return Err(BridgeError::InvalidEffect),
            };
            let id = Uuid::now_v7();
            let input = match from {
                GraphNode::Input { input, .. } => input.clone(),
                _ => GraphInput {
                    id: format!("in_{}", id.simple()),
                    label: ports_of(
                        source,
                        source.node(edge.to).ok_or(BridgeError::InvalidEffect)?,
                        Some(doc),
                    )
                    .0
                    .into_iter()
                    .find(|p| p.id == edge.to_port)
                    .map_or(socket.label, |p| p.label),
                    kind,
                    default: [0.0; 4],
                    min: 0.0,
                    max: 100.0,
                    unit: Unit::Raw,
                    preview: match from {
                        GraphNode::Read { item, .. } => Some(*item),
                        _ => None,
                    },
                },
            };
            let pair = (
                id,
                if kind == InputKind::Picture {
                    "output"
                } else {
                    "value"
                },
            );
            graph
                .layout
                .push((id, [80.0, 320.0 + 180.0 * inputs.len() as f64]));
            graph.nodes.push(GraphNode::Input { id, input });
            inputs.insert(key, pair);
            pair
        };
        graph.edges.push(GraphEdge {
            from: id,
            from_port: port.into(),
            to: target,
            to_port: edge.to_port.clone(),
        });
    }
    for edge in &source.edges {
        if let Some(&from) = ids.get(&edge.from) {
            if !ids.contains_key(&edge.to) {
                exits.insert((from, edge.from_port.clone()));
            }
        }
    }
    if exits.is_empty() {
        for node in &graph.nodes {
            if !graph
                .edges
                .iter()
                .any(|w| w.from == node.id() && w.from_port == "output")
                && ports_of(&graph, node, Some(doc))
                    .1
                    .iter()
                    .any(|p| p.id == "output" && p.ty == PortType::Image)
            {
                exits.insert((node.id(), "output".to_owned()));
            }
        }
    }
    if exits.len() != 1 {
        return Err(BridgeError::InvalidEffect);
    }
    let (from, from_port) = exits.into_iter().next().ok_or(BridgeError::InvalidEffect)?;
    let to = Uuid::now_v7();
    let x = graph
        .layout
        .iter()
        .map(|(_, pos)| pos[0])
        .fold(380.0, f64::max);
    graph.layout.push((to, [x + 320.0, 320.0]));
    graph.nodes.push(GraphNode::Output { id: to });
    graph.edges.push(GraphEdge {
        from,
        from_port,
        to,
        to_port: "input".into(),
    });
    graph
        .validate(Some(doc))
        .map_err(|_| BridgeError::InvalidEffect)?;
    Ok(graph)
}

pub(crate) fn stack_selection(
    doc: &Document,
    layer: &Layer,
    members: &[NodeRef],
    preview: Option<Uuid>,
    name: &str,
) -> Result<CompGraph> {
    let source = &layer.graph;
    let mut graph = CompGraph::new_with_output();
    let output = graph.output_id().ok_or(BridgeError::InvalidComp)?;
    let input = Uuid::now_v7();
    graph.nodes.push(GraphNode::Input {
        id: input,
        input: GraphInput {
            id: "picture".into(),
            label: "Picture".into(),
            kind: InputKind::Picture,
            default: [0.0; 4],
            min: 0.0,
            max: 1.0,
            unit: Unit::Raw,
            preview,
        },
    });
    let id = |node| match node {
        NodeRef::Driver(id) | NodeRef::Effect(id) => id,
        NodeRef::Source => input,
        NodeRef::Out => output,
    };
    let mut last = input;
    let mut selected = Vec::new();
    for (node, fx) in layer
        .effects
        .iter()
        .map(|f| (NodeRef::Effect(f.id), f))
        .chain(source.nodes.iter().map(|f| (NodeRef::Driver(f.id), f)))
    {
        if !members.contains(&node) {
            continue;
        }
        if lumit_core::sequence::effect_stack::is_intrinsic(fx)
            || !lumit_core::comp_graph::offered_in_graph(&fx.effect.match_name)
        {
            return Err(BridgeError::InvalidEffect);
        }
        if matches!(node, NodeRef::Effect(_)) {
            graph.edges.push(GraphEdge {
                from: last,
                from_port: "output".into(),
                to: fx.id,
                to_port: "input".into(),
            });
            last = fx.id;
        }
        graph.nodes.push(GraphNode::Fx(fx.clone()));
        graph.looks.set_colour(fx.id, source.looks.colour(node));
        graph
            .looks
            .set_collapsed(fx.id, source.looks.is_collapsed(node));
        selected.push(fx.id);
    }
    if last == input {
        return Err(BridgeError::InvalidEffect);
    }
    graph.edges.push(GraphEdge {
        from: last,
        from_port: "output".into(),
        to: output,
        to_port: "input".into(),
    });
    graph.layout = source.layout.iter().map(|(n, p)| (id(*n), *p)).collect();
    graph.widths = source.widths.iter().map(|(n, w)| (id(*n), *w)).collect();
    graph.exposed = source.exposed.iter().copied().map(id).collect();
    graph.ties.clone_from(&source.ties);
    graph.groups = source
        .groups
        .iter()
        .map(|g| lumit_core::comp_graph::GraphGroup {
            name: g.name.clone(),
            colour: g.colour,
            members: g.members.iter().copied().map(id).collect(),
        })
        .collect();
    for edge in &source.edges {
        let (from, from_port) = match &edge.from {
            OutputRef::Driver { node, port } => (*node, port.clone()),
            OutputRef::EffectData { effect, port } => (*effect, port.clone()),
            OutputRef::EffectOutput { effect } => (*effect, "output".into()),
            OutputRef::SourceMatte => (input, "output".into()),
            OutputRef::EffectKey { effect } => (*effect, "key".into()),
        };
        let (to, to_port) = match &edge.to {
            InputRef::Param { node, port } => (id(*node), port.clone()),
            InputRef::Matte { effect } => (*effect, "matte".into()),
        };
        if selected.contains(&to) {
            if graph.node(from).is_none() {
                let external = layer
                    .effects
                    .iter()
                    .chain(&source.nodes)
                    .find(|f| f.id == from)
                    .ok_or(BridgeError::InvalidEffect)?;
                graph.nodes.push(GraphNode::Fx(external.clone()));
            }
            graph.edges.push(GraphEdge {
                from,
                from_port,
                to,
                to_port,
            });
        }
    }
    selection(doc, &graph, &selected, name)
}

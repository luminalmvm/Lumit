use super::{Document, Op, ProjectItem, Uuid};
use crate::comp_graph::GraphNode;
use crate::edits::layers::let_go as let_go_of_layers;
use crate::fx::effects::template::{let_go, pictures};
use crate::model::{dependencies as dep, layer_names_item, EffectInstance, LayerKind};
use std::collections::BTreeSet;

pub(super) fn plan(doc: &Document, item: Uuid) -> Option<Vec<Op>> {
    doc.item(item)?;
    let mut gone = vec![item];
    let mut next = 0;
    while next < gone.len() {
        if let Some(folder) = doc.folder(gone[next]) {
            for child in &folder.children {
                if doc.item(*child).is_some() && !gone.contains(child) {
                    gone.push(*child);
                }
            }
        }
        next += 1;
    }
    let applies = |e: &EffectInstance| dep::applied(e).is_some_and(|(id, _)| gone.contains(&id));
    let kept_effects = |effects: &[EffectInstance]| -> Option<Vec<EffectInstance>> {
        effects
            .iter()
            .any(&applies)
            .then(|| effects.iter().filter(|e| !applies(e)).cloned().collect())
    };

    let missing_input = |e: &EffectInstance| pictures(e).any(|(_, id)| gone.contains(&id));
    let mut ops = Vec::new();
    for comp in doc.items.iter().filter_map(|i| match i {
        ProjectItem::Composition(c) if !gone.contains(&c.id) => Some(c),
        _ => None,
    }) {
        let mut emptied = BTreeSet::new();
        for layer in &comp.layers {
            let removed = if let LayerKind::Sequence { clips } = &layer.kind {
                if !clips
                    .iter()
                    .flat_map(dep::clip)
                    .any(|(id, _)| gone.contains(&id))
                    && !clips
                        .iter()
                        .any(|clip| clip.inputs.as_ref().is_some_and(&missing_input))
                {
                    false
                } else {
                    let kept: Vec<_> = clips
                        .iter()
                        .filter(|c| !gone.contains(&c.source.id()))
                        .map(|old| {
                            let mut c = old.clone();
                            if dep::clip(old).any(|(id, _)| gone.contains(&id)) {
                                c.takes.retain(|t| !gone.contains(&t.source.id()));
                                if c.adjustment_coverage.is_some_and(|id| gone.contains(&id)) {
                                    c.adjustment_coverage = None;
                                }
                                c.effects.retain(|e| !applies(e));
                                if c.transition.as_ref().is_some_and(&applies) {
                                    c.transition = None;
                                }
                                if c.inputs.as_ref().is_some_and(&applies) {
                                    c.inputs = None;
                                }
                            }
                            if c.inputs.as_ref().is_some_and(&missing_input) {
                                if let Some(inputs) = &mut c.inputs {
                                    let_go(inputs, &gone);
                                }
                            }
                            c
                        })
                        .collect();
                    let empty = kept.is_empty();
                    if !empty {
                        if let Some(edit) = super::sequence::Splice::between(clips, kept) {
                            ops.push(Op::SpliceSequence {
                                comp: comp.id,
                                layer: layer.id,
                                edit,
                            });
                        }
                    }
                    empty
                }
            } else {
                gone.iter().any(|id| layer_names_item(layer, *id))
            };
            if removed {
                emptied.insert(layer.id);
                ops.push(Op::RemoveLayer {
                    comp: comp.id,
                    layer: layer.id,
                });
                continue;
            }
            if let Some(nodes) = kept_effects(&layer.graph.nodes) {
                let mut graph = layer.graph.clone();
                graph.nodes = nodes;
                graph.prune_to(&layer.effects);
                ops.push(Op::SetLayerGraph {
                    comp: comp.id,
                    layer: layer.id,
                    graph: Box::new(graph),
                });
            }
            if layer.graph_inputs.as_ref().is_some_and(&applies) {
                ops.push(Op::SetLayerGraphInputs {
                    comp: comp.id,
                    layer: layer.id,
                    inputs: None,
                });
            } else if let Some(e) = layer.graph_inputs.as_ref().filter(|e| missing_input(e)) {
                let mut inputs = e.clone();
                let_go(&mut inputs, &gone);
                ops.push(Op::SetLayerGraphInputs {
                    comp: comp.id,
                    layer: layer.id,
                    inputs: Some(Box::new(inputs)),
                });
            }
            if let Some(styles) = kept_effects(&layer.styles) {
                ops.push(Op::SetLayerStyles {
                    comp: comp.id,
                    layer: layer.id,
                    styles,
                });
            }
            if let Some(effects) = kept_effects(&layer.effects) {
                ops.push(Op::SetLayerEffects {
                    comp: comp.id,
                    layer: layer.id,
                    effects,
                });
            }
        }
        ops.extend(let_go_of_layers(comp, &emptied));
        for group in &comp.groups {
            if let Some(effects) = kept_effects(&group.effects) {
                ops.push(Op::SetGroupEffects {
                    comp: comp.id,
                    group: group.id,
                    effects,
                });
            }
        }
        if let Some(graph) = comp
            .graph
            .as_ref()
            .filter(|g| dep::graph(g).any(|(id, _)| gone.contains(&id)))
        {
            let doomed: Vec<Uuid> = graph
                .nodes
                .iter()
                .filter(|n| match n {
                    GraphNode::Read { item, .. } => gone.contains(item),
                    GraphNode::Fx(inst) => applies(inst),
                    _ => false,
                })
                .map(GraphNode::id)
                .collect();
            let mut graph = graph.clone();
            for node in &mut graph.nodes {
                if let GraphNode::Input { input, .. } = node {
                    if input.preview.is_some_and(|id| gone.contains(&id)) {
                        input.preview = None;
                    }
                }
            }
            if !doomed.is_empty() {
                graph.nodes.retain(|n| !doomed.contains(&n.id()));
                graph
                    .edges
                    .retain(|e| !doomed.contains(&e.from) && !doomed.contains(&e.to));
                graph.widths.retain(|(id, _)| !doomed.contains(id));
                graph.looks.retain(|id| !doomed.contains(&id));
                graph.layout.retain(|(id, _)| !doomed.contains(id));
                graph.exposed.retain(|id| !doomed.contains(id));
                for wash in &mut graph.groups {
                    wash.members.retain(|id| !doomed.contains(id));
                }
                graph.groups.retain(|g| !g.members.is_empty());
                let ends: Vec<_> = graph
                    .edges
                    .iter()
                    .map(|edge| (edge.to, edge.to_port.as_str()))
                    .collect();
                graph.ties = crate::wire_tie::WireTie::saved(&graph.ties, &ends, [0.0, 0.0]);
            }
            ops.push(Op::SetCompGraph {
                comp: comp.id,
                graph: Box::new(graph),
            });
        }
    }
    ops.extend(gone.into_iter().map(|id| Op::RemoveItem { id }));
    Some(ops)
}

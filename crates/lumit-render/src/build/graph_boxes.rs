use lumit_core::comp_graph::GraphNode;
use lumit_core::model::{Composition, Document, EffectInstance};
use uuid::Uuid;

pub(crate) fn applied_boxes(
    doc: &Document,
    effects: &[EffectInstance],
    seen: &mut Vec<Uuid>,
    out: &mut Vec<(Uuid, f64)>,
) {
    for e in effects.iter().filter(|e| e.enabled) {
        if let Some(named) =
            lumit_core::fx::effects::node_graph::comp_of(e).and_then(|id| doc.comp(id))
        {
            comp_boxes(doc, named, seen, out);
        }
    }
}

pub(crate) fn comp_boxes(
    doc: &Document,
    comp: &Composition,
    seen: &mut Vec<Uuid>,
    out: &mut Vec<(Uuid, f64)>,
) {
    let Some(graph) = comp.graph.as_ref().filter(|_| !seen.contains(&comp.id)) else {
        return;
    };
    seen.push(comp.id);
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    for node in &graph.nodes {
        out.push((node.id(), dt));
        let read = match node {
            GraphNode::Fx(inst) => {
                applied_boxes(doc, std::slice::from_ref(inst), seen, out);
                None
            }
            GraphNode::Read { item, .. } => Some(*item),
            GraphNode::Input { input, .. } => input.preview,
            GraphNode::Output { .. } => None,
        };
        if let Some(inner) = read.and_then(|item| doc.comp(item)) {
            comp_boxes(doc, inner, seen, out);
        }
    }
}

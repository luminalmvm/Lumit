use lumit_core::comp_graph::GraphNode;
use lumit_core::model::{Composition, Document, EffectInstance, Layer};
use uuid::Uuid;

pub(super) fn frame_time(doc: &Document, comp: &Composition, host: Option<&Layer>, lt: f64) -> f64 {
    let Some(host) = host else {
        return lt;
    };
    let whole = doc.comp(comp.id).unwrap_or(comp);
    let whole = whole.layers.iter().find(|l| l.id == host.id);
    let worn = whole.and_then(|l| super::groups::worn_at(doc, l, lt));
    lumit_core::fx::temporal::effect_time_on(worn.as_ref().or(whole).unwrap_or(host), lt)
}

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
    let mut next: Vec<&Composition> = Vec::new();
    let mut now = Some(comp);
    while let Some(comp) = now {
        if let Some(graph) = comp.graph.as_ref().filter(|_| !seen.contains(&comp.id)) {
            seen.push(comp.id);
            let dt = comp.frame_seconds();
            for node in &graph.nodes {
                out.push((node.id(), dt));
                let read = match node {
                    GraphNode::Fx(inst) if inst.enabled => {
                        lumit_core::fx::effects::node_graph::comp_of(inst)
                    }
                    GraphNode::Read { item, .. } => Some(*item),
                    GraphNode::Input { input, .. } => input.preview,
                    GraphNode::Fx(_) | GraphNode::Output { .. } => None,
                };
                next.extend(read.and_then(|item| doc.comp(item)));
            }
        }
        now = next.pop();
    }
}

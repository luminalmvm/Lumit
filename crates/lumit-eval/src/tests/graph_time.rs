use super::*;
use lumit_core::comp_graph::{CompGraph, GraphInput, GraphNode, InputKind};
use lumit_core::model::{EffectInstance, EffectValue};

fn boxed(name: &str, set: &[(&str, f64)]) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate(name).unwrap();
    for (id, v) in set {
        let p = e.params.iter_mut().find(|p| p.id == *id).unwrap();
        p.value = EffectValue::Float(Property::fixed(*v));
    }
    e
}

fn chain(first: GraphNode, inst: EffectInstance) -> CompGraph {
    let mut graph = CompGraph::new_with_output();
    let out = graph.output_id().unwrap();
    graph.edges = vec![
        wire(first.id(), "output", inst.id, "input"),
        wire(inst.id, "output", out, "input"),
    ];
    graph.nodes.extend([first, GraphNode::Fx(inst)]);
    graph
}

fn apply(doc: &mut Document, inst: EffectInstance) -> EffectInstance {
    let picture = GraphNode::Input {
        id: Uuid::now_v7(),
        input: GraphInput {
            id: "src".into(),
            label: "Source".into(),
            kind: InputKind::Picture,
            default: [0.0; 4],
            min: 0.0,
            max: 1.0,
            unit: lumit_core::fx::params::Unit::Raw,
            preview: None,
        },
    };
    let mut comp = comp_with(Vec::new());
    let graph = chain(picture, inst);
    let mut host = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut host, comp.id, &graph);
    comp.graph = Some(graph);
    doc.items.push(ProjectItem::Composition(comp.into()));
    host
}

fn bump(doc: &mut Document, inner: Uuid, at: f64, height: f64) {
    let points = [(at - 0.05, 0.0), (at, height), (at + 0.05, 0.0)];
    doc.comp_mut(inner).unwrap().layers[0].transform.position_x = linear_retime(&points);
}

#[test]
fn a_change_upstream_renames_the_frames_a_time_box_reads() {
    let named = |doc: &Document, comp: Uuid| {
        let comp = doc.comp(comp).unwrap();
        key(doc, comp, 1.0)
    };
    let (before, after, far) = (0.95, 1.05, 3.0);
    for (name, set, reads) in [
        ("blur", &[][..], None),
        ("echo", &[], Some(before)),
        ("datamosh", &[], Some(before)),
        ("motion_blur", &[], Some(after)),
        ("time_offset", &[("offset", -0.05)], Some(before)),
        ("posterize_time", &[("rate", 5.2)], Some(before)),
        (
            "accumulation_mb",
            &[("shutter_angle", 720.0), ("shutter_phase", -360.0)],
            Some(before),
        ),
    ] {
        for place in ["layer", "graph in a graph", "adjustment", "graph comp"] {
            let mut doc = Document::new();
            let inner = comp_with(vec![text_layer("m", 0.0, 10.0, 0.0)]);
            let inner_id = inner.id;
            doc.items.push(ProjectItem::Composition(inner.into()));
            let inst = boxed(name, set);
            let clip = precomp_layer(inner_id);
            let comp = match place {
                "graph comp" => {
                    let mut comp = comp_with(Vec::new());
                    let read = GraphNode::Read {
                        id: Uuid::now_v7(),
                        item: inner_id,
                        custom_name: None,
                    };
                    comp.graph = Some(chain(read, inst));
                    comp
                }
                _ => {
                    let mut inst = apply(&mut doc, inst);
                    if place == "graph in a graph" {
                        inst = apply(&mut doc, inst);
                    }
                    let mut layers = vec![clip];
                    if place == "adjustment" {
                        let mut over = text_layer("", 0.0, 10.0, 0.0);
                        over.kind = LayerKind::Adjustment;
                        layers.insert(0, over);
                    }
                    layers[0].effects = vec![inst];
                    comp_with(layers)
                }
            };
            let comp_id = comp.id;
            doc.items.push(ProjectItem::Composition(comp.into()));
            for at in [before, after, far] {
                bump(&mut doc, inner_id, at, 10.0);
                let first = named(&doc, comp_id);
                bump(&mut doc, inner_id, at, 20.0);
                let renamed = first != named(&doc, comp_id);
                if at == far || reads.is_none() {
                    assert!(!renamed, "{name} on a {place} reads nothing at {at}");
                } else if reads == Some(at) {
                    assert!(renamed, "{name} on a {place} reads {at}");
                }
            }
        }
    }
}

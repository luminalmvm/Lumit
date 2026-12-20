use super::*;

pub(super) fn graph_composition(
    w: u32,
    h: u32,
    graph: lumit_core::comp_graph::CompGraph,
) -> Composition {
    Composition {
        graph: Some(graph),
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: Uuid::now_v7(),
        name: "Graph".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: Vec::new(),
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    }
}

pub(super) fn graph_wire(
    from: Uuid,
    from_port: &str,
    to: Uuid,
    to_port: &str,
) -> lumit_core::comp_graph::GraphEdge {
    lumit_core::comp_graph::GraphEdge {
        from,
        from_port: from_port.to_owned(),
        to,
        to_port: to_port.to_owned(),
    }
}

pub(super) fn push_read_graph(doc: &mut Document, w: u32, h: u32, colour: LinearColour) -> Uuid {
    use lumit_core::comp_graph::{CompGraph, GraphNode};
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "Graph plate".into(),
        colour,
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let mut fx = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    for p in &mut fx.params {
        if p.id == "stops" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(1.0));
        }
    }
    let (fx_id, read, out) = (fx.id, Uuid::now_v7(), Uuid::now_v7());
    let comp = graph_composition(
        w,
        h,
        CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                GraphNode::Read {
                    id: read,
                    item: solid,
                    custom_name: None,
                },
                GraphNode::Fx(fx),
                GraphNode::Output { id: out },
            ],
            edges: vec![
                graph_wire(read, "output", fx_id, "input"),
                graph_wire(fx_id, "output", out, "input"),
            ],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        },
    );
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    id
}

pub(super) fn push_valued_graph(
    doc: &mut Document,
    w: u32,
    h: u32,
    colour: LinearColour,
) -> (Uuid, lumit_core::model::EffectInstance) {
    use lumit_core::comp_graph::{CompGraph, GraphInput, GraphNode, InputKind};
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "Graph plate".into(),
        colour,
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let fx = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    let (fx_id, read, amount, out) = (fx.id, Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    let comp = graph_composition(
        w,
        h,
        CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                GraphNode::Read {
                    id: read,
                    item: solid,
                    custom_name: None,
                },
                GraphNode::Input {
                    id: amount,
                    input: GraphInput {
                        id: "amount".into(),
                        label: "Amount".into(),
                        kind: InputKind::Number,
                        default: [0.0; 4],
                        min: -8.0,
                        max: 8.0,
                        unit: lumit_core::fx::params::Unit::Raw,
                        preview: None,
                    },
                },
                GraphNode::Fx(fx),
                GraphNode::Output { id: out },
            ],
            edges: vec![
                graph_wire(read, "output", fx_id, "input"),
                graph_wire(amount, "value", fx_id, "stops"),
                graph_wire(fx_id, "output", out, "input"),
            ],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        },
    );
    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    if let Some(graph) = comp.graph.as_ref() {
        lumit_core::fx::effects::node_graph::bind(&mut inst, comp.id, graph);
    }
    inst.params.push(lumit_core::model::EffectParam::new(
        "amount",
        lumit_core::model::EffectValue::Float(Property::fixed(1.5)),
    ));
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    (id, inst)
}

pub(super) fn push_preset_graph(
    doc: &mut Document,
    w: u32,
    h: u32,
) -> lumit_core::model::EffectInstance {
    use lumit_core::comp_graph::{CompGraph, GraphInput, GraphNode, InputKind};
    let mut fx = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    for p in &mut fx.params {
        if p.id == "stops" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(1.5));
        }
    }
    let (fx_id, src, out) = (fx.id, Uuid::now_v7(), Uuid::now_v7());
    let comp = graph_composition(
        w,
        h,
        CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                GraphNode::Input {
                    id: src,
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
                },
                GraphNode::Fx(fx),
                GraphNode::Output { id: out },
            ],
            edges: vec![
                graph_wire(src, "output", fx_id, "input"),
                graph_wire(fx_id, "output", out, "input"),
            ],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        },
    );
    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    if let Some(graph) = comp.graph.as_ref() {
        lumit_core::fx::effects::node_graph::bind(&mut inst, comp.id, graph);
    }
    doc.items.push(ProjectItem::Composition(comp.into()));
    inst
}

pub(super) fn particle_field(
    w: u32,
    h: u32,
    rate: f64,
    size: f64,
    cap: f64,
) -> lumit_core::model::EffectInstance {
    use lumit_core::model::EffectValue;
    let mut fx = lumit_core::fx::builtins::instantiate("particulate").unwrap();
    for p in &mut fx.params {
        let v = match p.id.as_str() {
            "emitter_position_x" => f64::from(w) * 0.5,
            "emitter_position_y" => f64::from(h) * 0.5,
            "particle_size" => size,
            "physical_rate" => rate,
            "particle_life" => 2.0,
            "particle_speed" => 60.0,
            "motion_gravity" | "turbulence" => 0.0,
            "physical_max_particles" => cap,
            "seed" => {
                p.value = EffectValue::Seed(37);
                continue;
            }
            _ => continue,
        };
        p.value = EffectValue::Float(Property::fixed(v));
    }
    fx
}

pub(super) fn points_driven_exposure(
    w: u32,
    h: u32,
) -> (
    Vec<lumit_core::model::EffectInstance>,
    lumit_core::graph::LayerGraph,
) {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};

    let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: f64| {
        for p in &mut inst.params {
            if p.id == id {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
                return;
            }
        }
        panic!("no parameter {id}");
    };

    let (cx, cy) = (f64::from(w) * 0.5, f64::from(h) * 0.5);
    let mut producer = lumit_core::fx::builtins::instantiate("grid").unwrap();
    for (id, v) in [
        ("position_x", cx),
        ("position_y", cy),
        ("columns", 1.0),
        ("rows", 1.0),
        ("planes", 1.0),
        ("mix", 0.0),
    ] {
        set(&mut producer, id, v);
    }
    let mut lift = lumit_core::fx::builtins::instantiate("exposure").unwrap();
    set(&mut lift, "stops", 0.0);
    let lift_id = lift.id;
    let producer_id = producer.id;

    let mut sampler = lumit_core::fx::builtins::instantiate("points_sample").unwrap();
    set(&mut sampler, "position_x", cx + 5.0);
    set(&mut sampler, "position_y", cy);
    let sampler_id = sampler.id;

    let graph = LayerGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        out_unwired: false,
        groups: Vec::new(),
        nodes: vec![sampler],
        edges: vec![
            Edge {
                from: OutputRef::EffectData {
                    effect: producer_id,
                    port: "points".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Driver(sampler_id),
                    port: "points".into(),
                },
            },
            Edge {
                from: OutputRef::Driver {
                    node: sampler_id,
                    port: "nearest_distance".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Effect(lift_id),
                    port: "stops".into(),
                },
            },
        ],
        layout: Vec::new(),
        exposed: Vec::new(),
    };
    (vec![producer, lift], graph)
}

/// A layer stamped at every point of a lattice: the effects and the wire.
/// Grid rather than Particulate on purpose — a lattice has no clock
/// in it, so what the test below compares is the *wire* and nothing else.
pub(super) fn cloned_lattice(
    w: u32,
    h: u32,
    source: Uuid,
) -> (
    Vec<lumit_core::model::EffectInstance>,
    lumit_core::graph::LayerGraph,
) {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    let set = |inst: &mut lumit_core::model::EffectInstance, id: &str, v: f64| {
        for p in &mut inst.params {
            if p.id == id {
                p.value = lumit_core::model::EffectValue::Float(Property::fixed(v));
                return;
            }
        }
        panic!("no parameter {id}");
    };

    let mut producer = lumit_core::fx::builtins::instantiate("grid").unwrap();
    for (id, v) in [
        ("position_x", f64::from(w) * 0.5),
        ("position_y", f64::from(h) * 0.5),
        ("spacing_x", 6.0),
        ("spacing_y", 5.0),
        ("size", 4.0),
    ] {
        set(&mut producer, id, v);
    }
    for (id, v) in [("columns", 4.0), ("rows", 3.0), ("planes", 1.0)] {
        set(&mut producer, id, v);
    }
    set(&mut producer, "mix", 0.0);
    let producer_id = producer.id;

    let mut consumer = lumit_core::fx::builtins::instantiate("clone_to_points").unwrap();
    for p in &mut consumer.params {
        if p.id == "clone_layer" {
            p.value = lumit_core::model::EffectValue::Layer(Some(source));
        }
    }
    set(&mut consumer, "scale", 100.0);
    let consumer_id = consumer.id;

    let graph = LayerGraph {
        out_unwired: false,
        edges: vec![Edge {
            from: OutputRef::EffectData {
                effect: producer_id,
                port: "points".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(consumer_id),
                port: "points".into(),
            },
        }],
        ..LayerGraph::default()
    };
    (vec![producer, consumer], graph)
}

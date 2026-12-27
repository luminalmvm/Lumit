use super::*;

#[test]
fn a_node_graph_plans_the_footage_its_boxes_read() {
    use lumit_core::anim::Property;
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
    use lumit_core::model::{
        Composition, Document, EffectParam, EffectValue, FootageItem, Layer, LayerKind,
        LinearColour, MediaRef, Switches, TransformGroup,
    };
    use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
    use std::collections::HashMap;

    let layer = |kind: LayerKind| Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "l".into(),
        kind,
        in_point: CompTime(Rational::ZERO),
        out_point: CompTime(Rational::new(10, 1).unwrap()),
        start_offset: CompTime(Rational::ZERO),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: Property::zero(),
        pan: Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: lumit_core::retime::Interpolation::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: lumit_core::model::BlendMode::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    };
    let comp_of = |layers: Vec<Layer>, graph: Option<CompGraph>| Composition {
        graph,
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
        name: "c".into(),
        width: 64,
        height: 64,
        frame_rate: FrameRate::new(60, 1).unwrap(),
        duration: Duration(Rational::new(10, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    let wire = |from: Uuid, from_port: &str, to: Uuid, to_port: &str| GraphEdge {
        from,
        from_port: from_port.to_owned(),
        to,
        to_port: to_port.to_owned(),
    };

    let mut doc = Document::new();
    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "f".into(),
        media: MediaRef {
            relative_path: "f.mp4".into(),
            absolute_path: "/f.mp4".into(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let probes: HashMap<Uuid, crate::source::SourceProbe> = [(
        item,
        crate::source::SourceProbe::Video {
            fps: 60.0,
            width: 64,
            height: 64,
            frames: 600,
            audio: false,
        },
    )]
    .into_iter()
    .collect();

    let (read, out) = (Uuid::now_v7(), Uuid::now_v7());
    let graph = comp_of(
        Vec::new(),
        Some(CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                GraphNode::Read {
                    id: read,
                    item,
                    custom_name: None,
                },
                GraphNode::Output { id: out },
            ],
            edges: vec![wire(read, "output", out, "input")],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        }),
    );
    let graph_id = graph.id;
    doc.items
        .push(ProjectItem::Composition(graph.clone().into()));
    let jobs = plan_comp_frame(&doc, &graph, 0.0, Quality::default(), &probes);
    assert_eq!(jobs.len(), 1, "a Read of footage plans one job");
    assert_eq!(
        jobs[0].layer, read,
        "and it is keyed by the box's own id, which is what the builder looks up by"
    );
    assert_eq!(jobs[0].item, item);

    let inner_layer = layer(LayerKind::Footage { item });
    let inner_id = inner_layer.id;
    let inner = comp_of(vec![inner_layer], None);
    let inner_comp_id = inner.id;
    doc.items.push(ProjectItem::Composition(inner.into()));
    let (read_comp, out2) = (Uuid::now_v7(), Uuid::now_v7());
    let reader = comp_of(
        Vec::new(),
        Some(CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![
                GraphNode::Read {
                    id: read_comp,
                    item: inner_comp_id,
                    custom_name: None,
                },
                GraphNode::Output { id: out2 },
            ],
            edges: vec![wire(read_comp, "output", out2, "input")],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        }),
    );
    let jobs = plan_comp_frame(&doc, &reader, 0.0, Quality::default(), &probes);
    assert_eq!(jobs.len(), 1, "a Read of a comp plans that comp's decodes");
    assert_eq!(
        jobs[0].layer, inner_id,
        "keyed by the nested comp's own layer, not by the box"
    );

    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").expect("the effect exists");
    lumit_core::fx::effects::node_graph::bind(
        &mut inst,
        graph_id,
        graph.graph.as_ref().expect("a node graph"),
    );
    let mut hidden = layer(LayerKind::Footage { item });
    hidden.switches.visible = false;
    inst.params.push(EffectParam::new(
        "plate",
        EffectValue::Layer(Some(hidden.id)),
    ));
    let mut host = layer(LayerKind::Null);
    let host_id = host.id;
    host.effects = vec![inst];
    let parent = comp_of(vec![host, hidden], None);
    let jobs = plan_comp_frame(&doc, &parent, 0.0, Quality::default(), &probes);
    assert!(
        jobs.iter().any(|j| j.layer == read),
        "the graph the effect applies must plan its own Read"
    );
    assert!(
        jobs.iter().any(|j| j.layer != read && j.layer != host_id),
        "and the layer a further picture row names is planned as any layer input is"
    );
    assert_eq!(jobs.len(), 2, "those two, and nothing else");

    let mut shot = lumit_core::sequence::Clip::new(
        lumit_core::sequence::ClipSource::Footage(item),
        Rational::ZERO,
        Rational::ONE,
        Rational::ZERO,
        Rational::ONE,
    );
    let mut targeted = parent.clone();
    let mut following = shot.clone();
    following.id = Uuid::now_v7();
    following.place_start = Rational::ONE;
    targeted.layers[1].kind = LayerKind::Sequence {
        clips: vec![shot.clone(), following].into(),
    };
    let params = &mut targeted.layers[0].effects[0].params;
    for param in params.iter_mut().filter(|p| p.id == "plate") {
        param.value = EffectValue::Layer(Some(shot.id));
    }
    let reads_plate = |time| {
        plan_comp_frame(&doc, &targeted, time, Quality::default(), &probes)
            .iter()
            .any(|j| j.layer == targeted.layers[1].id)
    };
    assert!(reads_plate(0.5));
    assert!(!reads_plate(1.5));

    shot.effects = parent.layers[0].effects.clone();
    let mut matte = layer(LayerKind::Sequence {
        clips: vec![shot].into(),
    });
    matte.switches.visible = false;
    let mut consumer = layer(LayerKind::Null);
    consumer.matte = Some(lumit_core::model::MatteRef {
        layer: matte.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    let matted = comp_of(vec![parent.layers[1].clone(), matte, consumer], None);
    let jobs = plan_comp_frame(&doc, &matted, 0.0, Quality::default(), &probes);
    assert!(
        jobs.iter().any(|j| j.layer == read),
        "a hidden clip's graph still draws into a matte"
    );
    assert!(
        jobs.iter().any(|j| j.layer == matted.layers[0].id),
        "the clip's effect reads a third layer"
    );
    assert!(plan_comp_frame(&doc, &matted, 1.5, Quality::default(), &probes).is_empty());

    let mut nested_box =
        lumit_core::fx::builtins::instantiate("node_graph").expect("the effect exists");
    lumit_core::fx::effects::node_graph::bind(
        &mut nested_box,
        graph_id,
        graph.graph.as_ref().expect("a node graph"),
    );
    let out3 = Uuid::now_v7();
    let box_id = nested_box.id;
    let outer = comp_of(
        Vec::new(),
        Some(CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes: vec![GraphNode::Fx(nested_box), GraphNode::Output { id: out3 }],
            edges: vec![wire(box_id, "output", out3, "input")],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        }),
    );
    let jobs = plan_comp_frame(&doc, &outer, 0.0, Quality::default(), &probes);
    assert_eq!(jobs.len(), 1, "a nested graph plans the inner Read");
    assert_eq!(
        jobs[0].layer, read,
        "keyed by the inner Read's own id, which is what the lowering looks up by"
    );

    let mut header =
        lumit_core::fx::builtins::instantiate("node_graph").expect("the effect exists");
    lumit_core::fx::effects::node_graph::bind(
        &mut header,
        graph_id,
        graph.graph.as_ref().expect("a node graph"),
    );
    let member = layer(LayerKind::Null);
    let member_id = member.id;
    let mut grouped = comp_of(vec![member], None);
    grouped.groups = vec![lumit_core::group::LayerGroup {
        position: None,
        pass_through: false,
        retime: None,
        id: Uuid::now_v7(),
        name: "band".into(),
        label: 0,
        members: vec![member_id],
        effects: vec![header],
    }];
    let jobs = plan_comp_frame(&doc, &grouped, 0.0, Quality::default(), &probes);
    assert_eq!(jobs.len(), 1, "a graph on a header plans its own Read");
    assert_eq!(jobs[0].layer, read);

    let mut hidden = layer(LayerKind::Footage { item });
    hidden.switches.visible = false;
    let hidden_id = hidden.id;
    grouped.layers.push(hidden);
    grouped.groups[0].effects[0].params.push(EffectParam::new(
        "plate",
        EffectValue::Layer(Some(hidden_id)),
    ));
    let jobs = plan_comp_frame(&doc, &grouped, 0.0, Quality::default(), &probes);
    assert!(
        jobs.iter().any(|j| j.layer == hidden_id),
        "a hidden layer only a header reads is planned"
    );

    let switch_jobs = |driven: bool| {
        let (a, b, out) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let mut switch =
            lumit_core::fx::builtins::instantiate("switch").expect("the effect exists");
        if let Some(p) = switch.params.iter_mut().find(|p| p.id == "index") {
            p.value = EffectValue::Float(lumit_core::anim::Property::fixed(1.0));
        }
        let switch_id = switch.id;
        let reader = |id| GraphNode::Read {
            id,
            item,
            custom_name: None,
        };
        let mut nodes = vec![
            reader(a),
            reader(b),
            GraphNode::Fx(switch),
            GraphNode::Output { id: out },
        ];
        let mut edges = vec![
            wire(a, "output", switch_id, "in0"),
            wire(b, "output", switch_id, "in1"),
            wire(switch_id, "output", out, "input"),
        ];
        if driven {
            let wiggle =
                lumit_core::fx::builtins::instantiate("wiggle").expect("the driver exists");
            edges.push(wire(wiggle.id, "value", switch_id, "index"));
            nodes.push(GraphNode::Fx(wiggle));
        }
        let comp = comp_of(
            Vec::new(),
            Some(CompGraph {
                widths: Vec::new(),
                notes: Vec::new(),
                ties: Vec::new(),
                looks: Default::default(),
                nodes,
                edges,
                layout: Vec::new(),
                exposed: Vec::new(),
                groups: Vec::new(),
            }),
        );
        let jobs = plan_comp_frame(&doc, &comp, 0.0, Quality::default(), &probes);
        (a, b, jobs)
    };
    let (_, b, jobs) = switch_jobs(false);
    assert_eq!(jobs.len(), 1, "only the socket the Switch shows is fetched");
    assert_eq!(jobs[0].layer, b);
    let (_, _, jobs) = switch_jobs(true);
    assert_eq!(jobs.len(), 2, "a wired Index fetches every socket");
}

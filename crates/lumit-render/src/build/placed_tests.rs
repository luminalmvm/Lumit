//! One comp shown at two times in one frame draws two pictures, by every road
//! a comp is reached. The footage's pixels are coloured by their source frame,
//! so a draw says which frame it holds.

use std::collections::HashMap;
use std::sync::Arc;

use lumit_core::anim::Property;
use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
use lumit_core::model::{Composition, Document, Layer, LayerKind, ProjectItem};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{CompTime, Rational};
use uuid::Uuid;

use super::render_below_at_tests::{
    accumulation_adjustment, clip, comp_with, posterize_adjustment, previous_frame_effect,
    text_layer,
};
use crate::decode::{CompJob, CompLayerPixels};
use crate::draw::{CompLayerDraw, DrawSource};
use crate::graph_draw::GraphStep;
use crate::plan::{plan_comp_frame, Quality};

type Probes = HashMap<Uuid, crate::source::SourceProbe>;

fn flat(job: &CompJob, frame: usize) -> CompLayerPixels {
    CompLayerPixels {
        layer: job.layer,
        at: job.at,
        elsewhere: Vec::new(),
        width: 8,
        height: 8,
        source: crate::decode::source::DecodedSource::Host(
            [frame as u8, 0, 0, 255].repeat(64).into(),
        ),
        format: lumit_media::decode::PixelFormat::Srgb8,
        natural_w: 320,
        natural_h: 180,
        temporal: Vec::new(),
        flow_fields: Vec::new(),
        shutter: Vec::new(),
        source_key: frame as u128,
        source_frame: frame as i64,
        blend: None,
    }
}

fn decoded(job: &CompJob) -> CompLayerPixels {
    let mut lp = flat(job, job.source_frame);
    lp.shutter = job
        .shutter
        .iter()
        .map(|s| (s.offset, Some(Box::new(flat(job, s.source_frame)))))
        .collect();
    lp
}

fn built(
    doc: &Document,
    comp: &Composition,
    t: f64,
    probes: &Probes,
) -> (usize, Vec<CompLayerDraw>) {
    let jobs = plan_comp_frame(doc, comp, t, Quality::default(), probes);
    let layers = crate::placed::fold(jobs.iter().map(decoded).collect());
    let pixels: HashMap<Uuid, &CompLayerPixels> = layers.iter().map(|lp| (lp.layer, lp)).collect();
    let mut visited = vec![comp.id];
    let draws = super::build_comp_draws(&Arc::new(doc.clone()), comp, t, &pixels, &mut visited);
    (jobs.len(), draws)
}

fn shows(draw: &CompLayerDraw) -> u8 {
    match &draw.source {
        DrawSource::Pixels { rgba, .. } => rgba[0],
        DrawSource::Nested { draws, .. } => shows(draws.first().expect("the comp draws")),
        DrawSource::Graph(plan) => read_of(plan),
        _ => panic!("a draw of footage or a comp"),
    }
}

fn read_of(plan: &crate::graph_draw::GraphDraw) -> u8 {
    match plan.steps.first() {
        Some(GraphStep::Read(read)) => shows(read),
        _ => panic!("the graph reads footage"),
    }
}

fn frame(draw: &CompLayerDraw) -> u8 {
    match (draw.graph_fx.first(), &draw.source) {
        (Some(plan), _) => read_of(plan),
        (None, DrawSource::Nested { draws, .. }) => frame(draws.first().expect("a picture")),
        _ => shows(draw),
    }
}

fn of(draws: &[CompLayerDraw], layer: Uuid) -> &CompLayerDraw {
    draws.iter().find(|d| d.layer == layer).expect("drawn")
}

fn starting(layer: &mut Layer, start: i64) {
    layer.start_offset = CompTime(Rational::new(start, 1).unwrap());
}

fn placed(nested: Uuid, ahead: i64) -> Layer {
    let mut l = text_layer(0.0);
    l.kind = LayerKind::Precomp { comp: nested };
    starting(&mut l, -ahead);
    l
}

#[test]
fn a_nested_cut_starts_on_its_first_frame_after_a_fractional_offset() {
    let nested = comp_with(30, Vec::new());
    let frame = |n| nested.frame_rate.time_of_frame(n).unwrap().0;
    let clip = Clip::new(
        ClipSource::Comp(nested.id),
        frame(0),
        frame(99),
        frame(331),
        frame(99),
    );
    assert_eq!(
        clip.nested_time(&nested, frame(334).to_f64()),
        frame(3).to_f64()
    );
    let half = Rational::new(1, 60).unwrap();
    let before = frame(334).checked_sub(half).unwrap();
    let early = frame(3).checked_sub(half).unwrap();
    assert_eq!(clip.nested_time(&nested, before.to_f64()), early.to_f64());
}

#[test]
fn a_comp_shown_at_two_times_draws_each_from_its_own_frame() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let nested = comp_with(10, vec![footage]);
    let id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));

    let one = placed(id, 0);
    let (jobs, _) = built(&doc, &comp_with(10, vec![one]), 1.0, &probes);
    assert_eq!(jobs, 1, "one layer, one decode");
    let same = [placed(id, 2), placed(id, 2)];
    let (ids, comp) = ([same[0].id, same[1].id], comp_with(10, same.to_vec()));
    let (jobs, draws) = built(&doc, &comp, 1.0, &probes);
    assert_eq!(jobs, 1, "one time, one decode");
    assert_eq!(ids.map(|l| shows(of(&draws, l))), [30, 30]);

    let (a, b, mut c) = (placed(id, 0), placed(id, 2), placed(id, 0));
    c.retime = Some(Property::fixed(5.0));
    let ids = [a.id, b.id, c.id];
    for layers in [
        vec![a.clone(), b.clone(), c.clone()],
        vec![c.clone(), b.clone(), a.clone()],
    ] {
        let (jobs, draws) = built(&doc, &comp_with(10, layers), 1.0, &probes);
        assert_eq!(jobs, 3, "one decode for each picture");
        assert_eq!(ids.map(|l| shows(of(&draws, l))), [10, 30, 50]);
    }

    let at = |s| Rational::new(s, 1).unwrap();
    let mut seq = text_layer(0.0);
    seq.kind = LayerKind::Sequence {
        clips: vec![Clip::new(ClipSource::Comp(id), at(4), at(6), at(0), at(2))].into(),
    };
    let ids = [a.id, seq.id];
    let (_, draws) = built(&doc, &comp_with(10, vec![a.clone(), seq]), 1.0, &probes);
    assert_eq!(ids.map(|l| shows(of(&draws, l))), [10, 50]);

    let mut source = placed(id, 2);
    source.switches.visible = false;
    let mut matted = a.clone();
    matted.matte = Some(lumit_core::model::MatteRef {
        layer: source.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    });
    let (_, draws) = built(&doc, &comp_with(10, vec![matted, source]), 1.0, &probes);
    let d = of(&draws, a.id);
    let inner = d
        .matte
        .as_ref()
        .and_then(|m| m.nested.as_ref())
        .expect("a comp matte");
    assert_eq!((shows(d), shows(&inner.draws[0])), (10, 30));

    let post = posterize_adjustment(1.0);
    let post_id = post.id;
    let comp = comp_with(10, vec![post, a.clone(), b.clone()]);
    let (_, draws) = built(&doc, &comp, 1.5, &probes);
    let held = of(&draws, post_id).temporal_below.as_ref().expect("held");
    assert_eq!([a.id, b.id].map(|l| shows(of(&held.draws, l))), [10, 30]);

    let mut reader = b.clone();
    reader.effects = vec![previous_frame_effect()];
    let (_, draws) = built(&doc, &comp_with(10, vec![a.clone(), reader]), 1.0, &probes);
    let d = of(&draws, b.id);
    let neighbours: Vec<u8> = d.flow_below.iter().map(|n| shows(&n.1[0])).collect();
    assert_eq!((shows(d), neighbours), (30, vec![29, 31]));
    assert_eq!(shows(of(&draws, a.id)), 10);

    let (read, out) = (Uuid::now_v7(), Uuid::now_v7());
    let mut graph = comp_with(10, Vec::new());
    let wired = CompGraph {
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
        edges: vec![GraphEdge {
            from: read,
            from_port: "output".into(),
            to: out,
            to_port: "input".into(),
        }],
        layout: Vec::new(),
        widths: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    };
    graph.graph = Some(wired.clone());
    let graph_id = graph.id;
    doc.items.push(ProjectItem::Composition(graph.into()));
    let (g1, g2) = (placed(graph_id, 0), placed(graph_id, 2));
    let ids = [g1.id, g2.id];
    let (_, draws) = built(&doc, &comp_with(10, vec![g1, g2]), 1.0, &probes);
    assert_eq!(ids.map(|l| shows(of(&draws, l))), [10, 30]);

    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut inst, graph_id, &wired);
    let applying = |ahead: i64| {
        let mut l = text_layer(0.0);
        starting(&mut l, -ahead);
        l.effects = vec![inst.clone()];
        l
    };
    let (h1, h2) = (applying(0), applying(2));
    let hosts = [h1.clone(), h2.clone()];
    let (jobs, draws) = built(&doc, &comp_with(10, hosts.to_vec()), 1.0, &probes);
    assert_eq!(jobs, 2, "one decode for each host's time");
    for (host, frame) in [(h1, 10), (h2, 30)] {
        let draw = draws.iter().find(|d| d.layer == host.id);
        assert_eq!(draw.map(|d| read_of(&d.graph_fx[0])), Some(frame));
    }
}

fn matte_of(layer: Uuid) -> lumit_core::model::MatteRef {
    lumit_core::model::MatteRef {
        layer,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source: Default::default(),
    }
}

#[test]
fn a_held_picture_is_fetched_at_the_time_it_shows() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let nested = comp_with(10, vec![footage.clone()]);
    let id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    let middle = comp_with(10, vec![placed(id, 0)]);
    let middle_id = middle.id;
    doc.items.push(ProjectItem::Composition(middle.into()));
    let at = |s| Rational::new(s, 1).unwrap();
    let mut row = text_layer(0.0);
    row.kind = LayerKind::Sequence {
        clips: vec![Clip::new(
            ClipSource::Comp(middle_id),
            at(0),
            at(9),
            at(0),
            at(9),
        )]
        .into(),
    };
    let mut own = placed(middle_id, 0);
    own.effects = posterize_adjustment(1.0).effects;

    for (layers, frame) in [
        (vec![posterize_adjustment(1.0), placed(middle_id, 0)], 10),
        (vec![posterize_adjustment(1.0), row.clone()], 10),
        (vec![own], 10),
        (vec![placed(middle_id, 0)], 15),
        (vec![row], 15),
    ] {
        let comp = comp_with(10, layers);
        let jobs = plan_comp_frame(&doc, &comp, 1.5, Quality::default(), &probes);
        let frames: Vec<_> = jobs.iter().map(|j| j.source_frame).collect();
        assert_eq!(frames, vec![frame]);
    }

    let mut source = footage.clone();
    source.id = Uuid::now_v7();
    source.switches.visible = false;
    let mut matted = text_layer(0.0);
    matted.matte = Some(matte_of(source.id));
    let post = posterize_adjustment(1.0);
    let post_id = post.id;
    let comp = comp_with(10, vec![source, post.clone(), matted.clone()]);
    let (_, draws) = built(&doc, &comp, 1.5, &probes);
    let gate = |draws: &[CompLayerDraw]| {
        let matte = of(draws, matted.id).matte.as_ref().expect("a matte");
        matte.rgba[0]
    };
    let held = of(&draws, post_id).temporal_below.as_ref().expect("held");
    assert_eq!((gate(&draws), gate(&held.draws)), (15, 10));

    let out = Uuid::now_v7();
    let wired = CompGraph {
        nodes: vec![
            GraphNode::Read {
                id: Uuid::now_v7(),
                item,
                custom_name: None,
            },
            GraphNode::Output { id: out },
        ],
        ..CompGraph::new_with_output()
    };
    let wired = CompGraph {
        edges: vec![GraphEdge {
            from: wired.nodes[0].id(),
            from_port: "output".into(),
            to: out,
            to_port: "input".into(),
        }],
        ..wired
    };
    let mut graph = comp_with(10, Vec::new());
    graph.graph = Some(wired.clone());
    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut inst, graph.id, &wired);
    doc.items.push(ProjectItem::Composition(graph.into()));
    let mut host = text_layer(0.0);
    host.effects = vec![inst];
    let host_id = host.id;
    let comp = comp_with(10, vec![post, host]);
    let (_, draws) = built(&doc, &comp, 1.5, &probes);
    let held = of(&draws, post_id).temporal_below.as_ref().expect("held");
    assert_eq!(read_of(&of(&held.draws, host_id).graph_fx[0]), 10);
}

#[test]
fn posterize_time_holds_video_at_each_moment_of_a_shutter() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let read = GraphNode::Read {
        id: Uuid::now_v7(),
        item,
        custom_name: None,
    };
    let mut wired = CompGraph::new_with_output();
    let out = wired.output_id().unwrap();
    wired.edges.push(GraphEdge {
        from: read.id(),
        from_port: "output".into(),
        to: out,
        to_port: "input".into(),
    });
    wired.nodes.push(read);
    let mut graph = comp_with(10, Vec::new());
    graph.graph = Some(wired.clone());
    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    lumit_core::fx::effects::node_graph::bind(&mut inst, graph.id, &wired);
    let mut drawn = placed(graph.id, 0);
    doc.items.push(ProjectItem::Composition(graph.into()));
    let post = posterize_adjustment(1.0);
    let mut worn = text_layer(0.0);
    worn.effects = vec![inst];
    let scene = comp_with(10, vec![footage.clone()]);
    let mut inside = placed(scene.id, 0);
    doc.items.push(ProjectItem::Composition(scene.into()));
    let (mut own, mut clip) = (worn.clone(), footage.clone());
    for layer in [&mut own, &mut clip, &mut drawn, &mut inside] {
        layer.id = Uuid::now_v7();
        layer.effects.extend(post.effects.clone());
    }

    let blur = accumulation_adjustment(4.0);
    let shutter = lumit_core::fx::temporal::stack_accumulation_mb(&blur.effects, true, 0.0);
    let offsets = shutter.unwrap().sample_offsets();
    for (what, layer, above) in [
        ("video", footage, true),
        ("a graph on a layer", worn, true),
        ("a graph on a layer that holds itself", own, false),
        ("video that holds itself", clip, false),
        ("a graph composition that holds itself", drawn, false),
        ("a composition that holds itself", inside, false),
    ] {
        let id = layer.id;
        let layers: Vec<Layer> = above
            .then(|| post.clone())
            .into_iter()
            .chain([layer])
            .collect();
        let nested = comp_with(10, layers.clone());
        let outer = placed(nested.id, 0);
        let mut doc = doc.clone();
        doc.items.push(ProjectItem::Composition(nested.into()));
        let mut flat = vec![blur.clone()];
        flat.extend(layers);
        let deep = vec![blur.clone(), outer.clone()];
        let mut stepped = vec![posterize_adjustment(2.0)];
        stepped.extend(flat[1..].iter().cloned());
        let (_, draws) = built(&doc, &comp_with(10, stepped.clone()), 2.7, &probes);
        let held = of(&draws, stepped[0].id).temporal_below.as_ref();
        let mut below = held.expect("held");
        if above {
            below = of(&below.draws, post.id).temporal_below.as_ref().unwrap();
        }
        assert_eq!(frame(of(&below.draws, id)), 20, "{what} under a hold");
        for (layers, t) in [(&flat, 1.5), (&flat, 2.0), (&deep, 1.5), (&deep, 2.0)] {
            let (_, draws) = built(&doc, &comp_with(10, layers.clone()), t, &probes);
            let below = of(&draws, blur.id).accumulation_below.as_ref();
            for (off, sample) in offsets.iter().zip(&below.expect("a shutter").samples) {
                let draws = match sample.draws.iter().find(|d| d.layer == outer.id) {
                    Some(CompLayerDraw {
                        source: DrawSource::Nested { draws, .. },
                        ..
                    }) => draws,
                    _ => &sample.draws,
                };
                let held = draws.iter().find_map(|d| d.temporal_below.as_ref());
                let found = frame(of(held.map_or(draws, |held| &held.draws), id));
                let wanted = 10 * (t + off * 0.1).floor() as u8;
                assert_eq!(found, wanted, "{what} at {t} and {off}");
            }
        }
    }
}

#[test]
fn a_slowed_graph_shows_the_same_video_under_a_time_adjustment() {
    use crate::draw::LayerInputDraw;
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let read = Uuid::now_v7();
    let mut wired = CompGraph::new_with_output();
    wired.edges.push(GraphEdge {
        from: read,
        from_port: "output".into(),
        to: wired.output_id().unwrap(),
        to_port: "input".into(),
    });
    wired.nodes.push(GraphNode::Read {
        id: read,
        item,
        custom_name: None,
    });
    let mut graph = comp_with(10, Vec::new());
    graph.graph = Some(wired.clone());
    let of_stack = |name: &str| lumit_core::fx::builtins::instantiate(name).unwrap();
    let mut inst = of_stack("node_graph");
    lumit_core::fx::effects::node_graph::bind(&mut inst, graph.id, &wired);
    doc.items.push(ProjectItem::Composition(graph.into()));
    let mut slow = text_layer(0.0);
    slow.effects = vec![inst, of_stack("timewarp")];
    let pictures = |draw: &CompLayerDraw| {
        let several = draw.dof_inputs.iter().find_map(|input| match input {
            LayerInputDraw::Several(pictures) => Some(pictures),
            _ => None,
        });
        let shown = several.expect("Timewarp's pictures").iter();
        shown
            .map(|picture| match picture {
                LayerInputDraw::Layer(p) => match &p.nested {
                    Some(nested) => frame(&nested.draws[0]),
                    None => read_of(&p.graph_fx[0]),
                },
                _ => panic!("a picture"),
            })
            .collect::<Vec<u8>>()
    };
    let alone = |t: f64| {
        let (_, draws) = built(&doc, &comp_with(10, vec![slow.clone()]), t, &probes);
        pictures(of(&draws, slow.id))
    };
    let post = posterize_adjustment(1.0);
    let comp = comp_with(10, vec![post.clone(), slow.clone()]);
    let (_, draws) = built(&doc, &comp, 3.5, &probes);
    let held = of(&draws, post.id).temporal_below.as_ref().expect("held");
    assert_eq!(pictures(of(&held.draws, slow.id)), alone(3.0));

    let blur = accumulation_adjustment(4.0);
    let shutter = lumit_core::fx::temporal::stack_accumulation_mb(&blur.effects, true, 0.0);
    let offsets = shutter.unwrap().sample_offsets();
    let comp = comp_with(10, vec![blur.clone(), slow.clone()]);
    let (_, draws) = built(&doc, &comp, 3.0, &probes);
    let below = of(&draws, blur.id).accumulation_below.as_ref();
    for (off, sample) in offsets.iter().zip(&below.expect("a shutter").samples) {
        assert_eq!(
            pictures(of(&sample.draws, slow.id)),
            alone(3.0 + off * 0.1),
            "{off}"
        );
    }
}

#[test]
fn a_precomp_on_flow_is_found_when_it_is_drawn_again() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let nested = comp_with(10, vec![footage]);
    let id = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    let mut slow = placed(id, 0);
    slow.interpolation = lumit_core::retime::Interpolation::Flow(Default::default());
    slow.retime = Some({
        use lumit_core::anim::{Animation, Keyframe, SideInterp};
        let key = |time: i64, value: f64| Keyframe {
            time: Rational::new(time, 1).unwrap(),
            value,
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        };
        Property {
            animation: Animation::Keyframed(vec![key(0, 0.0), key(10, 5.0)]),
            extra: serde_json::Map::new(),
        }
    });
    let slow_id = slow.id;
    let mut reader = posterize_adjustment(1.0);
    reader.effects = vec![previous_frame_effect()];
    let reader_id = reader.id;
    let (_, draws) = built(&doc, &comp_with(10, vec![reader, slow]), 4.3, &probes);
    let near = &of(&draws, reader_id).flow_below;
    let shown: Vec<u8> = near.iter().map(|n| shows(of(&n.1, slow_id))).collect();
    assert_eq!(shown, vec![21, 22]);
}

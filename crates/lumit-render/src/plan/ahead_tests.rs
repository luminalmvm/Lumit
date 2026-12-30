use lumit_core::anim::Property;
use lumit_core::fx::builtins::instantiate;
use lumit_core::model::{Document, Layer, LayerKind, ProjectItem};
use lumit_core::retime::{FlowParams, Interpolation};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::Rational;

use super::{plan_comp_frame, Quality};
use crate::build::render_below_at_tests::{clip, comp_with, posterize_adjustment, text_layer};
use crate::decode::{CompJob, Cut};

fn blurred(mut layer: Layer, name: &str) -> Layer {
    layer.effects = vec![instantiate(name).unwrap()];
    layer
}

fn over(below: Layer) -> Vec<Layer> {
    vec![blurred(posterize_adjustment(1.0), "motion_blur"), below]
}

fn retimed(mut layer: Layer, source: impl Fn(f64) -> f64) -> Layer {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    let key = |at: i64| Keyframe {
        time: Rational::new(at, 1).unwrap(),
        value: source(at as f64),
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    layer.retime = Some(Property {
        animation: Animation::Keyframed(vec![key(0), key(8)]),
        extra: serde_json::Map::new(),
    });
    layer
}

fn on_a_sequence(layer: &Layer) -> Layer {
    let LayerKind::Footage { item } = layer.kind else {
        panic!("a footage layer");
    };
    let (none, span) = (Rational::ZERO, Rational::new(10, 1).unwrap());
    let mut out = layer.clone();
    out.kind = LayerKind::Sequence {
        clips: vec![Clip::new(ClipSource::Footage(item), none, span, none, span)].into(),
    };
    out
}

fn moment(job: &CompJob, offset: f64) -> (usize, Option<(usize, f32)>) {
    let near = |at: f64| (at - offset).abs() < 1e-6;
    let filed = job.shutter.iter().find(|s| near(s.offset));
    let cut = job.cuts.iter().find_map(|c| match c {
        Cut::Moment(o, Some(then)) if near(*o) => Some((then.source_frame, then.blend)),
        _ => None,
    });
    filed.map(|s| (s.source_frame, s.blend)).or(cut).unwrap()
}

#[test]
fn every_copy_of_a_repeated_frame_is_measured_to_the_next_one() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let nested = comp_with(20, vec![footage.clone()]);
    let mut placed = text_layer(0.0);
    placed.kind = LayerKind::Precomp { comp: nested.id };
    doc.items.push(ProjectItem::Composition(nested.into()));
    let row = on_a_sequence(&footage);
    let layers = [
        blurred(footage.clone(), "motion_blur"),
        blurred(row.clone(), "motion_blur"),
        blurred(placed.clone(), "motion_blur"),
    ];
    let alone = layers.into_iter().map(|l| vec![l]);
    let under = [footage, row, placed].into_iter().map(over);
    for (which, layers) in alone.chain(under).enumerate() {
        let comp = comp_with(20, layers);
        for frame in 20..24 {
            let t = f64::from(frame) / 20.0;
            let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
            let (then, _) = moment(&jobs[0], 1.0);
            assert_eq!(
                then,
                jobs[0].source_frame + 1,
                "set-up {which}, frame {frame}"
            );
        }
    }
}

#[test]
fn a_clip_is_measured_the_way_it_plays_and_not_at_all_while_held() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    for (name, side, plan) in [("motion_blur", 1.0, false), ("datamosh", -1.0, true)] {
        for (source, step) in [
            ((|at| at * 0.25) as fn(f64) -> f64, 1.0),
            (|at| 8.0 - at * 0.25, -1.0),
            (|_| 3.0, 0.0),
        ] {
            let layer = blurred(retimed(footage.clone(), source), name);
            let comp = comp_with(10, vec![layer]);
            for frame in 20..28 {
                let t = f64::from(frame) / 10.0;
                let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
                let read = jobs[0].temporal.iter().find(|(o, _)| f64::from(*o) == side);
                let then = match plan {
                    true => read.unwrap().1,
                    false => moment(&jobs[0], side).0,
                };
                assert_eq!(
                    then as f64,
                    jobs[0].source_frame as f64 + side * step,
                    "{name} at frame {frame}"
                );
            }
        }
    }
}

#[test]
fn flow_is_measured_to_its_own_next_picture() {
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let mut slow = retimed(footage, |at| at * 0.25);
    slow.interpolation = Interpolation::Flow(FlowParams::default());
    let mut row = on_a_sequence(&slow);
    if let LayerKind::Sequence { clips } = &mut row.kind {
        let mut one = clips[0].clone();
        one.retime = row.retime.take();
        one.interpolation = slow.interpolation.clone();
        *clips = vec![one].into();
    }
    let alone = |layer: &Layer| vec![blurred(layer.clone(), "motion_blur")];
    for layers in [alone(&slow), over(slow), alone(&row), over(row)] {
        let comp = comp_with(10, layers);
        for frame in 20..28 {
            let t = f64::from(frame) / 10.0;
            let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
            let at = |(frame, blend): (usize, Option<(usize, f32)>)| {
                frame as f32 + blend.map_or(0.0, |(_, w)| w)
            };
            let now = at((jobs[0].source_frame, jobs[0].blend));
            let then = at(moment(&jobs[0], 1.0));
            assert!((then - now - 0.25).abs() < 1e-4, "{now} to {then}");
            assert!(jobs[0].flow.is_some());
        }
    }
}

#[test]
fn a_box_in_a_node_graph_is_measured_to_the_next_frame_too() {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let LayerKind::Footage { item } = footage.kind else {
        panic!("a footage layer");
    };
    let nested = comp_with(20, vec![footage]);
    let within = nested.id;
    doc.items.push(ProjectItem::Composition(nested.into()));
    for read in [item, within] {
        let mut graph = CompGraph::new_with_output();
        let blur = instantiate("motion_blur").unwrap();
        let from = uuid::Uuid::now_v7();
        for (from, to) in [(from, blur.id), (blur.id, graph.output_id().unwrap())] {
            graph.edges.push(GraphEdge {
                from,
                from_port: "output".into(),
                to,
                to_port: "input".into(),
            });
        }
        graph.nodes.push(GraphNode::Read {
            id: from,
            item: read,
            custom_name: None,
        });
        graph.nodes.push(GraphNode::Fx(blur));
        let mut own = comp_with(20, Vec::new());
        own.graph = Some(graph.clone());
        let mut inst = instantiate("node_graph").unwrap();
        lumit_core::fx::effects::node_graph::bind(&mut inst, own.id, &graph);
        doc.items.push(ProjectItem::Composition(own.clone().into()));
        let mut host = text_layer(0.0);
        host.effects = vec![inst];
        for comp in [own, comp_with(20, vec![host])] {
            for frame in 20..24 {
                let t = f64::from(frame) / 20.0;
                let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
                assert_eq!(moment(&jobs[0], 1.0).0, jobs[0].source_frame + 1, "{frame}");
            }
        }
    }
}

#[test]
fn the_frame_before_a_cut_is_measured_a_frame_back() {
    use lumit_core::fx::follow;
    use lumit_core::fx::temporal::{effect_flow_field_keys, FlowWant};
    use lumit_core::time::CompTime;
    let mut doc = Document::new();
    let (footage, probes) = clip(&mut doc);
    let at = |s| Rational::new(s, 1).unwrap();
    let trimmed = |mut layer: Layer| {
        layer.out_point = CompTime(at(2));
        layer
    };
    let mut next = footage.clone();
    next.id = uuid::Uuid::now_v7();
    next.in_point = CompTime(at(2));
    let shots = comp_with(10, vec![trimmed(footage.clone()), next]);
    let mut placed = text_layer(0.0);
    placed.kind = LayerKind::Precomp { comp: shots.id };
    doc.items.push(ProjectItem::Composition(shots.into()));
    let mut row = on_a_sequence(&footage);
    if let LayerKind::Sequence { clips } = &mut row.kind {
        let source = clips[0].source;
        let cut = |from, to| Clip::new(source, at(from), at(to), at(from), at(to - from));
        *clips = vec![cut(0, 2), cut(2, 4)].into();
    }
    let [ahead, back] = effect_flow_field_keys("motion_blur").unwrap();
    for (which, layer) in [trimmed(footage), placed, row].into_iter().enumerate() {
        let layer = blurred(layer, "motion_blur");
        let comp = comp_with(10, vec![layer.clone()]);
        let clocks = lumit_core::group::retime::GroupClocks::new(&comp);
        for (t, side, key) in [(1.8, 1, ahead), (1.9, -1, back)] {
            let read = follow::neighbour_moments(&doc, &clocks, &layer, (t, t), t, 0.1);
            let measured = read.iter().find(|(_, _, m)| !m.is_empty()).unwrap();
            assert_eq!(
                (measured.0, &measured.2),
                (side, &vec![(key, FlowWant::Full)])
            );
            let jobs = plan_comp_frame(&doc, &comp, t, Quality::default(), &probes);
            let then = moment(&jobs[0], f64::from(side)).0;
            let shown = jobs[0].source_frame as i32;
            assert_eq!(then as i32, shown + side, "set-up {which} at {t}");
        }
    }
}

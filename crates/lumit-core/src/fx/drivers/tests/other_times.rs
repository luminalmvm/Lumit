use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::time::{CompTime, Rational};

fn climb(inst: &mut EffectInstance, id: &str, from: f64, to: f64) {
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut track = Property::fixed(from);
    track.animation = Animation::Keyframed(vec![key(0, from), key(10, to)]);
    set_ref(inst, id, EffectValue::Float(track));
}

fn radius(graph: &LayerGraph, target: &EffectInstance, t: f64, at: Arc<ExpressionContext>) -> f32 {
    resolve_drivers(graph, t, at, None)
        .param(NodeRef::Effect(target.id), ParamId::new("radius"))
        .expect("the wire carries something")
        .as_f32()
}

#[test]
fn smooth_reads_a_stream_at_each_of_its_times() {
    let mut grid = inst("grid");
    set(&mut grid, "rows", 1.0);
    climb(&mut grid, "columns", 1.0, 1_001.0);
    let (sample, mut smooth, blur) = (inst("points_sample"), inst("smooth"), inst("blur"));
    set(&mut smooth, "time", 2.0);
    let read = |t: f64| {
        let graph = LayerGraph {
            edges: vec![
                stream_edge(&grid, &sample),
                edge(&sample, "count", NodeRef::Driver(smooth.id), "value"),
                edge(&smooth, "value", NodeRef::Effect(blur.id), "radius"),
            ],
            nodes: vec![sample.clone(), smooth.clone()],
            ..LayerGraph::default()
        };
        radius(&graph, &blur, t, staged(vec![grid.clone()], graph.clone()))
    };
    assert!((read(5.0) - 501.0).abs() < 2.0, "{}", read(5.0));
    assert!(read(0.0) > 20.0, "half of it is ahead: {}", read(0.0));
}

#[test]
fn layer_points_reads_the_other_layer_at_its_own_time() {
    let mut grid = inst("grid");
    set(&mut grid, "rows", 1.0);
    climb(&mut grid, "columns", 1.0, 1_001.0);
    let (context, graph, node) = one_tap(None, vec![grid], LayerGraph::default(), true);
    let mut doc = (*context.document).clone();
    for item in &mut doc.items {
        if let crate::model::ProjectItem::Composition(comp) = item {
            let comp = Arc::make_mut(comp);
            for layer in &mut comp.layers {
                let by = if layer.name == "source" { 3 } else { 1 };
                layer.start_offset = CompTime(Rational::new(by, 1).unwrap());
            }
        }
    }
    let count = |grouped: &[&str]| {
        let mut doc = doc.clone();
        let comp = doc.comp_mut(context.comp.unwrap()).unwrap();
        let mut members = comp.layers.clone();
        members.retain(|l| grouped.contains(&l.name.as_str()));
        let half = [(0, 0), (10, 5)].map(|(at, to)| Keyframe {
            time: Rational::new(at, 1).unwrap(),
            value: f64::from(to),
            interp_in: SideInterp::Linear,
            interp_out: SideInterp::Linear,
        });
        comp.groups.push(crate::group::LayerGroup {
            id: Uuid::now_v7(),
            name: "Slowed".into(),
            label: 0,
            position: None,
            pass_through: false,
            retime: Some(Property {
                animation: Animation::Keyframed(half.to_vec()),
                ..Property::fixed(0.0)
            }),
            members: members.iter().map(|l| l.id).collect(),
            effects: Vec::new(),
        });
        let context = Arc::new(ExpressionContext {
            document: Arc::new(doc),
            ..(*context).clone()
        });
        let stream = driver_stream(&graph, node, 6.0, context, None, points::Projection::FLAT);
        stream.expect("the other layer has points").len()
    };
    assert_eq!(count(&[]), 401);
    assert_eq!(count(&["source"]), 51, "slowed to half with its group");
    assert_eq!(count(&["source", "reader"]), 401, "one group, one clock");
}

#[test]
fn a_number_an_effect_hands_out_reaches_a_driver() {
    let (lens, blur) = (inst("dof_pro"), inst("blur"));
    let mut remap = inst("remap");
    for (id, v) in [
        ("in_low", 0.0),
        ("in_high", 1.0),
        ("out_low", 0.0),
        ("out_high", 1.0),
    ] {
        set(&mut remap, id, v);
    }
    set_ref(&mut remap, "clamp", EffectValue::Bool(false));
    let from_lens = |to: NodeRef, port: &str| Edge {
        from: OutputRef::EffectData {
            effect: lens.id,
            port: "fstop_out".into(),
        },
        to: InputRef::Param {
            node: to,
            port: port.into(),
        },
    };
    let read = |edges: Vec<Edge>| {
        let graph = LayerGraph {
            edges,
            nodes: vec![remap.clone()],
            ..LayerGraph::default()
        };
        let stack = vec![lens.clone(), blur.clone()];
        graph.validate(&stack).expect("wires the canvas allows");
        radius(&graph, &blur, 0.0, staged(stack, graph.clone()))
    };
    let direct = read(vec![from_lens(NodeRef::Effect(blur.id), "radius")]);
    let through = read(vec![
        from_lens(NodeRef::Driver(remap.id), "value"),
        edge(&remap, "value", NodeRef::Effect(blur.id), "radius"),
    ]);
    assert!(direct > 0.5, "{direct}");
    assert_eq!(through, direct);
}

#[test]
fn a_layer_on_a_curved_path_is_measured_where_it_is() {
    let (context, ..) = one_tap(None, Vec::new(), LayerGraph::default(), true);
    let mut comp = context
        .document
        .comp(context.comp.unwrap())
        .unwrap()
        .clone();
    let tr = &mut comp.layers[0].transform;
    let key = |s: i64, value: f64| Keyframe {
        time: Rational::new(s, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keyed = |v: [f64; 3]| Animation::Keyframed(vec![key(0, v[0]), key(1, v[1]), key(2, v[2])]);
    tr.position_x.animation = keyed([0.0, 200.0, 200.0]);
    tr.position_y.animation = keyed([0.0, 0.0, 200.0]);
    tr.motion_path = crate::motion_path::MotionPath::Curved;
    let t = 0.5 + comp.layers[0].start_offset.0.to_f64();
    let layer = &comp.layers[0];
    let want = crate::motion_path::position(&layer.transform, 0.5, true, &|p| p.value_at(0.5));
    assert!((want.1 - 0.0).abs() > 5.0, "{want:?}");
    let v = |p: &Property| p.value_at(0.5);
    let anchor = (v(&layer.transform.anchor_x), v(&layer.transform.anchor_y));
    let at = measure::world(&comp, layer, t, &context).apply(anchor);
    assert!(
        (at.0 - want.0).abs() < 1e-6 && (at.1 - want.1).abs() < 1e-6,
        "{at:?} {want:?}"
    );
}

#[test]
fn measure_reads_a_shapes_width_from_its_expression() {
    let (context, ..) = one_tap(None, Vec::new(), LayerGraph::default(), true);
    let doc = (*context.document).clone();
    let mut comp = doc.comp(context.comp.unwrap()).unwrap().clone();
    let red = crate::model::LinearColour([1.0, 0.0, 0.0, 1.0]);
    let path = crate::mask::Mask::rectangle(200.0, 200.0, 100.0, 100.0).path;
    let mut art = crate::shape::ShapeItem::filled("Box", path, red);
    art.primitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": 250.0, "position_y": 250.0, "height": 100.0,
        "width": { "animation": { "Expression": "100 + time * 40" } },
    }))
    .ok();
    let layer = &mut comp.layers[0];
    layer.start_offset = CompTime(Rational::new(1, 1).unwrap());
    layer.kind = crate::model::LayerKind::Shape {
        contents: vec![crate::shape::modifier::ShapeEntry::Item(art)],
    };
    let rect = measure::layer_rect(&doc, &comp, &comp.layers[0], 2.0, &context);
    assert_eq!(rect, Some([0.0, 0.0, 180.0, 100.0]));
}

struct Quiet;

impl AudioTap for Quiet {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn levels(
        &self,
        _: Option<Uuid>,
        _: Option<Uuid>,
        _: u32,
        until: f64,
        out: &mut Vec<(f64, f32)>,
    ) -> bool {
        let steps = [0.0, 0.1, 0.0, 0.5, 0.0];
        out.extend(steps.iter().zip(0u8..).map(|(v, i)| (f64::from(i), *v)));
        out.retain(|(t, _)| *t <= until);
        true
    }
}

#[test]
fn a_wire_into_beat_triggers_threshold_is_read() {
    let (mut math, mut beats, blur) = (inst("math"), inst("beat_trigger"), inst("blur"));
    set_choice(&mut beats, "events", beat_trigger::EVENTS_LEVEL);
    set(&mut beats, "threshold", 0.2);
    let mut count = |wire: Option<f64>| {
        let mut edges = vec![edge(&beats, "count", NodeRef::Effect(blur.id), "radius")];
        if let Some(v) = wire {
            set(&mut math, "a", v);
            edges.push(edge(&math, "value", NodeRef::Driver(beats.id), "threshold"));
        }
        let graph = LayerGraph {
            edges,
            nodes: vec![math.clone(), beats.clone()],
            ..LayerGraph::default()
        };
        let context = staged(vec![blur.clone()], graph.clone());
        resolve_drivers(&graph, 4.5, context, Some(&Quiet))
            .param(NodeRef::Effect(blur.id), ParamId::new("radius"))
            .expect("the wire carries something")
            .as_f32()
    };
    assert_eq!(count(None), 1.0);
    assert_eq!(count(Some(0.05)), 2.0);
    assert_eq!(count(Some(0.9)), 0.0);
}

struct Beat(std::ops::Range<f64>);

impl AudioTap for Beat {
    fn samples(&self, _: Uuid, _: f64, _: f64, _: &mut Vec<f32>) -> Option<f64> {
        None
    }

    fn strip(
        &self,
        _: Option<Uuid>,
        _: Option<Uuid>,
        by: f64,
        _: f64,
        out: &mut Vec<f32>,
    ) -> Option<f64> {
        out.resize(480, if self.0.contains(&by) { 0.9 } else { 0.0 });
        Some(48_000.0)
    }
}

fn smoothed(time: f64, beat: Beat) -> f32 {
    let (level, mut smooth, blur) = (inst("audio_level"), inst("smooth"), inst("blur"));
    set(&mut smooth, "time", time);
    let graph = LayerGraph {
        edges: vec![
            edge(&level, "amplitude", NodeRef::Driver(smooth.id), "value"),
            edge(&smooth, "value", NodeRef::Effect(blur.id), "radius"),
        ],
        nodes: vec![level, smooth],
        ..LayerGraph::default()
    };
    resolve_drivers(&graph, 3.0, ctx(), Some(&beat))
        .param(NodeRef::Effect(blur.id), ParamId::new("radius"))
        .expect("the wire carries something")
        .as_f32()
}

#[test]
fn smooth_reads_a_level_at_each_of_its_times() {
    let read = smoothed(0.2, Beat(1e-6..1.0));
    assert!((read - 0.4).abs() < 1e-3, "{read}");
}

#[test]
fn a_long_smooth_never_misses_a_beat() {
    for at in -8..=8 {
        let at = f64::from(at) * 0.05;
        let read = smoothed(1.0, Beat(at - 0.03..at + 0.03));
        assert!(read > 0.02, "{read} at {at}");
    }
}

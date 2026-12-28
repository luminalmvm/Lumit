use super::*;
use lumit_core::comp_graph::{CompGraph, GraphInput, GraphNode, InputKind};
use lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP;
use lumit_core::model::{EffectInstance, EffectValue};

pub(super) fn effect(
    name: &str,
    floats: &[(&str, f64)],
    choices: &[(&str, u32)],
) -> EffectInstance {
    let mut e = lumit_core::fx::builtins::instantiate(name).unwrap();
    for p in &mut e.params {
        if let Some((_, v)) = floats.iter().find(|(id, _)| *id == p.id) {
            p.value = EffectValue::Float(Property::fixed(*v));
        }
        if let Some((_, v)) = choices.iter().find(|(id, _)| *id == p.id) {
            p.value = EffectValue::Choice(*v);
        }
    }
    e
}

fn spectrum(along: u32) -> EffectInstance {
    effect(
        "audio_spectrum",
        &[
            ("bands", 8.0),
            ("from_x", 2.0),
            ("from_y", 13.0),
            ("to_x", 30.0),
            ("to_y", 13.0),
            ("height", 11.0),
            ("thickness", 2.0),
        ],
        &[("along", along)],
    )
}

pub(super) fn chain(first: GraphNode, boxes: Vec<EffectInstance>) -> CompGraph {
    let out = Uuid::now_v7();
    let mut from = first.id();
    let mut nodes = vec![first];
    let mut edges = Vec::new();
    for e in boxes {
        edges.push(graph_wire(from, "output", e.id, "input"));
        from = e.id;
        nodes.push(GraphNode::Fx(e));
    }
    edges.push(graph_wire(from, "output", out, "input"));
    nodes.push(GraphNode::Output { id: out });
    CompGraph {
        widths: Vec::new(),
        notes: Vec::new(),
        ties: Vec::new(),
        looks: Default::default(),
        nodes,
        edges,
        layout: Vec::new(),
        exposed: Vec::new(),
        groups: Vec::new(),
    }
}

pub(super) fn applied(
    doc: &mut Document,
    w: u32,
    h: u32,
    boxes: Vec<EffectInstance>,
) -> EffectInstance {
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
    let comp = graph_composition(w, h, chain(picture, boxes));
    let mut inst = lumit_core::fx::builtins::instantiate("node_graph").unwrap();
    if let Some(graph) = comp.graph.as_ref() {
        lumit_core::fx::effects::node_graph::bind(&mut inst, comp.id, graph);
    }
    doc.items.push(ProjectItem::Composition(comp.into()));
    inst
}

#[test]
fn a_spectrum_box_draws_what_the_effect_draws_on_the_layer() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_file, mut base, comp_id)) = audio_driven_doc(SOURCE_THIS_COMP) else {
        eprintln!("no ffmpeg CLI: the audio spectrum row is skipped");
        return;
    };
    let (w, h) = {
        let comp = base.comp_mut(comp_id).unwrap();
        comp.layers[0].graph = Default::default();
        comp.layers[0].effects.clear();
        comp.layers[0].masks = vec![lumit_core::mask::Mask::ellipse(16.0, 8.0, 11.0, 5.0)];
        (comp.width, comp.height)
    };
    let wide = || {
        effect(
            "transform",
            &[
                ("anchor_x", 16.0),
                ("anchor_y", 8.0),
                ("position_x", 10.0),
                ("position_y", 6.0),
                ("scale_x", 200.0),
                ("scale_y", 200.0),
            ],
            &[],
        )
    };
    let echo = || lumit_core::fx::builtins::instantiate("echo").unwrap();
    let rows: Vec<(&str, Vec<EffectInstance>)> = vec![
        ("spectrum on a line", vec![spectrum(0)]),
        ("spectrum along a mask", vec![spectrum(1)]),
        ("spectrum past the frame", vec![wide(), spectrum(1)]),
        ("line past the frame", vec![wide(), spectrum(0)]),
        ("spectrum below Echo", vec![echo(), spectrum(1)]),
    ];
    for (name, effects) in rows {
        let mut stacked = base.clone();
        stacked.comp_mut(comp_id).unwrap().layers[0].effects = effects.clone();
        let mut without = stacked.clone();
        without.comp_mut(comp_id).unwrap().layers[0].effects.pop();
        let mut graphed = base.clone();
        let above: Vec<_> = effects
            .iter()
            .filter(|e| e.effect.match_name == "echo")
            .cloned()
            .collect();
        let boxes = effects[above.len()..].to_vec();
        let inst = applied(&mut graphed, w, h, boxes);
        graphed.comp_mut(comp_id).unwrap().layers[0].effects = [above, vec![inst]].concat();
        let (stacked, without, graphed) = (Arc::new(stacked), Arc::new(without), Arc::new(graphed));
        for divisor in [1, 2] {
            let quality = crate::plan::Quality {
                divisor,
                ..Default::default()
            };
            let mut shown = |doc: &Arc<Document>| {
                r.render_preview(doc, comp_id, 15, quality, 1.0)
                    .expect("render")
                    .0
            };
            let (want, got, bare) = (shown(&stacked), shown(&graphed), shown(&without));
            assert_ne!(want, bare, "{name} at 1/{divisor} draws something");
            let off = want
                .iter()
                .zip(&got)
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap_or(0);
            assert!(off <= 1, "{name} at 1/{divisor} is {off} out in the graph");
        }
    }
}

#[test]
fn a_spectrum_in_a_graph_of_its_own_hears_the_graphs_reads() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_file, mut doc, _)) = audio_driven_doc(SOURCE_THIS_COMP) else {
        eprintln!("no ffmpeg CLI: the audio spectrum row is skipped");
        return;
    };
    let tone = doc
        .items
        .iter()
        .find_map(|i| match i {
            ProjectItem::Footage(f) => Some(f.id),
            _ => None,
        })
        .unwrap();
    let read = GraphNode::Read {
        id: Uuid::now_v7(),
        item: tone,
        custom_name: None,
    };
    let comp = graph_composition(32, 16, chain(read, vec![spectrum(0)]));
    let id = comp.id;
    doc.items.push(ProjectItem::Composition(comp.into()));
    let (rgba, _, _) = r.render_rgba(&Arc::new(doc), id, 15, 1.0).expect("render");
    assert!(
        rgba.chunks_exact(4)
            .take(32 * 8)
            .any(|p| p[..3].iter().any(|c| *c > 20)),
        "the tone's bar reaches the top half"
    );
}

#[test]
fn a_shadow_above_a_spectrum_leaves_the_bars_their_height() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_file, mut doc, comp_id)) = audio_driven_doc(SOURCE_THIS_COMP) else {
        eprintln!("no ffmpeg CLI: the audio spectrum row is skipped");
        return;
    };
    doc.comp_mut(comp_id).unwrap().layers[0].graph = Default::default();
    let mut shown = |effects: Vec<EffectInstance>| {
        let mut doc = doc.clone();
        doc.comp_mut(comp_id).unwrap().layers[0].effects = effects;
        r.render_rgba(&Arc::new(doc), comp_id, 15, 1.0).unwrap().0
    };
    let alone = shown(vec![spectrum(0)]);
    let below = shown(vec![effect("drop_shadow", &[], &[]), spectrum(0)]);
    let off = alone
        .iter()
        .zip(&below)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(off <= 1, "the bars are {off} out below a shadow");
}

#[test]
fn a_graph_below_a_spreading_effect_keeps_its_place() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (w, h) = (64, 36);
    let (store, comp) = doc_with_solid(LinearColour([0.8, 0.6, 0.3, 1.0]), w, h);
    let mut base = (*store.snapshot()).clone();
    {
        let layer = &mut base.comp_mut(comp).unwrap().layers[0];
        layer.transform.scale_x = Property::fixed(40.0);
        layer.transform.scale_y = Property::fixed(40.0);
        layer.effects = vec![effect("light_rays", &[], &[])];
    }
    let ends = [
        ("start_x", 10.0),
        ("start_y", 6.0),
        ("end_x", 50.0),
        ("end_y", 30.0),
    ];
    let ramp = effect("gradient", &ends, &[]);
    let mut stacked = base.clone();
    let layer = &mut stacked.comp_mut(comp).unwrap().layers[0];
    layer.effects.push(ramp.clone());
    let mut graphed = base.clone();
    let graph = applied(&mut graphed, w, h, vec![ramp]);
    let layer = &mut graphed.comp_mut(comp).unwrap().layers[0];
    layer.effects.push(graph);
    let mut shown = |doc: Document| {
        r.render_preview(&Arc::new(doc), comp, 0, Default::default(), 1.0)
            .expect("render")
            .0
    };
    let (want, got) = (shown(stacked), shown(graphed));
    let worst = want.iter().zip(&got).map(|(a, b)| a.abs_diff(*b)).max();
    assert!(worst <= Some(1), "{worst:?} out in the graph");
    assert!(want[0] > 40, "the rays reach past the layer");
}

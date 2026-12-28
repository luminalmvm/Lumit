use super::graph_host::{applied, chain, effect};
use super::*;
use lumit_core::comp_graph::GraphNode;
use lumit_core::model::EffectInstance;

const W: u32 = 64;
const H: u32 = 36;

fn block(doc: &mut Document, colour: [f32; 4], (w, h): (u32, u32)) -> lumit_core::model::Layer {
    let def = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: def,
        name: "Block".into(),
        colour: LinearColour(colour),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    matrix_layer("Block", LayerKind::Solid { def }, w, h)
}

fn moving(doc: &mut Document) -> Uuid {
    let id = push_comp(doc, "Moving", W, H);
    let mut across = block(doc, [0.9, 0.3, 0.1, 1.0], (12, 10));
    across.transform.position_x = ramp(4.0, 280.0, 4);
    across.transform.position_y = Property::fixed(12.0);
    let mut down = block(doc, [0.1, 0.4, 0.9, 1.0], (9, 9));
    down.transform.position_x = Property::fixed(40.0);
    down.transform.position_y = ramp(2.0, 150.0, 4);
    doc.comp_mut(id).unwrap().layers = vec![across, down];
    id
}

fn stage() -> (Document, Uuid, Uuid) {
    let (mut doc, comp, _) = matrix_base(W, H, LinearColour([0.08, 0.12, 0.05, 1.0]));
    let inner = moving(&mut doc);
    let layer = matrix_layer("Clip", LayerKind::Precomp { comp: inner }, W, H);
    doc.comp_mut(comp).unwrap().layers.insert(0, layer);
    (doc, comp, inner)
}

type Set = fn(&mut Document, Uuid);

fn differ(r: &mut HeadlessRenderer, pair: [&Arc<Document>; 2], comp: Uuid, at: (u64, u32)) -> u8 {
    let quality = crate::plan::Quality {
        divisor: at.1,
        ..Default::default()
    };
    let [a, b] = pair.map(|doc| {
        let shown = match at.1 {
            1 => r.render_rgba(doc, comp, at.0, 1.0),
            _ => r.render_preview(doc, comp, at.0, quality, 1.0),
        };
        shown.expect("render").0
    });
    a.iter()
        .zip(&b)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

fn rows() -> Vec<(&'static str, Vec<EffectInstance>)> {
    let echo = || effect("echo", &[("echoes", 4.0), ("decay", 0.7)], &[]);
    let motion = || effect("motion_blur", &[("shutter_angle", 720.0)], &[]);
    let mosh = || effect("datamosh", &[], &[]);
    let held = || effect("posterize_time", &[("rate", 6.0)], &[]);
    let shift = |by: f64| effect("time_offset", &[("offset", by)], &[]);
    let blur = || effect("blur", &[("radius", 2.0)], &[]);
    let lift = || effect("exposure", &[("stops", 0.5)], &[]);
    vec![
        ("Blur", vec![blur()]),
        ("Echo", vec![echo()]),
        ("Motion blur", vec![motion()]),
        ("Datamosh", vec![mosh()]),
        ("Posterize time", vec![held()]),
        ("Time offset", vec![shift(-0.2)]),
        ("Time offset ahead", vec![shift(0.3)]),
        (
            "Timewarp",
            vec![effect("timewarp", &[("speed", 50.0)], &[])],
        ),
        (
            "Time loop",
            vec![effect("time_loop", &[("duration", 0.2)], &[])],
        ),
        ("Blur, Echo", vec![blur(), echo()]),
        ("Echo, Exposure", vec![echo(), lift()]),
        ("Time offset, Exposure", vec![shift(-0.2), lift()]),
        ("Echo, Posterize time", vec![echo(), held()]),
        ("Exposure, Motion blur", vec![lift(), motion()]),
    ]
}

fn stack(layer: &mut lumit_core::model::Layer, mut effects: Vec<EffectInstance>) {
    let first = effects
        .first()
        .filter(|e| e.effect.match_name == "time_offset");
    if let Some(by) = first.and_then(|e| e.float_at("offset", 0.0)) {
        let ms = (by * -1000.0).round() as i64;
        let by = Rational::new(ms, 1000).unwrap();
        layer.start_offset.0 = layer.start_offset.0.checked_add(by).unwrap();
        effects.remove(0);
    }
    layer.effects = effects;
}

fn compare(setups: &[(&str, Set)], frames: &[u64]) {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut wrong = Vec::new();
    for (setup, set) in setups {
        for (name, effects) in rows() {
            let unlike = match *setup {
                "in motion" => name.starts_with("Time offset"),
                _ => false,
            };
            if unlike {
                continue;
            }
            let (mut plain, comp, _) = stage();
            set(&mut plain, comp);
            let mut stacked = plain.clone();
            stack(
                &mut stacked.comp_mut(comp).unwrap().layers[0],
                effects.clone(),
            );
            let mut graphed = plain.clone();
            let inst = applied(&mut graphed, W, H, effects);
            graphed.comp_mut(comp).unwrap().layers[0].effects = vec![inst];
            let [plain, stacked, graphed] = [plain, stacked, graphed].map(Arc::new);
            let mut works = false;
            for &frame in frames {
                for divisor in [1, 2] {
                    let at = (frame, divisor);
                    works |= differ(&mut r, [&plain, &stacked], comp, at) > 3;
                    let off = differ(&mut r, [&stacked, &graphed], comp, at);
                    if off > 1 {
                        wrong.push(format!("{setup}: {name} is {off} out at {at:?}"));
                    }
                }
            }
            if !works {
                wrong.push(format!("{setup}: {name} does nothing on the layer"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn time_effects_in_a_graph_match_the_layers_own_stack() {
    compare(&[("plain", |_, _| {})], &[0, 11, 149]);
}

#[test]
fn time_effects_in_a_graph_follow_the_layers_own_clock() {
    compare(
        &[
            ("moved in time", |doc, comp| {
                let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
                layer.start_offset = CompTime(Rational::new(1, 3).unwrap());
                layer.in_point = layer.start_offset;
            }),
            ("retimed", |doc, comp| {
                doc.comp_mut(comp).unwrap().layers[0].retime = Some(ramp(0.0, 6.0, 4));
            }),
            ("in a slowed group", |doc, comp| {
                let comp = doc.comp_mut(comp).unwrap();
                comp.groups = vec![lumit_core::group::LayerGroup {
                    id: Uuid::now_v7(),
                    name: "Slowed".into(),
                    label: 0,
                    position: None,
                    pass_through: false,
                    retime: Some(ramp(0.0, 2.0, 4)),
                    members: vec![comp.layers[0].id],
                    effects: Vec::new(),
                }];
            }),
            ("in motion", |doc, comp| {
                let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
                layer.transform.position_x = ramp(20.0, 60.0, 2);
            }),
        ],
        &[17],
    );
}

fn wire(layer: &mut lumit_core::model::Layer, row: &str, source: &str) {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    let mut says = effect("expression", &[], &[]);
    lumit_core::fx::drivers::expression::set_source(&mut says, source);
    layer.graph = LayerGraph {
        edges: vec![Edge {
            from: OutputRef::Driver {
                node: says.id,
                port: "value".into(),
            },
            to: InputRef::Param {
                node: NodeRef::Effect(layer.effects[0].id),
                port: row.into(),
            },
        }],
        nodes: vec![says],
        ..LayerGraph::default()
    };
}

#[test]
fn a_wired_time_shows_the_frames_a_typed_one_does() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut wrong = Vec::new();
    for (name, row, value) in [
        ("timewarp", "speed", 40.0),
        ("echo", "echo_time", -0.3),
        ("echo", "echoes", 9.0),
        ("posterize_time", "rate", 1.0),
        ("accumulation_mb", "shutter_angle", 700.0),
        ("time_loop", "duration", 0.2),
        ("film_strip", "speed", 3.0),
        ("film_strip", "position", 2.0),
    ] {
        for moves in [false, true] {
            let (mut plain, comp, _) = stage();
            if moves {
                let layer = &mut plain.comp_mut(comp).unwrap().layers[0];
                layer.transform.position_x = ramp(20.0, 180.0, 4);
            }
            let with = |floats: &[(&str, f64)]| {
                let mut doc = plain.clone();
                doc.comp_mut(comp).unwrap().layers[0].effects = vec![effect(name, floats, &[])];
                doc
            };
            let mut wired = with(&[]);
            wire(
                &mut wired.comp_mut(comp).unwrap().layers[0],
                row,
                &format!("{value:?}"),
            );
            let [stored, typed, wired] = [with(&[]), with(&[(row, value)]), wired].map(Arc::new);
            let at = (11, 1);
            if differ(&mut r, [&stored, &typed], comp, at) < 4 {
                wrong.push(format!("{name} {row} does nothing, moving {moves}"));
            }
            let off = differ(&mut r, [&typed, &wired], comp, at);
            if off > 1 {
                wrong.push(format!("{name} {row} is {off} out, moving {moves}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn time_effects_in_a_graph_of_its_own_match_a_precomp() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let mut wrong = Vec::new();
    let shutter = effect(
        "accumulation_mb",
        &[("samples", 6.0), ("shutter_angle", 360.0)],
        &[],
    );
    let averaged = ("Accumulation motion blur", vec![shutter]);
    for (name, effects) in rows().into_iter().chain([averaged]) {
        let (mut stacked, comp, inner) = stage();
        let mut graphed = stacked.clone();
        stack(
            &mut stacked.comp_mut(comp).unwrap().layers[0],
            effects.clone(),
        );
        let read = GraphNode::Read {
            id: Uuid::now_v7(),
            item: inner,
            custom_name: None,
        };
        let graph = graph_composition(W, H, chain(read, effects));
        let source = LayerKind::Precomp { comp: graph.id };
        graphed.items.push(ProjectItem::Composition(graph.into()));
        graphed.comp_mut(comp).unwrap().layers[0].kind = source;
        let [stacked, graphed] = [stacked, graphed].map(Arc::new);
        for at in [(0, 1), (11, 1), (11, 2), (149, 1)] {
            let off = differ(&mut r, [&stacked, &graphed], comp, at);
            if off > 1 {
                wrong.push(format!("{name} is {off} out at {at:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn time_effects_in_a_graph_read_the_footage_a_layer_reads() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_dir, clip)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let card = lumit_gpu::device::hardware_adapter_ready();
    let (w, h) = (320, 240);
    let mut wrong = Vec::new();
    for (name, effects) in rows() {
        let measured = name.ends_with("Motion blur") || name == "Datamosh";
        if measured && !card {
            continue;
        }
        for fast in [false, true] {
            let mut stacked = Document::new();
            let item = Uuid::now_v7();
            stacked
                .items
                .push(ProjectItem::Footage(lumit_core::model::FootageItem {
                    sequence: None,
                    id: item,
                    name: "fixture.mp4".into(),
                    media: lumit_core::model::MediaRef {
                        relative_path: "fixture.mp4".into(),
                        absolute_path: clip.to_string_lossy().into_owned(),
                        fingerprint: None,
                        extra: serde_json::Map::new(),
                    },
                    extra: serde_json::Map::new(),
                    colour_space: None,
                    source_layer: None,
                    interpretation: Default::default(),
                }));
            let comp = push_comp(&mut stacked, "Scene", w, h);
            let mut layer = matrix_layer("Clip", LayerKind::Footage { item }, w, h);
            layer.retime = fast.then(|| ramp(0.0, 8.0, 1));
            stacked.comp_mut(comp).unwrap().layers = vec![layer];
            let mut applied_to = stacked.clone();
            stack(
                &mut stacked.comp_mut(comp).unwrap().layers[0],
                effects.clone(),
            );
            let inst = applied(&mut applied_to, w, h, effects.clone());
            applied_to.comp_mut(comp).unwrap().layers[0].effects = vec![inst];
            let mut docs = vec![("on the layer", applied_to)];
            if !fast {
                let read = GraphNode::Read {
                    id: Uuid::now_v7(),
                    item,
                    custom_name: None,
                };
                let mut own = stacked.clone();
                own.comp_mut(comp).unwrap().graph = Some(chain(read, effects.clone()));
                docs.push(("in its own graph", own));
            }
            let stacked = Arc::new(stacked);
            for (place, doc) in docs {
                let doc = Arc::new(doc);
                let own = place == "in its own graph";
                for at in [(0, 1), (6, 1), (6, 2)] {
                    if (own || name == "Blur, Echo") && at.1 == 2 {
                        continue;
                    }
                    let off = differ(&mut r, [&stacked, &doc], comp, at);
                    if u32::from(off) > at.1 {
                        wrong.push(format!(
                            "{name} {place} is {off} out at {at:?}, fast: {fast}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn time_effects_reach_through_a_graph_in_a_graph_and_a_repeat() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (mut doc, comp, _) = stage();
    let shift = |by: f64| effect("time_offset", &[("offset", by)], &[]);
    let echo = || effect("echo", &[("echoes", 4.0), ("decay", 0.7)], &[]);
    let blur = || effect("blur", &[("radius", 2.0)], &[]);
    let start = || effect("repeat_start", &[], &[]);
    let end = |times: f64| effect("repeat_end", &[("times", times)], &[]);
    let mut pairs: Vec<(&str, Vec<EffectInstance>, Vec<EffectInstance>)> = vec![
        (
            "a repeated shift",
            vec![start(), shift(-0.1), end(3.0)],
            vec![shift(-0.3)],
        ),
        (
            "Echo after a repeated Blur",
            vec![start(), blur(), end(3.0), echo()],
            vec![blur(), blur(), blur(), echo()],
        ),
        (
            "Echo of a shift",
            vec![shift(-0.1), echo(), shift(-0.1)],
            vec![shift(-0.2), echo()],
        ),
    ];
    for (name, effects) in rows() {
        let inner = applied(&mut doc, W, H, effects.clone());
        pairs.push((name, vec![inner], effects));
    }
    let mut wrong = Vec::new();
    for (name, one, other) in pairs {
        let docs = [one, other].map(|boxes| {
            let mut doc = doc.clone();
            let inst = applied(&mut doc, W, H, boxes);
            doc.comp_mut(comp).unwrap().layers[0].effects = vec![inst];
            Arc::new(doc)
        });
        for frame in [2, 17] {
            let off = differ(&mut r, [&docs[0], &docs[1]], comp, (frame, 1));
            if off > 1 {
                wrong.push(format!("{name} is {off} out at {frame}"));
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

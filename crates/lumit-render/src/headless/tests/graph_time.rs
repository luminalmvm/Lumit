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
    across.transform.position_x = ramp(4.0, 200.0, 4);
    across.transform.position_y = Property::fixed(12.0);
    let mut down = block(doc, [0.1, 0.4, 0.9, 1.0], (9, 9));
    down.transform.position_x = Property::fixed(40.0);
    down.transform.position_y = ramp(2.0, 90.0, 4);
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
        r.render_preview(doc, comp, at.0, quality, 1.0)
            .expect("render")
            .0
    });
    a.iter()
        .zip(&b)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0)
}

fn rows() -> Vec<(&'static str, Vec<EffectInstance>)> {
    let echo = || effect("echo", &[("echoes", 4.0), ("decay", 0.7)], &[]);
    let motion = || effect("motion_blur", &[("shutter_angle", 360.0)], &[]);
    let mosh = || effect("datamosh", &[], &[]);
    let held = || effect("posterize_time", &[("rate", 6.0)], &[]);
    let shift = |by: f64| effect("time_offset", &[("offset", by)], &[]);
    let blur = || effect("blur", &[("radius", 2.0)], &[]);
    let lift = || effect("exposure", &[("stops", 0.5)], &[]);
    vec![
        ("Echo", vec![echo()]),
        ("Motion blur", vec![motion()]),
        ("Datamosh", vec![mosh()]),
        ("Posterize time", vec![held()]),
        ("Time offset", vec![shift(-0.2)]),
        ("Time offset ahead", vec![shift(0.3)]),
        ("Timewarp", vec![effect("timewarp", &[("speed", 50.0)], &[])]),
        ("Time loop", vec![effect("time_loop", &[("duration", 0.2)], &[])]),
        ("Blur, Echo", vec![blur(), echo()]),
        ("Echo, Exposure", vec![echo(), lift()]),
        ("Time offset, Exposure", vec![shift(-0.2), lift()]),
        ("Posterize time, Echo", vec![held(), echo()]),
        ("Exposure, Motion blur", vec![lift(), motion()]),
    ]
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
            let (mut plain, comp, _) = stage();
            set(&mut plain, comp);
            let mut stacked = plain.clone();
            stacked.comp_mut(comp).unwrap().layers[0].effects = effects.clone();
            let mut graphed = plain.clone();
            let inst = applied(&mut graphed, W, H, effects);
            graphed.comp_mut(comp).unwrap().layers[0].effects = vec![inst];
            let [plain, stacked, graphed] = [plain, stacked, graphed].map(Arc::new);
            let mut works = false;
            for &frame in frames {
                for divisor in [1, 2] {
                    let at = (frame, divisor);
                    works |= differ(&mut r, [&plain, &stacked], comp, at) > 8;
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
                doc.comp_mut(comp).unwrap().layers[0].retime = Some(ramp(0.0, 8.0, 4));
            }),
            ("in motion", |doc, comp| {
                let layer = &mut doc.comp_mut(comp).unwrap().layers[0];
                layer.transform.position_x = ramp(20.0, 160.0, 2);
            }),
        ],
        &[11],
    );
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
        stacked.comp_mut(comp).unwrap().layers[0].effects = effects.clone();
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

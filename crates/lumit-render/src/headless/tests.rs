#[cfg(any(
    all(target_os = "linux", feature = "shared-texture-linux"),
    all(target_os = "macos", feature = "shared-texture-macos")
))]
mod pool {
    use super::super::shared_pool_evictions;

    /// Past the byte ceiling the oldest spares go, and the size each view
    /// is drawing at stays. A view evicted out of its current size mints a
    /// new handle every frame, which is the churn the pool exists to stop.
    #[test]
    fn the_ceiling_takes_spares_and_never_a_views_current_size() {
        let mut entries = Vec::new();
        for view in 0..4u32 {
            entries.push((view, 3840, 2160));
            entries.push((view, 3840, 2160));
        }
        let dropped = shared_pool_evictions(&entries);
        let kept: Vec<(u32, u32, u32)> = entries
            .iter()
            .enumerate()
            .filter(|(i, _)| !dropped.contains(i))
            .map(|(_, e)| *e)
            .collect();
        for view in 0..4u32 {
            assert_eq!(
                kept.iter().filter(|e| e.0 == view).count(),
                1,
                "view {view} should be down to the one size it draws at"
            );
        }
        assert!(dropped.contains(&0) && !dropped.contains(&1));
    }
}

use super::*;
use lumit_core::anim::Property;
use lumit_core::model::{
    Composition, LayerKind, LinearColour, ProjectItem, SolidDef, Switches, TransformGroup,
};
use lumit_core::store::DocumentStore;
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};

mod audio_driven;
mod precomp_layers;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod scrub_benchmark;

fn centred(w: u32, h: u32) -> TransformGroup {
    TransformGroup {
        anchor_x: Property::fixed(f64::from(w) * 0.5),
        anchor_y: Property::fixed(f64::from(h) * 0.5),
        position_x: Property::fixed(f64::from(w) * 0.5),
        position_y: Property::fixed(f64::from(h) * 0.5),
        ..Default::default()
    }
}

fn doc_with_solid(colour: LinearColour, w: u32, h: u32) -> (DocumentStore, Uuid) {
    let mut doc = Document::new();
    let solid_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid_id,
        name: "Solid".into(),
        colour,
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let comp_id = Uuid::now_v7();
    let layer = lumit_core::model::Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "Solid".into(),
        kind: LayerKind::Solid { def: solid_id },
        in_point: CompTime(Rational::new(0, 1).unwrap()),
        out_point: CompTime(Rational::new(5, 1).unwrap()),
        start_offset: CompTime(Rational::new(0, 1).unwrap()),
        transform: centred(w, h),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    };
    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: comp_id,
        name: "Scene".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![layer],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (DocumentStore::new(doc), comp_id)
}

/// A footage item in the Project panel, on no layer anywhere. Returns its
/// id. The path is deliberately not on disk: `probe_item` answers
/// [`Probe::Slate`] for a path that is not a file without opening anything,
/// so a probe here costs a `stat` and never FFmpeg.
pub(crate) fn push_footage_item(doc: &mut Document, name: &str) -> Uuid {
    let id = Uuid::now_v7();
    doc.items
        .push(ProjectItem::Footage(lumit_core::model::FootageItem {
            sequence: None,
            id,
            name: name.into(),
            media: lumit_core::model::MediaRef {
                relative_path: name.into(),
                absolute_path: name.into(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
    id
}

/// Tell the has-audio memo that `item` carries sound, so a test can place a
/// song without a file on disk. Ids are fresh per test, so seeding one says
/// nothing about anybody else's.
pub(crate) fn seed_has_audio(doc: &Document, item: Uuid) {
    if let Some(ProjectItem::Footage(f)) = doc.item(item) {
        super::audio_sources::seed(item, footage_path(f));
    }
}

pub(crate) fn push_layer(doc: &mut Document, comp: Uuid, kind: LayerKind) {
    let layer = lumit_core::model::Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: "layer".into(),
        kind,
        in_point: CompTime(Rational::new(0, 1).unwrap()),
        out_point: CompTime(Rational::new(5, 1).unwrap()),
        start_offset: CompTime(Rational::new(0, 1).unwrap()),
        transform: TransformGroup::default(),
        matte: None,
        parent: None,
        label: 0,
        volume_db: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        audio_only: false,
        audio_streams: Default::default(),
        adjustment: false,
        pitch_follows_speed: false,
        audio_routes: Default::default(),
        audio_gain_db: 0.0,
        automation: Default::default(),
        duck: None,
        retime: None,
        interpolation: Default::default(),
        parked_flow: None,
        grade_versions: None,
        graph_inputs: None,
        blend: Default::default(),
        masks: Vec::new(),
        paint: Vec::new(),
        puppet: None,
        effects: Vec::new(),
        styles: Vec::new(),
        switches: Switches::default(),
        extra: serde_json::Map::new(),
    };
    if let Some(c) = doc.comp_mut(comp) {
        c.layers.push(layer);
    }
}

pub(crate) fn push_comp(doc: &mut Document, name: &str, w: u32, h: u32) -> Uuid {
    let id = Uuid::now_v7();
    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id,
        name: name.into(),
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
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    id
}

































fn push_read_graph_comp(doc: &mut Document, item: Uuid, idle: Option<Uuid>) -> Uuid {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphNode};
    let id = push_comp(doc, "graph", 32, 32);
    let (read, out) = (Uuid::now_v7(), Uuid::now_v7());
    let mut nodes = vec![
        GraphNode::Read {
            id: read,
            item,
            custom_name: None,
        },
        GraphNode::Output { id: out },
    ];
    if let Some(spare) = idle {
        nodes.push(GraphNode::Read {
            id: Uuid::now_v7(),
            item: spare,
            custom_name: None,
        });
    }
    if let Some(c) = doc.comp_mut(id) {
        c.graph = Some(CompGraph {
            widths: Vec::new(),
            notes: Vec::new(),
            ties: Vec::new(),
            looks: Default::default(),
            nodes,
            edges: vec![GraphEdge {
                from: read,
                from_port: "output".into(),
                to: out,
                to_port: "input".into(),
            }],
            layout: Vec::new(),
            exposed: Vec::new(),
            groups: Vec::new(),
        });
    }
    id
}























































#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
use super::replay::resident_frames;

/// A footage fixture written into a directory of this test's own, and the
/// directory beside it — which the caller must keep alive, because dropping
/// it deletes the clip.
///
/// **Why it is not one shared directory.** These tests used a fixed path
/// under the system temp directory, so the clip was written once per
/// machine rather than once per run. But `tests_support::fixture` calls
/// ffmpeg with `-y`: two tests reaching it at the same moment — the suite's
/// own parallelism, or a second `cargo test` on the same machine — meant
/// one **truncating the file the other was decoding**, and a half-written
/// mp4 decodes to black. It failed as "footage renders black inside a held
/// precomp", which reads like a render bug and is not one. Every other call
/// site in the workspace already makes its own `TempDir`; these now do too,
/// and re-encoding two seconds of 320×240 is a fifth of a second.
fn footage_fixture() -> Option<(tempfile::TempDir, std::path::PathBuf)> {
    let dir = tempfile::tempdir().ok()?;
    let clip = lumit_media::index::tests_support::fixture(dir.path())?;
    Some((dir, clip))
}



fn graph_composition(w: u32, h: u32, graph: lumit_core::comp_graph::CompGraph) -> Composition {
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

fn graph_wire(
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

fn push_read_graph(doc: &mut Document, w: u32, h: u32, colour: LinearColour) -> Uuid {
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

fn push_valued_graph(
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

fn push_preset_graph(doc: &mut Document, w: u32, h: u32) -> lumit_core::model::EffectInstance {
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

fn particle_field(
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

fn points_driven_exposure(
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
fn cloned_lattice(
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



















fn matrix_top(doc: &mut Document, comp_id: Uuid, colour: LinearColour) -> (Uuid, Uuid) {
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "Top".into(),
        colour,
        width: 12,
        height: 10,
        extra: serde_json::Map::new(),
    }));
    let layer = matrix_layer("Top", LayerKind::Solid { def: solid }, 12, 10);
    let layer_id = layer.id;
    if let Some(comp) = doc.comp_mut(comp_id) {
        comp.layers.insert(0, layer);
    }
    (solid, layer_id)
}







fn matte_doc(
    w: u32,
    h: u32,
    red: LinearColour,
    blue: LinearColour,
    source: lumit_core::model::LayerInputSource,
) -> (Document, Uuid, u64) {
    let mut doc = Document::new();
    let red_solid = Uuid::now_v7();
    let blue_solid = Uuid::now_v7();
    for (id, name, colour, sw, sh) in [
        (red_solid, "Red", red, w, h),
        (blue_solid, "Blue", blue, 12u32, 12u32),
    ] {
        doc.items.push(ProjectItem::Solid(SolidDef {
            id,
            name: name.into(),
            colour,
            width: sw,
            height: sh,
            extra: serde_json::Map::new(),
        }));
    }
    let mut matte_layer = matrix_layer("Matte", LayerKind::Solid { def: blue_solid }, 12, 12);
    matte_layer.switches.visible = false;
    matte_layer
        .masks
        .push(lumit_core::mask::Mask::rectangle(0.0, 0.0, 6.0, 12.0));
    matte_layer
        .effects
        .push(lumit_core::fx::builtins::instantiate("invert").unwrap());
    let mut consumer = matrix_layer("Red", LayerKind::Solid { def: red_solid }, w, h);
    consumer.matte = Some(lumit_core::model::MatteRef {
        layer: matte_layer.id,
        channel: lumit_core::model::MatteChannel::Alpha,
        inverted: false,
        source,
    });
    let comp_id = Uuid::now_v7();
    let comp = Composition {
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        groups: Vec::new(),
        beat_grid: None,
        id: comp_id,
        name: "Scene".into(),
        width: w,
        height: h,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![consumer, matte_layer],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (doc, comp_id, 0)
}







mod neutral_export;

mod cache;
mod clip_shutter;
mod depths;
mod edges;
mod fixtures;
use fixtures::*;
use audio_driven::audio_driven_doc;
mod graph_host;
mod graph_time;
mod matrix;
mod motion;
mod particles;
mod playback;
mod scene;
mod sequence;
mod sound;
mod submission;

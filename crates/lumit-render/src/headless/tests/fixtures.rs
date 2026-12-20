use super::*;

pub(super) fn push_read_graph_comp(doc: &mut Document, item: Uuid, idle: Option<Uuid>) -> Uuid {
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

/// The comp of `the_preview_and_export_paths_agree_on_an_audio_driven_comp`
/// and its comp-mix twin: a solid whose Brightness is driven, through a
/// Remap, by an Audio level reading whichever of its three sources
/// (docs/impl/audio-nodes.md §3) `source` names: the composition's own
/// mix, the music layer, or one clip of it.
///
/// On Clip the music becomes a Sequence row of two half-second clips, so
/// the reading is one piece of the track and not the whole of it.
///
/// `None` when there is no FFmpeg to make a tone with, which is the row's
/// own skip.
pub(super) fn audio_driven_doc(source: u32) -> Option<(Document, Uuid)> {
    use lumit_core::fx::drivers::audio_level::{SOURCE_CLIP, SOURCE_THIS_COMP};
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};

    let dir = std::env::temp_dir().join("lumit-audio-driver-fixture");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let tone = lumit_media::index::tests_support::tone(&dir)?;

    let (cw, ch) = (32u32, 16u32);
    let (mut doc, comp_id, _) = matrix_base(cw, ch, LinearColour([0.2, 0.2, 0.2, 1.0]));

    let item = Uuid::now_v7();
    doc.items.push(ProjectItem::Footage(FootageItem {
        sequence: None,
        id: item,
        name: "tone.flac".into(),
        media: lumit_core::model::MediaRef {
            relative_path: "tone.flac".into(),
            absolute_path: tone.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    }));
    let mut music = matrix_layer("Music", LayerKind::Footage { item }, cw, ch);
    music.audio_only = true;
    let music_id = music.id;
    // Clip reads one piece of a row, so the row has to be made of pieces:
    // two half-second clips butt-cut, the first of which is the one the
    // frame at time nought sits inside.
    let mut first_clip = Uuid::now_v7();
    if source == SOURCE_CLIP {
        use lumit_core::sequence::{Clip, ClipSource};
        use lumit_core::time::Rational;
        let half = Rational::new(1, 2).expect("half a second");
        let clip =
            |at: Rational| Clip::new(ClipSource::Footage(item), Rational::ZERO, half, at, half);
        let (head, tail) = (clip(Rational::ZERO), clip(half));
        first_clip = head.id;
        music.kind = LayerKind::Sequence {
            clips: vec![head, tail],
        };
    }

    // Brightness on the solid, wired to the level of that music. The Remap
    // is what makes the level readable as a percentage: the whole track's
    // RMS is a fraction of one, and Brightness is a percentage.
    let brightness =
        lumit_core::fx::builtins::instantiate("brightness").expect("the catalogue knows it");
    let brightness_id = brightness.id;
    let mut level =
        lumit_core::fx::builtins::instantiate("audio_level").expect("the catalogue knows it");
    for p in &mut level.params {
        match p.id.as_str() {
            // This comp reads the mixer's whole sum, which here is that
            // same tone through the mixer rather than straight off the
            // file; the other two name what they narrow it to.
            "source" => p.value = lumit_core::model::EffectValue::Choice(source),
            "audio" => {
                p.value = lumit_core::model::EffectValue::Layer(
                    (source != SOURCE_THIS_COMP).then_some(music_id),
                );
            }
            "clip" => {
                p.value = lumit_core::model::EffectValue::Clip(
                    (source == SOURCE_CLIP).then_some(first_clip),
                );
            }
            _ => {}
        }
    }
    let level_id = level.id;
    let remap = lumit_core::fx::builtins::instantiate("remap").expect("the catalogue knows it");
    let remap_id = remap.id;

    let to_brightness = Edge {
        from: OutputRef::Driver {
            node: remap_id,
            port: "value".into(),
        },
        to: InputRef::Param {
            node: NodeRef::Effect(brightness_id),
            port: "brightness".into(),
        },
    };
    let graph = LayerGraph {
        out_unwired: false,
        nodes: vec![level, remap],
        edges: vec![
            Edge {
                from: OutputRef::Driver {
                    node: level_id,
                    port: "amplitude".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Driver(remap_id),
                    port: "value".into(),
                },
            },
            to_brightness,
        ],
        ..LayerGraph::default()
    };
    {
        let comp = doc.comp_mut(comp_id).expect("comp");
        comp.layers.push(music);
        comp.layers[0].effects = vec![brightness];
        comp.layers[0].graph = graph;
    }
    Some((doc, comp_id))
}

pub(super) fn matrix_layer(
    name: &str,
    kind: LayerKind,
    w: u32,
    h: u32,
) -> lumit_core::model::Layer {
    lumit_core::model::Layer {
        graph: Default::default(),
        markers: Vec::new(),
        id: Uuid::now_v7(),
        name: name.into(),
        kind,
        in_point: CompTime(Rational::new(0, 1).unwrap()),
        out_point: CompTime(Rational::new(5, 1).unwrap()),
        start_offset: CompTime(Rational::new(0, 1).unwrap()),
        transform: centred(w, h),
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
    }
}

pub(super) fn ramp(from: f64, to: f64, over_s: i64) -> Property {
    use lumit_core::anim::{Animation, Keyframe, SideInterp};
    Property {
        animation: Animation::Keyframed(vec![
            Keyframe {
                time: Rational::new(0, 1).unwrap(),
                value: from,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
            Keyframe {
                time: Rational::new(over_s, 1).unwrap(),
                value: to,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            },
        ]),
        extra: serde_json::Map::new(),
    }
}

pub(super) fn cards_scene(
    cards: &[([f32; 4], f64, f64, bool)],
    opacity: f64,
) -> (Arc<Document>, Uuid) {
    const ZOOM: f64 = 128.0;
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "Cards", 64, 64);
    let mut camera = matrix_layer(
        "Camera",
        LayerKind::Camera {
            zoom: Property::fixed(ZOOM),
            solve_link: None,
            correction_base: None,
            options: Default::default(),
        },
        64,
        64,
    );
    camera.transform.position_z = Property::fixed(-ZOOM);
    let mut layers = vec![camera];
    for &(colour, z, turn, half) in cards {
        let def = Uuid::now_v7();
        let width = if half { 16 } else { 32 };
        doc.items.push(ProjectItem::Solid(SolidDef {
            id: def,
            name: "Card".into(),
            colour: LinearColour(colour),
            width,
            height: 32,
            extra: serde_json::Map::new(),
        }));
        let mut card = matrix_layer("Card", LayerKind::Solid { def }, width, 32);
        card.switches.three_d = true;
        if half {
            card.transform.anchor_x = Property::fixed(0.0);
        }
        card.transform.opacity = Property::fixed(opacity);
        card.transform.position_x = Property::fixed(32.0);
        card.transform.position_y = Property::fixed(32.0);
        card.transform.position_z = Property::fixed(z);
        card.transform.rotation_y = Property::fixed(turn);
        layers.push(card);
    }
    doc.comp_mut(comp_id).unwrap().layers = layers;
    (Arc::new(doc), comp_id)
}

pub(super) fn still_item(
    doc: &mut Document,
    dir: &Path,
    bin: &str,
    name: &str,
    source: &str,
) -> Uuid {
    let path = dir.join(name);
    let wrote = std::process::Command::new(bin)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
        .args(["-frames:v", "1"])
        .arg(&path)
        .status()
        .is_ok_and(|s| s.success());
    assert!(wrote, "ffmpeg wrote {name}");
    let id = Uuid::now_v7();
    doc.items
        .push(ProjectItem::Footage(lumit_core::model::FootageItem {
            sequence: None,
            id,
            name: name.into(),
            media: lumit_core::model::MediaRef {
                relative_path: name.into(),
                absolute_path: path.to_string_lossy().into_owned(),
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
pub(super) fn footage_fixture() -> Option<(tempfile::TempDir, std::path::PathBuf)> {
    let dir = tempfile::tempdir().ok()?;
    let clip = lumit_media::index::tests_support::fixture(dir.path())?;
    Some((dir, clip))
}

pub(super) fn matrix_base(w: u32, h: u32, colour: LinearColour) -> (Document, Uuid, Uuid) {
    let mut doc = Document::new();
    let solid = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid,
        name: "Base".into(),
        colour,
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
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
        layers: vec![matrix_layer("Base", LayerKind::Solid { def: solid }, w, h)],
        markers: Vec::new(),
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    };
    doc.items.push(ProjectItem::Composition(comp.into()));
    (doc, comp_id, solid)
}

pub(super) fn matrix_top(doc: &mut Document, comp_id: Uuid, colour: LinearColour) -> (Uuid, Uuid) {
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

pub(super) fn matte_doc(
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

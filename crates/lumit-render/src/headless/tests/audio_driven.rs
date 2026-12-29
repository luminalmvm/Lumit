use super::*;

pub(super) fn audio_driven_doc(source: u32) -> Option<(tempfile::TempDir, Document, Uuid)> {
    use lumit_core::fx::drivers::audio_level::{SOURCE_CLIP, SOURCE_THIS_COMP};
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};

    let dir = tempfile::tempdir().expect("tone directory");
    let tone = lumit_media::index::tests_support::tone(dir.path())?;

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
            clips: vec![head, tail].into(),
        };
    }

    let brightness =
        lumit_core::fx::builtins::instantiate("brightness").expect("the catalogue knows it");
    let brightness_id = brightness.id;
    let mut level =
        lumit_core::fx::builtins::instantiate("audio_level").expect("the catalogue knows it");
    for p in &mut level.params {
        match p.id.as_str() {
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
    Some((dir, doc, comp_id))
}

#[test]
fn a_driven_parameter_reads_the_sound_from_every_source() {
    use lumit_core::fx::drivers::audio_level::{SOURCE_CLIP, SOURCE_LAYER, SOURCE_THIS_COMP};

    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };

    for source in [SOURCE_THIS_COMP, SOURCE_LAYER, SOURCE_CLIP] {
        let Some((_media, doc, comp_id)) = audio_driven_doc(source) else {
            eprintln!("no ffmpeg CLI: the audio-driven row is skipped");
            return;
        };
        let mut unwired = doc.clone();
        unwired.comp_mut(comp_id).expect("comp").layers[0]
            .graph
            .edges
            .pop();

        let (driven, _, _) = r
            .render_rgba(&std::sync::Arc::new(doc), comp_id, 0, 1.0)
            .expect("driven render");
        let (silent, _, _) = r
            .render_rgba(&std::sync::Arc::new(unwired), comp_id, 0, 1.0)
            .expect("unwired render");
        assert_ne!(
            driven, silent,
            "source {source}: the driver must actually read the sound - equal pixels \
             mean it read silence"
        );
    }
}

#[test]
fn a_time_wired_to_the_sound_shows_the_frame_it_says() {
    use lumit_core::fx::drivers::audio_level::SOURCE_THIS_COMP;
    use lumit_core::graph::InputRef;

    let Some((_media, mut wired, comp)) = audio_driven_doc(SOURCE_THIS_COMP) else {
        return;
    };
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let layer = &mut wired.comp_mut(comp).expect("comp").layers[0];
    let mut warp = lumit_core::fx::builtins::instantiate("timewarp").expect("the catalogue");
    warp.id = layer.effects[0].id;
    layer.effects = vec![warp];
    layer.transform.position_x = fixtures::ramp(-20.0, 40.0, 1);
    for edge in &mut layer.graph.edges {
        if let InputRef::Param { port, .. } = &mut edge.to {
            if port == "brightness" {
                *port = "speed".into();
            }
        }
    }
    let wired = std::sync::Arc::new(wired);
    let shown = wired.comp(comp).expect("comp");
    let frame = 20_u32;
    let t = f64::from(frame) / shown.frame_rate.fps();
    let context = std::sync::Arc::new(lumit_core::expression::ExpressionContext {
        layer: Some(shown.layers[0].id),
        ..(*lumit_core::model::comp_context(&wired, shown, t)).clone()
    });
    let tap = crate::audio_tap::DocumentAudio::new(&wired, shown, t);
    let (graph, warp) = (&shown.layers[0].graph, &shown.layers[0].effects[0]);
    let speed =
        lumit_core::fx::drivers::driven_param(graph, warp.id, "speed", (t, t), context, Some(&tap));
    let speed = speed.expect("the wire carries a number");
    let mut typed = (*wired).clone();
    let layer = &mut typed.comp_mut(comp).expect("comp").layers[0];
    layer.graph = Default::default();
    for p in layer.effects[0]
        .params
        .iter_mut()
        .filter(|p| p.id == "speed")
    {
        p.value = lumit_core::model::EffectValue::Float(Property::fixed(speed));
    }
    let mut picture = |doc: std::sync::Arc<Document>| {
        let shown = r.render_rgba(&doc, comp, u64::from(frame), 1.0);
        shown.expect("render").0
    };
    assert_ne!(speed, 0.0, "the sound was heard");
    assert!(
        picture(std::sync::Arc::clone(&wired)) == picture(std::sync::Arc::new(typed)),
        "speed {speed}"
    );
}

#[test]
fn clip_graph_reads_the_selected_sound_in_the_programme() {
    use lumit_core::comp_graph::{CompGraph, GraphEdge, GraphInput, GraphNode, InputKind};
    use lumit_core::fx::drivers::audio_level::SOURCE_CLIP;
    use lumit_core::sequence::{Clip, ClipSource};
    use lumit_core::time::Rational;

    let Some((_media, mut doc, host)) = audio_driven_doc(SOURCE_CLIP) else {
        return;
    };
    let mut renderer = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let row = &mut doc.comp_mut(host).expect("host").layers[0];
    let LayerKind::Solid { def } = row.kind else {
        panic!("solid fixture")
    };
    let brightness = row.effects.remove(0);
    let mut drivers = std::mem::take(&mut row.graph).nodes.into_iter();
    let level = drivers.next().expect("level");
    let remap = drivers.next().expect("remap");
    let mut graph = CompGraph::new_with_output();
    let out = graph.nodes[0].id();
    let input = Uuid::now_v7();
    let wire = |from, from_port: &str, to, to_port: &str| GraphEdge {
        from,
        from_port: from_port.into(),
        to,
        to_port: to_port.into(),
    };
    graph.edges = vec![
        wire(input, "output", brightness.id, "input"),
        wire(level.id, "amplitude", remap.id, "value"),
        wire(remap.id, "value", brightness.id, "brightness"),
        wire(brightness.id, "output", out, "input"),
    ];
    graph.nodes.extend([
        GraphNode::Input {
            id: input,
            input: GraphInput {
                id: "picture".into(),
                label: "Picture".into(),
                kind: InputKind::Picture,
                default: [0.0; 4],
                min: 0.0,
                max: 1.0,
                unit: lumit_core::fx::params::Unit::Raw,
                preview: None,
            },
        },
        GraphNode::Fx(level),
        GraphNode::Fx(remap),
        GraphNode::Fx(brightness),
    ]);
    let design = graph_composition(32, 16, graph.clone());
    let mut effect = lumit_core::fx::builtins::instantiate("node_graph").expect("node graph");
    lumit_core::fx::effects::node_graph::bind(&mut effect, design.id, &graph);
    let half = Rational::new(1, 2).expect("half second");
    let mut picture = Clip::new(
        ClipSource::Solid(def),
        Rational::ZERO,
        half,
        Rational::ZERO,
        half,
    );
    picture.effects.push(effect);
    row.kind = LayerKind::Sequence {
        clips: vec![picture].into(),
    };
    doc.items.push(ProjectItem::Composition(design.into()));

    let pixels = |renderer: &mut HeadlessRenderer, doc: &Document| {
        let doc = std::sync::Arc::new(doc.clone());
        let (export, w, h) = renderer.render_rgba(&doc, host, 0, 1.0).expect("export");
        let preview = renderer
            .render_preview(&doc, host, 0, crate::plan::Quality::default(), 1.0)
            .expect("preview");
        assert_eq!(preview, (export.clone(), w, h));
        export
    };
    let with_cue = pixels(&mut renderer, &doc);
    let LayerKind::Sequence { clips } = &mut doc.comp_mut(host).expect("host").layers[1].kind
    else {
        panic!("sound fixture")
    };
    clips[0].place_start = Rational::new(48240, 48000).expect("sample-accurate move");
    assert_ne!(with_cue, pixels(&mut renderer, &doc));
}

#[test]
fn export_mix_keeps_a_cue_five_milliseconds_after_the_picture_frame() {
    use lumit_core::fx::drivers::audio_level::SOURCE_CLIP;
    use lumit_core::time::Rational;
    let Some((_media, mut doc, host)) = audio_driven_doc(SOURCE_CLIP) else {
        return;
    };
    let LayerKind::Sequence { clips } = &mut doc.comp_mut(host).expect("host").layers[1].kind
    else {
        panic!("sound row")
    };
    clips.truncate(1);
    let mix = |doc: &Document| {
        let doc = std::sync::Arc::new(doc.clone());
        let comp = doc.comp(host).expect("host");
        let jobs = AudioJobsBuilder::folded().audio_jobs(&doc, comp);
        crate::mix::mixdown::mixdown(&doc, comp, jobs, 48000, 0.3, true, None, &mut |_| {})
    };
    let reference = mix(&doc);
    assert!(reference.iter().any(|s| s.abs() > 0.01));
    let rate = doc.comp(host).expect("host").frame_rate;
    let frame = rate.time_of_frame(2).expect("picture frame").0;
    let delay = frame
        .checked_add(Rational::new(240, 48000).expect("five ms"))
        .expect("cue time");
    let samples = (delay.to_f64() * 48000.0).round() as usize;
    let LayerKind::Sequence { clips } = &mut doc.comp_mut(host).expect("host").layers[1].kind
    else {
        panic!("sound row")
    };
    clips[0].place_start = delay;
    let shifted = mix(&doc);
    assert!(shifted[..samples * 2].iter().all(|s| s.abs() < 0.00001));
    let compare = 4096;
    assert!(shifted[samples * 2..samples * 2 + compare]
        .iter()
        .zip(&reference[..compare])
        .all(|(a, b)| (a - b).abs() < 0.00001));
}

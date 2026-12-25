use super::*;

/// **Sound inside a precomp reaches the comp that holds it.** A song sits
/// in comp A; comp B places A two seconds in. Rendering B's audio must find
/// the song, mapped into B's own time and carrying the Precomp layer's
/// Volume, because that is how a music bed usually arrives: laid down once
/// in a comp of its own and then placed, rather than dropped straight into
/// the comp being exported.
///
/// The walk recurses, so this is a guard rather than a repair — but a
/// silent export is the kind of fault nobody notices until the file is
/// somewhere else, and the mapping (not merely the presence) is what a
/// nested placement gets wrong.
///
/// The *Duck under* road end to end: a layer whose graph wires a constant
/// onto the Layer out's Volume socket gets a `driven` handle on its job,
/// and the bake then follows the chain instead of the keyframes — always
/// as an envelope, because a driven Volume follows the sound. An unwired
/// layer carries no handle and bakes exactly as before.
#[test]
fn a_duck_wire_overrides_the_volume_in_the_bake() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef, OUT_VOLUME_PORT};

    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    let comp = push_comp(&mut doc, "duck", 32, 32);
    push_layer(&mut doc, comp, LayerKind::Footage { item: song });

    let mut remap = lumit_core::fx::builtins::instantiate("remap").expect("catalogue");
    for p in &mut remap.params {
        if p.id == "out_low" || p.id == "out_high" {
            p.value = lumit_core::model::EffectValue::Float(Property::fixed(-40.0));
        }
    }
    let node = remap.id;
    if let Some(c) = doc.comp_mut(comp) {
        c.layers[0].graph = LayerGraph {
            out_unwired: false,
            edges: vec![Edge {
                from: OutputRef::Driver {
                    node,
                    port: "value".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Out,
                    port: OUT_VOLUME_PORT.id.to_owned(),
                },
            }],
            nodes: vec![remap],
            ..LayerGraph::default()
        };
    }

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, song);
    let c = doc.comp(comp).expect("comp").clone();
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &c);
    assert_eq!(jobs.len(), 1);
    let job = &jobs[0];
    let driven = job.driven.as_ref().expect("the wire rides the job");
    assert_eq!(driven.db_at(0.5), Some(-40.0));

    let (gain, envelope) = crate::mix::bake::volume_bake(job, 0, 48_000, 48_000);
    assert_eq!(gain, [1.0, 1.0], "driven is always an envelope");
    let envelope = envelope.expect("driven is always an envelope");
    let want = lumit_audio::mix::db_to_gain(-40.0);
    assert!(
        envelope
            .points
            .iter()
            .all(|p| (p[0] - want).abs() < 1e-6 && (p[1] - want).abs() < 1e-6),
        "the chain's decibels are the bake's gain"
    );

    let mut plain = doc;
    if let Some(c) = plain.comp_mut(comp) {
        c.layers[0].graph = LayerGraph::default();
    }
    let c = plain.comp(comp).expect("comp").clone();
    let jobs = builder.audio_jobs(&Arc::new(plain), &c);
    assert!(jobs[0].driven.is_none(), "no wire, no handle");
    let (gain, envelope) = crate::mix::bake::volume_bake(&jobs[0], 0, 48_000, 48_000);
    assert_eq!(envelope, None);
    assert_eq!(gain, [1.0, 1.0], "0 dB unity, straight off the keyframes");
}

#[test]
fn a_level_wired_into_an_audio_effect_is_heard() {
    use lumit_core::graph::{Edge, InputRef, LayerGraph, NodeRef, OutputRef};
    let source = lumit_core::fx::drivers::audio_level::SOURCE_LAYER;
    let Some((_dir, doc, comp)) = audio_driven_doc(source) else {
        return;
    };
    let holder = doc.comp(comp).expect("comp").layers.iter();
    let holder = holder.clone().find(|l| !l.graph.nodes.is_empty());
    let holder = holder.expect("the driven layer");
    let level = holder.graph.nodes[0].clone();
    let gain = lumit_core::fx::builtins::instantiate("audio_gain").expect("catalogue");
    let chain = crate::mix::jobs::AudioChain {
        comp,
        layer: holder.id,
        graph: LayerGraph {
            edges: vec![Edge {
                from: OutputRef::Driver {
                    node: level.id,
                    port: "amplitude".into(),
                },
                to: InputRef::Param {
                    node: NodeRef::Effect(gain.id),
                    port: "gain".into(),
                },
            }],
            nodes: vec![level],
            ..LayerGraph::default()
        },
        effects: vec![gain],
        offset_s: 0.0,
        base_s: 0.0,
        clock_s: 0.0,
        jobs: Default::default(),
        doc: Arc::new(doc.clone()),
    };
    let dry = vec![0.5f32; 48_000];
    let (wet, _) = crate::mix::bake::chain_bake(&chain, &dry, 0, 48_000, true).expect("a rack");
    assert!(wet[24_000] > 0.501, "{}", wet[24_000]);
}

/// No media fixture: the has-audio probe is a cache, so seeding it says
/// "this item has sound" without a file on disk.
#[test]
fn audio_inside_a_precomp_reaches_the_comp_that_holds_it() {
    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    let inner = push_comp(&mut doc, "A", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item: song });
    let outer = push_comp(&mut doc, "B", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    if let Some(c) = doc.comp_mut(outer) {
        let layer = &mut c.layers[0];
        layer.start_offset = CompTime(Rational::new(2, 1).unwrap());
        layer.volume_db = lumit_core::anim::Property::fixed(-6.0);
    }

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, song);
    let comp = doc.comp(outer).unwrap().clone();
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &comp);

    assert_eq!(jobs.len(), 1, "the song inside the precomp must be heard");
    let job = &jobs[0];
    assert_eq!(job.item, song);
    // A's layer spans 0..5 in A's time, which is 2..7 in B's — clipped to
    // where the Precomp layer itself plays, 0..5.
    assert!((job.in_s - 2.0).abs() < 1e-9, "in_s was {}", job.in_s);
    assert!((job.out_s - 5.0).abs() < 1e-9, "out_s was {}", job.out_s);
    assert!(
        (job.offset_s - 2.0).abs() < 1e-9,
        "the source starts where A was placed, got {}",
        job.offset_s
    );
    assert_eq!(
        job.carriers.len(),
        1,
        "the Precomp layer's Volume rides on the job"
    );
    assert!((job.carriers[0].volume.value_at(0.0) - -6.0).abs() < 1e-9);
    assert_eq!(
        job.layer, comp.layers[0].id,
        "the mixer strip is B's own Precomp row, not the footage layer \
         hidden inside A — the desk draws the comp in front of you"
    );
}

/// **A Sequence layer sounds through its clips, and a join is a
/// crossfade**.
///
/// Three clips on one row: two butted end to end (a hard cut, no ramps at
/// all) and a third laid over the second by half a second, which gives the
/// outgoing clip a half-second tail and the incoming one a matching head.
/// Each ramp belongs to its own clip, so sliding one would move its ramp
/// with it.
#[test]
fn a_sequence_layers_clips_sound_and_a_join_crossfades() {
    use lumit_core::sequence::{Clip, ClipSource};
    let r = |n: i64, d: i64| Rational::new(n, d).expect("rational");
    let mut doc = Document::new();
    let shot = push_footage_item(&mut doc, "shot.mp4");
    let comp = push_comp(&mut doc, "cut", 32, 32);
    let clip = |start: Rational, dur: Rational, src_in: Rational| {
        let out = src_in.checked_add(dur).expect("out");
        Clip::new(ClipSource::Footage(shot), src_in, out, start, dur)
    };
    push_layer(
        &mut doc,
        comp,
        LayerKind::Sequence {
            clips: vec![
                clip(r(0, 1), r(1, 1), r(0, 1)),
                clip(r(1, 1), r(1, 1), r(2, 1)),
                clip(r(3, 2), r(1, 1), r(4, 1)),
            ]
            .into(),
        },
    );

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, shot);
    let c = doc.comp(comp).expect("comp").clone();
    assert!(
        builder.layer_has_audio(&Arc::new(doc.clone()), &c.layers[0]),
        "a Sequence row whose clips carry sound wears a mute switch"
    );
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &c);
    assert_eq!(jobs.len(), 3, "every sounding clip is its own job");

    // Each clip's source sample 0 sits at its own start less its trim, so
    // the moment the picture shows is the moment that is heard.
    let offsets: Vec<f64> = jobs.iter().map(|j| j.offset_s).collect();
    assert!((offsets[0] - 0.0).abs() < 1e-9);
    assert!((offsets[1] - -1.0).abs() < 1e-9, "1 s start, 2 s trim in");
    assert!((offsets[2] - -2.5).abs() < 1e-9);

    assert_eq!(jobs[0].fade, None, "no neighbour overlap, no ramp");
    let out = jobs[1].fade.clone().expect("the outgoing clip fades out");
    assert!((out.tail_s - 0.5).abs() < 1e-9);
    assert_eq!(out.head_s, 0.0, "its own head butts the first clip");
    let into = jobs[2].fade.clone().expect("the incoming clip fades in");
    assert!((into.head_s - 0.5).abs() < 1e-9);
    assert_eq!(into.tail_s, 0.0);
    for n in 0..=5 {
        let t = 1.5 + f64::from(n) / 10.0;
        let (a, b) = (out.gain_at(t), into.gain_at(t));
        assert!((a * a + b * b - 1.0).abs() < 1e-5, "t={t}: not equal power");
    }

    if let Some(c) = doc.comp_mut(comp) {
        if let LayerKind::Sequence { clips } = &mut c.layers[0].kind {
            clips[0].retime = Some(lumit_core::anim::Property::fixed(0.0));
        }
    }
    let c = doc.comp(comp).expect("comp").clone();
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &c);
    assert_eq!(jobs.len(), 3, "the retimed clip stays in the mix");
    let retimed = jobs[0].retime.as_ref().expect("it plays through its map");
    assert_eq!(retimed.held, Some((0.0, 1.0)), "inside its trim");
}

/// **A clip whose source is a composition is heard.** The comp's own mix
/// plays over the clip's span from the clip's trim, filed under the
/// clip's row, and the clip's fade and level reach the bake. It used to
/// be skipped, so a clip turned into a composition fell silent.
#[test]
fn a_composition_clip_sounds_over_its_span_through_its_fade_and_gain() {
    use lumit_core::sequence::{Clip, ClipSource, Fade, FadeShape};
    let r = |n: i64, d: i64| Rational::new(n, d).expect("rational");
    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    let inner = push_comp(&mut doc, "A", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item: song });
    let outer = push_comp(&mut doc, "cut", 32, 32);
    let mut clip = Clip::new(ClipSource::Comp(inner), r(1, 1), r(3, 1), r(3, 1), r(2, 1));
    clip.gain_db = lumit_core::anim::Property::fixed(-6.0);
    clip.fade_in = Fade {
        seconds: r(1, 2),
        shape: FadeShape::Linear,
    };
    push_layer(
        &mut doc,
        outer,
        LayerKind::Sequence {
            clips: vec![clip].into(),
        },
    );

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, song);
    let comp = doc.comp(outer).expect("comp").clone();
    assert!(
        builder.layer_has_audio(&Arc::new(doc.clone()), &comp.layers[0]),
        "a row whose composition clip carries sound wears a mute switch"
    );
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &comp);
    assert_eq!(jobs.len(), 1, "the song inside the clip's comp is heard");
    let job = &jobs[0];
    assert_eq!((job.item, job.layer), (song, comp.layers[0].id));
    assert!((job.in_s - 3.0).abs() < 1e-9, "in_s was {}", job.in_s);
    assert!((job.out_s - 5.0).abs() < 1e-9, "out_s was {}", job.out_s);
    assert!(
        (job.offset_s - 2.0).abs() < 1e-9,
        "A's second 1 is heard at 3, so its start sits at 2, got {}",
        job.offset_s
    );

    let (_, envelope) = crate::mix::bake::volume_bake(job, 3 * 48_000, 2 * 48_000, 48_000);
    let envelope = envelope.expect("a fade is an envelope");
    let level = lumit_audio::mix::db_to_gain(-6.0);
    for (point, want) in [(0, 0.0), (25, 0.5 * level), (50, level), (150, level)] {
        let got = envelope.points[point][0];
        assert!((got - want).abs() < 1e-4, "point {point}: {got} for {want}");
    }
}

/// **A clip carries a rack of its own, and each fx switch drops one
/// chain** (plan 4, docs/impl/audio-timeline.md §4).
///
/// The clip's chain counts from the clip's own start, so a parameter keyed
/// on it is read from there and rides with the clip when it is slid. The
/// layer's fx switch reaches the mix from this version on: a project saved
/// with it off on a layer carrying an audio plugin bakes without that
/// plugin.
#[test]
fn a_clip_has_its_own_chain_and_each_fx_switch_drops_one() {
    use lumit_core::sequence::{Clip, ClipSource};
    let r = |n: i64, d: i64| Rational::new(n, d).expect("rational");
    let mut doc = Document::new();
    let shot = push_footage_item(&mut doc, "shot.mp4");
    let comp = push_comp(&mut doc, "rack", 32, 32);
    let mut only = Clip::new(
        ClipSource::Footage(shot),
        r(0, 1),
        r(1, 1),
        r(1, 1),
        r(1, 1),
    );
    only.effects = vec![lumit_core::fx::builtins::instantiate("blur").expect("a blur exists")];
    push_layer(
        &mut doc,
        comp,
        LayerKind::Sequence {
            clips: vec![only].into(),
        },
    );
    if let Some(ProjectItem::Composition(c)) = doc.item_mut(comp) {
        let c = std::sync::Arc::make_mut(c);
        c.layers[0].effects = vec![lumit_core::fx::builtins::instantiate("blur").expect("blur")];
    }

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, shot);
    let chains = |doc: &Document, builder: &mut AudioJobsBuilder| {
        let c = doc.comp(comp).expect("comp").clone();
        let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &c);
        assert_eq!(jobs.len(), 1);
        (
            jobs[0].clip_chain.clone(),
            jobs[0].chain.clone(),
            jobs[0].offset_s,
        )
    };

    let (clip_chain, layer_chain, _) = chains(&doc, &mut builder);
    let clip_chain = clip_chain.expect("the clip's own rack");
    assert!(layer_chain.is_some(), "and the row's beside it");
    assert!(
        (clip_chain.offset_s - 1.0).abs() < 1e-9,
        "the clip's chain counts from the clip's start, not the row's"
    );

    if let Some(c) = doc.comp_mut(comp) {
        if let LayerKind::Sequence { clips } = &mut c.layers[0].kind {
            clips[0] = clips[0].slide(r(1, 1)).expect("a slide along the row");
        }
    }
    let (slid, _, _) = chains(&doc, &mut builder);
    assert!((slid.expect("still a rack").offset_s - 2.0).abs() < 1e-9);

    if let Some(c) = doc.comp_mut(comp) {
        if let LayerKind::Sequence { clips } = &mut c.layers[0].kind {
            clips[0].fx = false;
        }
    }
    let (clip_chain, layer_chain, _) = chains(&doc, &mut builder);
    assert!(clip_chain.is_none(), "the clip's rack is bypassed");
    assert!(layer_chain.is_some(), "the row's is not");

    if let Some(c) = doc.comp_mut(comp) {
        c.layers[0].switches.fx = false;
        if let LayerKind::Sequence { clips } = &mut c.layers[0].kind {
            clips[0].fx = true;
        }
    }
    let (clip_chain, layer_chain, _) = chains(&doc, &mut builder);
    assert!(clip_chain.is_some(), "the clip's rack still runs");
    assert!(
        layer_chain.is_none(),
        "the fx switch reaches the audio path now"
    );

    if let Some(c) = doc.comp_mut(comp) {
        if let LayerKind::Sequence { clips } = &mut c.layers[0].kind {
            clips[0].fx = false;
        }
    }
    let (clip_chain, layer_chain, _) = chains(&doc, &mut builder);
    assert!(clip_chain.is_none() && layer_chain.is_none());
}

/// **A graph's Read of footage mixes as a footage layer does**
/// (docs/impl/node-graph-comp.md §5.10). A node graph has no layers, so
/// without the graph arm it exported in silence: the song was in the
/// picture and not in the file.
///
/// Three claims at once: the Read is heard at unity, a Read outside the
/// Output's cone is not heard at all, and a Precomp layer of the graph
/// carries the sound down at its own Volume, exactly as it carries a layer
/// comp's.
#[test]
fn a_node_graphs_read_of_footage_reaches_the_mix() {
    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    let spare = push_footage_item(&mut doc, "unused.wav");
    let graph = push_read_graph_comp(&mut doc, song, Some(spare));
    seed_has_audio(&doc, song);
    seed_has_audio(&doc, spare);

    let mut builder = AudioJobsBuilder::new();
    let g = doc.comp(graph).unwrap().clone();
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &g);
    assert_eq!(
        jobs.len(),
        1,
        "the wired Read sounds and the idle one does not"
    );
    assert_eq!(jobs[0].item, song);
    assert!(
        jobs[0].carriers.is_empty(),
        "a Read box has no Volume of its own, so it mixes at unity"
    );
    assert!((jobs[0].volume.value_at(0.0) - 0.0).abs() < 1e-9);

    let outer = push_comp(&mut doc, "edit", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: graph });
    if let Some(c) = doc.comp_mut(outer) {
        c.layers[0].volume_db = lumit_core::anim::Property::fixed(-6.0);
    }
    let o = doc.comp(outer).unwrap().clone();
    let carried = builder.audio_jobs(&Arc::new(doc.clone()), &o);
    assert_eq!(carried.len(), 1, "the graph's sound reaches the comp above");
    assert_eq!(carried[0].carriers.len(), 1);
    assert!((carried[0].carriers[0].volume.value_at(0.0) - -6.0).abs() < 1e-9);
    assert_eq!(
        carried[0].layer, o.layers[0].id,
        "the strip is the row the mixer draws, which is the Precomp layer"
    );
    // The Beats panel and the Audio level driver both read this list, so a
    // non-empty answer is what makes both of them work on a graph.
    assert!(!builder.audio_jobs(&Arc::new(doc.clone()), &g).is_empty());
}

#[test]
fn an_expression_on_a_retime_moves_the_sound_as_it_moves_the_picture() {
    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    let inner = push_comp(&mut doc, "A", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item: song });
    if let Some(c) = doc.comp_mut(inner) {
        c.layers[0].start_offset = CompTime(Rational::new(1, 1).unwrap());
        c.layers[0].retime = Some(lumit_core::anim::Property {
            animation: lumit_core::anim::Animation::Expression("time * 0.5".into()),
            extra: Default::default(),
        });
    }
    let outer = push_comp(&mut doc, "B", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    if let Some(c) = doc.comp_mut(outer) {
        c.layers[0].start_offset = CompTime(Rational::new(2, 1).unwrap());
    }

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, song);
    let comp = doc.comp(outer).unwrap().clone();
    let jobs = builder.audio_jobs(&Arc::new(doc.clone()), &comp);
    let retimed = jobs[0].retime.as_deref().expect("the layer is retimed");
    let layer = &doc.comp(inner).unwrap().layers[0];
    for t in [3.0, 4.0, 4.5] {
        let shown = layer.source_time_at(t - 3.0);
        assert!((shown - (t - 2.0) * 0.5).abs() < 1e-9);
        let (lo, hi) = crate::mix::jobs::retimed_reach(retimed, (t, t)).unwrap();
        let heard = (lo + hi) / 2.0;
        assert!((heard - shown).abs() < 1e-9, "{heard} heard, {shown} shown");
    }
}

#[test]
fn a_file_saved_again_with_sound_is_heard() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.mov");
    std::fs::write(&path, b"a file still being written").unwrap();
    let mut doc = Document::new();
    let shot = push_footage_item(&mut doc, &path.to_string_lossy());
    let heard = || AudioJobsBuilder::new().item_audio_streams(shot, &path);
    assert_eq!(heard(), 0);

    let data = [0u8; 9600];
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(&path, wav).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(600));
    assert_eq!(heard(), 1);
}

#[test]
fn a_template_copy_sounds_as_the_clip_put_in_it() {
    use lumit_core::fx::effects::template as values;
    use lumit_core::template::{Control, ControlKind, Fit, Picture, Target, Template, Value};
    let mut doc = Document::new();
    let silent = push_footage_item(&mut doc, "holder.png");
    let clip = push_footage_item(&mut doc, "clip.mp4");
    let inner = push_comp(&mut doc, "Card", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item: silent });
    let slot = doc.comp(inner).expect("comp").layers[0].id;
    let frame = (32, 32);
    let control = Control::new(
        "video".into(),
        "Video".into(),
        ControlKind::Footage,
        Target::Source { layer: slot, frame },
    );
    let template = Template {
        controls: vec![control.clone()],
        ..Template::default()
    };
    let card = doc.comp_mut(inner).expect("comp");
    card.set_template(Some(&template));
    let mut inst = values::instance_for(inner, &template);
    let picture = Picture {
        item: clip,
        size: frame,
        fit: Fit::Fill,
    };
    assert!(values::set_value(
        &mut inst,
        &control,
        &Value::Picture(picture)
    ));
    let outer = push_comp(&mut doc, "Film", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    doc.comp_mut(outer).expect("comp").layers[0].graph_inputs = Some(inst);

    let mut builder = AudioJobsBuilder::new();
    seed_has_audio(&doc, clip);
    let doc = Arc::new(doc);
    let film = doc.comp(outer).expect("comp");
    let heard = builder.audio_jobs(&doc, film);
    assert_eq!(heard.len(), 1, "the clip put in the first copy is heard");
    let rows = [&film.layers[0], &film.layers[1]];
    let switches = rows.map(|layer| builder.layer_has_audio(&doc, layer));
    assert_eq!(switches, [true, false], "only that copy has a mute switch");
}

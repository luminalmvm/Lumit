use lumit_audio::stream::Source;
use lumit_core::fx::audio_chain::AudioProcessor;
use lumit_core::fx::catalogue::BUILTIN_DEFS;
use lumit_core::fx::params::ParamId;
use lumit_core::fx::registry::installed::{AudioPlugin, Plugins};
use lumit_core::fx::registry::AudioOpenContext;
use lumit_core::fx::schema::{MatteRole, PluginSchema};
use lumit_core::model::Document;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use uuid::Uuid;

use super::bake::{job_bake, volume_bake};
use super::jobs::{AudioChain, AudioJob, Carrier, ClipFade, ExpressionScope};
use super::mixdown::{audio_samples_through, mixdown_prepared};
use crate::headless::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};
use crate::headless::AudioJobsBuilder;
use lumit_core::model::LayerKind;

mod nested;
mod seek;

#[test]
fn a_clip_that_is_not_playing_is_not_decoded() {
    let mut late = racked_job(None, None);
    (late.in_s, late.out_s) = (5.0, 6.0);
    let mut now = racked_job(None, None);
    (now.in_s, now.out_s) = (0.0, 6.0);
    let asked = std::cell::RefCell::new(Vec::new());
    let pieces = super::window::pieces(&[&late, &now], 48_000, 48_960, 48_000, &|job| {
        asked.borrow_mut().push(job.in_s);
        Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
            rate: 48_000,
            samples: vec![0.0; 48_000 * 12],
        }))
    });
    assert_eq!((pieces.len(), asked.into_inner()), (1, vec![0.0]));
}

#[test]
fn volume_bake_static_gain_and_animated_envelope() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::time::Rational;
    let job = |volume: Property, offset_s: f64| AudioJob {
        child: None,
        item: uuid::Uuid::nil(),
        layer: uuid::Uuid::nil(),
        clip: None,
        sound: lumit_media::audio::SoundSource::file(PathBuf::new()),
        in_s: 0.0,
        out_s: 10.0,
        offset_s,
        volume,
        pan: Property::zero(),
        carriers: Vec::new(),
        fade: None,
        driven: None,
        chain: None,
        clip_chain: None,
        retime: None,
        scope: None,
    };
    let (g, env) = volume_bake(&job(Property::fixed(-6.0), 0.0), 0, 48_000, 48_000);
    assert!(env.is_none(), "static volume needs no envelope");
    assert!((g[0] - 0.501_19).abs() < 1e-3);
    assert!((g[1] - g[0]).abs() < 1e-9, "centred: both channels alike");

    let key = |t: i64, v: f64| Keyframe {
        time: Rational::new(t, 1).unwrap(),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let fade = Property {
        animation: Animation::Keyframed(vec![key(0, 0.0), key(1, -100.0)]),
        extra: serde_json::Map::new(),
    };
    let (g, env) = volume_bake(&job(fade.clone(), 1.0), 48_000, 48_000, 48_000);
    assert_eq!(g, [1.0, 1.0]);
    let env = env.unwrap();
    assert!(
        (env.gain_at(0)[0] - 1.0).abs() < 1e-6,
        "fade starts at unity"
    );
    assert!(
        env.gain_at(0)[0] > env.gain_at(24_000)[0]
            && env.gain_at(24_000)[0] > env.gain_at(47_500)[0],
        "the fade descends"
    );
    assert_eq!(
        env.gain_at(48_000),
        [0.0, 0.0],
        "the −inf knee lands at silence"
    );

    let mut carried = job(Property::fixed(-6.0), 0.0);
    carried.carriers = vec![Carrier {
        volume: Property::fixed(-6.0),
        pan: Property::zero(),
        offset_s: 0.0,
        fade: None,
        driven: None,
        chain: None,
        retime: None,
        scope: None,
    }];
    let (g, env) = volume_bake(&carried, 0, 48_000, 48_000);
    assert!(env.is_none());
    assert!(
        (g[0] - 0.251_19).abs() < 1e-3,
        "gains multiply through the chain"
    );
    let mut fading_carrier = job(Property::fixed(0.0), 0.0);
    fading_carrier.carriers = vec![Carrier {
        volume: fade,
        pan: Property::zero(),
        offset_s: 0.0,
        fade: None,
        driven: None,
        chain: None,
        retime: None,
        scope: None,
    }];
    let (_, env) = volume_bake(&fading_carrier, 0, 48_000, 48_000);
    assert!(env.is_some(), "an animated carrier forces the envelope");

    let mut right = job(Property::fixed(0.0), 0.0);
    right.pan = Property::fixed(lumit_audio::mix::PAN_FULL);
    let (g, env) = volume_bake(&right, 0, 48_000, 48_000);
    assert!(env.is_none(), "a static pan needs no envelope either");
    assert!(g[0].abs() < 1e-6, "nothing left of a hard-right layer");
    assert!((g[1] - std::f32::consts::SQRT_2).abs() < 1e-5);

    let mut opposed = job(Property::fixed(0.0), 0.0);
    opposed.pan = Property::fixed(-lumit_audio::mix::PAN_FULL);
    opposed.carriers = vec![Carrier {
        volume: Property::zero(),
        pan: Property::fixed(lumit_audio::mix::PAN_FULL),
        offset_s: 0.0,
        fade: None,
        driven: None,
        chain: None,
        retime: None,
        scope: None,
    }];
    let (g, _) = volume_bake(&opposed, 0, 48_000, 48_000);
    assert!(
        g[0].abs() < 1e-6 && g[1].abs() < 1e-6,
        "hard left inside a hard-right precomp leaves nothing on either side"
    );

    let mut sweeping = job(Property::fixed(0.0), 0.0);
    sweeping.pan = Property {
        animation: Animation::Keyframed(vec![key(0, -100.0), key(1, 100.0)]),
        extra: serde_json::Map::new(),
    };
    let (_, env) = volume_bake(&sweeping, 0, 48_000, 48_000);
    let env = env.expect("an animated pan forces the envelope");
    assert!(env.gain_at(0)[0] > env.gain_at(0)[1], "starts on the left");
    assert!(
        env.gain_at(47_000)[1] > env.gain_at(47_000)[0],
        "and ends on the right"
    );

    let mut driven = job(Property::zero(), 1.0);
    driven
        .volume
        .set_animation(Animation::Expression("-100.0 * time".into()));
    driven.scope = Some(Arc::new(ExpressionScope {
        doc: Arc::new(Document::new()),
        comp: Uuid::nil(),
        layer: Uuid::nil(),
        base_s: 1.0,
    }));
    let (_, env) = volume_bake(&driven, 48_000, 48_000, 48_000);
    let env = env.expect("an expression on the Volume forces the envelope");
    assert!(
        (env.gain_at(0)[0] - 1.0).abs() < 1e-3,
        "unity at comp time 0"
    );
    assert_eq!(env.gain_at(48_000), [0.0, 0.0], "silent a second later");
}

/// **Preview and export hear the same mix**, with a pan sweep and
/// a clip crossfade ramp on it — the two later additions to the gain
/// stage.
///
/// One job, one bake, and then the two mixers that exist: the exporter's
/// `mix_stereo_at` over a `PlacedAudio`, and playback's `MixPlan` over the
/// `PlacedClip` the bridge builds from the same bake. They are different
/// loops — one writes a whole buffer, one answers a frame at a time from
/// the realtime callback — so "they agree" is a claim that has to be
/// checked rather than assumed.
#[test]
fn a_panned_and_faded_clip_mixes_the_same_in_both_paths() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::time::Rational;
    use std::sync::Arc;

    let rate = 48_000u32;
    let frames = rate as usize;
    // A source that is not symmetrical, so a pan that swapped the channels
    // would be caught rather than looking identical.
    let samples: Vec<f32> = (0..frames)
        .flat_map(|n| {
            let t = n as f32 / frames as f32;
            [0.6 * (t * 9.0).sin(), 0.4 * (t * 5.0).cos()]
        })
        .collect();

    let key = |t: i64, v: f64| Keyframe {
        time: Rational::new(t, 1).expect("time"),
        value: v,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let job = AudioJob {
        child: None,
        item: uuid::Uuid::nil(),
        layer: uuid::Uuid::nil(),
        clip: None,
        sound: lumit_media::audio::SoundSource::file(PathBuf::new()),
        in_s: 0.0,
        out_s: 1.0,
        offset_s: 0.0,
        volume: Property::fixed(-3.0),
        pan: Property {
            animation: Animation::Keyframed(vec![key(0, -100.0), key(1, 100.0)]),
            extra: serde_json::Map::new(),
        },
        carriers: Vec::new(),
        fade: Some(ClipFade {
            start_s: 0.0,
            head_s: 0.25,
            head_shape: lumit_core::sequence::FadeShape::custom(0.001, 1.0, 0.5, 1.0),
            end_s: 1.0,
            tail_s: 0.0,
            ..Default::default()
        }),
        driven: None,
        chain: None,
        clip_chain: None,
        retime: None,
        scope: None,
    };

    let (gain, envelope) = volume_bake(&job, 0, frames, rate);
    let steep = job.fade.as_ref().expect("a fade");
    let flat = |t: f64| {
        let lr = lumit_audio::mix::pan_gains(job.pan.value_at(t));
        lr.map(|g| f64::from(g * lumit_audio::mix::db_to_gain(-3.0)))
    };
    let env = envelope.as_ref().expect("an envelope");
    for i in [1usize, 7, 24, 120, 479] {
        let (t, frac) = (i as f64 / f64::from(rate), i as f64 / 480.0);
        let (a, b) = (flat(0.0), flat(0.01));
        let ramp = steep.ramp_at(t);
        for c in 0..2 {
            let want = (a[c] + (b[c] - a[c]) * frac) * ramp;
            assert!(
                (f64::from(env.gain_at(i)[c]) - want).abs() < 1e-5,
                "sample {i}: a fade is read at every sample, {} for {want}",
                env.gain_at(i)[c]
            );
        }
    }
    let envelope = envelope.expect("a sweep and a ramp both force the envelope");
    let baked = lumit_audio::mix::mix_stereo_at(
        &[lumit_audio::mix::PlacedAudio {
            start_frame: 0,
            samples: &samples,
            gain,
            envelope: Some(envelope.clone()),
        }],
        frames,
        1.0,
    );
    let plan = lumit_audio::plan::MixPlan::single(
        vec![lumit_audio::plan::PlacedClip {
            source: Source::whole(Arc::new(lumit_media::audio::AudioBuffer {
                rate,
                samples: samples.clone(),
            })),
            start_frame: 0,
            src_start: 0,
            len: frames,
            gain,
            envelope: Some(Arc::new(envelope)),
            node: 0,
            silent: false,
        }],
        frames,
    );
    for i in (0..frames).step_by(97) {
        let (l, r) = plan.frame_at(i);
        assert!(
            (l - baked[i * 2]).abs() < 1e-6 && (r - baked[i * 2 + 1]).abs() < 1e-6,
            "frame {i}: playback ({l}, {r}) vs export ({}, {})",
            baked[i * 2],
            baked[i * 2 + 1]
        );
    }

    // And the mix really is doing both things, so the agreement above is
    // not two paths agreeing on having ignored them.
    assert!(
        baked[0].abs() < 1e-4 && baked[1].abs() < 1e-4,
        "the head ramp starts from silence"
    );
    let quarter = frames / 4;
    let (l0, r0) = plan.frame_at(quarter);
    let (l1, r1) = plan.frame_at(frames - 2);
    assert!(
        l0.abs() > r0.abs() && r1.abs() > l1.abs(),
        "the sweep starts on the left and ends on the right"
    );
    let plan = Arc::new(plan);
    let whole = super::render::render(Arc::clone(&plan), rate, true, &mut |_| {});
    compare_export_range(plan, rate, &whole, 12513);
}

fn compare_export_range(
    plan: Arc<lumit_audio::plan::MixPlan>,
    rate: u32,
    whole: &[f32],
    first: usize,
) {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let frames = whole.len() / 2;
    let size = frames - first + 201;
    let mut run = super::render::MixRange::new(plan, rate, true, first, size);
    let mut slice = Vec::new();
    for through in (0..size).step_by(1601).chain([size]) {
        while let Some(block) = run.read(through, &stop).expect("range mix") {
            slice.extend_from_slice(block);
        }
        assert_eq!(slice.len(), through * 2);
    }
    assert!(slice[..(frames - first) * 2] == whole[first * 2..]);
    assert!(slice[(frames - first) * 2..]
        .iter()
        .all(|sample| *sample == 0.0));
}

#[test]
fn audio_samples_through_never_drifts() {
    let (fps, rate) = (60.0, 48_000u32);
    assert_eq!(audio_samples_through(1, fps, rate), 800);
    assert_eq!(audio_samples_through(300, fps, rate), 240_000);
    let fps = 30_000.0 / 1001.0;
    let mut prev = 0;
    for n in 1..=1000 {
        let now = audio_samples_through(n, fps, rate);
        let chunk = now - prev;
        assert!((1601..=1602).contains(&chunk), "frame {n} chunk {chunk}");
        let exact = n as f64 / fps * 48_000.0;
        assert!((now as f64 - exact).abs() <= 0.5, "frame {n} drifted");
        prev = now;
    }
    assert_eq!(audio_samples_through(100, 0.0, rate), 0);
}

/// One built-in audio effect on a rack of its own, with `over` written
/// into its rows.
///
/// A chain with no wires in it, so the document and the two ids are never
/// read: `bake_values` only builds an expression context for a parameter a
/// wire feeds.
fn audio_rack(match_name: &str, over: &[(&str, f64)]) -> Arc<AudioChain> {
    rack_of(vec![audio_effect(match_name, over)])
}

fn audio_effect(match_name: &str, over: &[(&str, f64)]) -> lumit_core::model::EffectInstance {
    use lumit_core::anim::Property;
    use lumit_core::model::EffectValue;

    let mut instance =
        lumit_core::fx::builtins::instantiate(match_name).expect("a catalogue entry");
    for param in &mut instance.params {
        if let Some((_, value)) = over.iter().find(|(id, _)| *id == param.id) {
            param.value = EffectValue::Float(Property::fixed(*value));
        }
    }
    instance
}

fn rack_of(effects: Vec<lumit_core::model::EffectInstance>) -> Arc<AudioChain> {
    Arc::new(AudioChain {
        doc: Arc::new(Document::new()),
        comp: Uuid::nil(),
        layer: Uuid::nil(),
        effects,
        graph: lumit_core::graph::LayerGraph::default(),
        offset_s: 0.0,
        base_s: 0.0,
        clock_s: 0.0,
        jobs: Default::default(),
    })
}

struct Refuses {
    schema: PluginSchema,
    off: AtomicBool,
}

impl AudioPlugin for Refuses {
    fn schema(&self) -> &PluginSchema {
        &self.schema
    }
    fn audio_sidechain(&self) -> Option<(&str, u32)> {
        None
    }
    fn open_audio_routed(
        &self,
        _state: Option<Vec<u8>>,
        _values: &[(ParamId, f64)],
        _rate: u32,
        _context: AudioOpenContext,
    ) -> Option<Arc<dyn AudioProcessor>> {
        None
    }
    fn switched_off(&self) -> bool {
        self.off.load(Ordering::Relaxed)
    }
}

#[test]
fn a_plugin_that_is_switched_off_is_not_said_to_have_failed() {
    let name = "clap:org.example.refuses";
    let gain = lumit_core::fx::builtins::def("audio_gain")
        .unwrap()
        .schema();
    let plugin = Arc::new(Refuses {
        schema: PluginSchema {
            match_name: name.to_owned(),
            label: "Refuses".to_owned(),
            version: 1,
            category: gain.category,
            traits: gain.traits,
            params: Vec::new(),
            groups: Vec::new(),
            enabled_when: &[],
            matte: MatteRole::None,
        },
        off: AtomicBool::new(false),
    });
    BUILTIN_DEFS.replace_plugins(Plugins::from([(
        name.to_owned(),
        plugin.clone() as Arc<dyn AudioPlugin>,
    )]));
    let effect = lumit_core::fx::builtins::instantiate(name).unwrap();
    let id = effect.id;
    let rack = rack_of(vec![effect]);
    let said = |off| {
        plugin.off.store(off, Ordering::Relaxed);
        let _ = super::bake::chain_bake(&rack, &[0.0; 64], 0, 48_000, true);
        crate::gpufx::ofx::error_of(id)
    };
    assert_eq!(said(false).as_deref(), Some("The plugin would not open."));
    assert_eq!(said(true), None);
    BUILTIN_DEFS.replace_plugins(Plugins::new());
}

/// A job carrying the two racks and nothing else. Both are `None` for a
/// layer whose switches are off, which is what
/// `a_clip_has_its_own_chain_and_each_fx_switch_drops_one` in
/// `crate::headless` pins the switches to.
fn racked_job(clip: Option<Arc<AudioChain>>, row: Option<Arc<AudioChain>>) -> AudioJob {
    AudioJob {
        child: None,
        item: Uuid::nil(),
        layer: Uuid::nil(),
        clip: None,
        sound: lumit_media::audio::SoundSource::file(PathBuf::new()),
        in_s: 0.0,
        out_s: 1.0,
        offset_s: 0.0,
        volume: lumit_core::anim::Property::zero(),
        pan: lumit_core::anim::Property::zero(),
        carriers: Vec::new(),
        fade: None,
        driven: None,
        chain: row,
        clip_chain: clip,
        retime: None,
        scope: None,
    }
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |top, s| top.max(s.abs()))
}

#[test]
fn a_held_effect_value_reaches_playback_and_stays_out_of_offline_audio() {
    use lumit_audio::rack::RackOpener;
    use lumit_core::fx::params::ParamId;

    let chain = audio_rack("audio_gain", &[("gain", 0.0)]);
    let effect = chain.effects[0].id;
    let preview = Arc::new(super::rack_preview::RackPreview::default());
    let rack = super::rack_stream::NodeRack::new(chain, 0).with_preview(Some(Arc::clone(&preview)));
    let mut playing = rack.open_live(48_000).expect("playback rack");
    let mut offline = rack.open(48_000, true).expect("offline rack");
    let input = [0.25; 1024];
    let mut output = [0.0; 1024];
    preview.hold(effect, ParamId::new("gain"), -12.0);
    assert!(playing.process(&input, &mut output, 0));
    assert!(
        output[1023] < 0.1,
        "held gain left output at {}",
        output[1023]
    );
    for at in (512..4096).step_by(512) {
        assert!(playing.process(&input, &mut output, at));
    }
    assert!((output[1023] - 0.25 * 10_f32.powf(-12.0 / 20.0)).abs() < 0.001);
    assert!(offline.process(&input, &mut output, 0));
    assert!((output[1023] - 0.25).abs() < 0.001);
    assert!(preview.finish(effect, None));
    assert!(playing.process(&input, &mut output, 4096));
    assert!(
        output[1023] > 0.2,
        "cancelled gain left output at {}",
        output[1023]
    );
    for at in (4608..8192).step_by(512) {
        assert!(playing.process(&input, &mut output, at));
    }
    assert!((output[1023] - 0.25).abs() < 0.001);
}

/// **The clip's rack runs ahead of the row's, and a rack that is gone is
/// simply not run** (docs/impl/audio-effects.md §6 plan 4,
/// docs/impl/audio-timeline.md §4).
///
/// A gain of +6 dB on the clip and a limiter on the row. The gain drives
/// the sound over the ceiling and the limiter, hearing it afterwards on the
/// layer's node, holds it there; the other order would let the +6 straight
/// out. So the peak alone says which way round the two racks ran.
///
/// Each rack arrives as `None` when its switch is off: the clip's `fx`
/// and the layer's `switches.fx`, both pinned where the jobs are built.
/// This is the other half of that, because a chain that is gone changes
/// the sound back.
#[test]
fn a_clips_rack_runs_ahead_of_the_rows_and_a_missing_rack_is_not_run() {
    let rate = 48_000u32;
    let frames = rate as usize / 4;
    // A quarter second at half scale, which is a whisker under the −6 dB
    // ceiling the limiter is set to below.
    let input = tone(rate, frames, 0.5);
    let ceiling = 10f32.powf(-6.0 / 20.0);
    let gain = || Some(audio_rack("audio_gain", &[("gain", 6.0)]));
    let limiter = || vec![audio_effect("audio_limiter", &[("ceiling", -6.0)])];

    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    seed_has_audio(&doc, song);
    let comp = push_comp(&mut doc, "mix", 32, 32);
    push_layer(&mut doc, comp, LayerKind::Footage { item: song });
    let through = |clip: Option<Arc<AudioChain>>, row: Vec<lumit_core::model::EffectInstance>| {
        let mut doc = doc.clone();
        if let Some(c) = doc.comp_mut(comp) {
            c.layers[0].effects = row;
        }
        let doc = Arc::new(doc);
        let c = doc.comp(comp).unwrap().clone();
        let mut job = AudioJobsBuilder::new().audio_jobs(&doc, &c).remove(0);
        job.out_s = 0.25;
        job.clip_chain = clip.map(|mut chain| {
            let chain_context = Arc::get_mut(&mut chain).unwrap();
            chain_context.comp = comp;
            chain_context.layer = job.layer;
            chain
        });
        mixdown_prepared(&doc, &c, &[(Arc::clone(&input), job)], rate, 0.25)
    };

    let both = through(gain(), limiter());
    assert!(
        loudest(&both) < ceiling * 1.05,
        "the limiter heard the +6 dB: peak {}",
        loudest(&both)
    );

    let clip_only = through(gain(), Vec::new());
    assert!(
        loudest(&clip_only) > ceiling * 1.8,
        "nothing held the gain back: peak {}",
        loudest(&clip_only)
    );

    let row_only = through(None, limiter());
    assert!(loudest(&row_only) < ceiling * 1.05);
    assert!(loudest(&row_only) > ceiling * 0.8, "and it was heard");

    assert!(
        job_bake(
            &racked_job(None, None),
            &input.samples,
            0,
            rate,
            true,
            &std::sync::atomic::AtomicBool::new(false)
        )
        .is_none(),
        "no rack, no bake"
    );
}

#[test]
fn adaptive_noise_analysis_is_reused_after_a_reduction_change_and_cancelled_after_source_change() {
    use super::{graph::build_graph, live::RackBakes};
    use lumit_core::anim::Property;
    use lumit_core::model::EffectValue;
    use std::sync::atomic::{AtomicBool, Ordering};

    let rate = 48_000;
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, "noise.wav");
    seed_has_audio(&doc, item);
    let id = push_comp(&mut doc, "noise", 32, 32);
    push_layer(&mut doc, id, LayerKind::Footage { item });
    let doc = Arc::new(doc);
    let comp = doc.comp(id).unwrap();
    let mut job = AudioJobsBuilder::new().audio_jobs(&doc, comp).remove(0);
    job.out_s = 1.0;
    let mut chain = rack_of(vec![audio_effect("audio_denoise", &[])]);
    Arc::get_mut(&mut chain).unwrap().comp = comp.id;
    job.clip_chain = Some(chain);
    let source = Source::whole(tone(rate, rate as usize, 0.1));
    let mut bakes = RackBakes::default();
    bakes.defer_clip_analysis(true);
    let stop = AtomicBool::new(false);
    let plan = |job: AudioJob, source: &Arc<Source>, bakes: &mut RackBakes| {
        build_graph(
            &doc,
            comp,
            vec![job],
            &|_| Some(Arc::clone(source)),
            rate,
            1.0,
            bakes,
            None,
            false,
            &stop,
            None,
        )
        .unwrap()
        .0
    };
    let initial = plan(job.clone(), &source, &mut bakes);
    assert_eq!(initial.racks.len(), 1);
    assert_eq!(initial.racks[0].input_clip, Some(0));
    assert!(bakes.clip_analysis_pending());
    assert_eq!(bakes.bytes(), 0);

    stop.store(true, Ordering::Relaxed);
    bakes.take_clip_analysis().run(Some(&stop));
    assert!(bakes.clip_analysis_pending());
    stop.store(false, Ordering::Relaxed);
    let _retry = plan(job.clone(), &source, &mut bakes);
    bakes.take_clip_analysis().run(None);
    assert!(!bakes.clip_analysis_pending());

    let mut effect = job.clip_chain.as_ref().unwrap().effects[0].clone();
    let value = effect
        .params
        .iter_mut()
        .find(|row| row.id == "reduction")
        .unwrap();
    value.value = EffectValue::Float(Property::fixed(20.0));
    let mut chain = rack_of(vec![effect]);
    Arc::get_mut(&mut chain).unwrap().comp = comp.id;
    job.clip_chain = Some(chain);
    let _ready = plan(job.clone(), &source, &mut bakes);
    assert!(bakes.take_clip_analysis().is_empty());

    let different = Source::whole(tone(rate, rate as usize, 0.2));
    let _new_source = plan(job, &different, &mut bakes);
    assert!(bakes.clip_analysis_pending());
}

fn tone(rate: u32, frames: usize, level: f32) -> Arc<lumit_media::audio::AudioBuffer> {
    Arc::new(lumit_media::audio::AudioBuffer {
        rate,
        samples: (0..frames)
            .flat_map(|n| {
                let phase = std::f64::consts::TAU * 220.0 * n as f64 / f64::from(rate);
                [phase.sin() as f32 * level; 2]
            })
            .collect(),
    })
}

/// **A Precomp layer's rack hears the sum, and the layer's Volume rides
/// on what comes back** (docs/09 §3.1): the rack runs on the layer's node.
///
/// Two copies of the same half-scale tone play inside a comp placed through
/// one Precomp layer whose rack is a limiter set to −6 dB. Either one alone
/// is already under that ceiling, so only the sum can move the limiter: if
/// the rack were run per source the two would come out untouched and add to
/// full scale. The peak alone therefore says whether the sum existed.
///
/// Then the same mix with the Precomp layer at −6 dB. The fader is
/// **after** the insert, so it halves the held sum; riding inside the rack
/// it would have taken each source under the ceiling and the limiter would
/// never have bitten.
#[test]
fn a_precomp_layers_rack_hears_the_summed_comp() {
    let rate = 48_000u32;
    let frames = rate as usize / 4;
    let ceiling = 10f32.powf(-6.0 / 20.0);
    let half = tone(rate, frames, 0.5);

    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    seed_has_audio(&doc, song);
    let inner = push_comp(&mut doc, "inner", 32, 32);
    push_layer(&mut doc, inner, LayerKind::Footage { item: song });
    push_layer(&mut doc, inner, LayerKind::Footage { item: song });
    let outer = push_comp(&mut doc, "outer", 32, 32);
    push_layer(&mut doc, outer, LayerKind::Precomp { comp: inner });
    let through = |volume_db: f64, racked: bool| {
        let mut doc = doc.clone();
        if let Some(c) = doc.comp_mut(outer) {
            c.layers[0].volume_db = lumit_core::anim::Property::fixed(volume_db);
            if racked {
                c.layers[0].effects = vec![audio_effect("audio_limiter", &[("ceiling", -6.0)])];
            }
        }
        let doc = Arc::new(doc);
        let c = doc.comp(outer).unwrap().clone();
        let decoded: Vec<_> = AudioJobsBuilder::new()
            .audio_jobs(&doc, &c)
            .into_iter()
            .map(|job| (Arc::clone(&half), job))
            .collect();
        assert_eq!(decoded.len(), 2);
        mixdown_prepared(&doc, &c, &decoded, rate, 0.25)
    };

    let held = through(0.0, true);
    assert!(
        loudest(&held) < ceiling * 1.05 && loudest(&held) > ceiling * 0.5,
        "the limiter heard both sources at once: peak {}",
        loudest(&held)
    );

    let quieter = through(-6.0, true);
    assert!(
        (loudest(&quieter) - loudest(&held) * ceiling).abs() < 0.02,
        "the Precomp layer's Volume rides on what the rack gave back: \
         peak {} against {}",
        loudest(&quieter),
        loudest(&held)
    );

    let open = through(0.0, false);
    assert!(
        loudest(&open) > ceiling * 1.5,
        "a Precomp layer with no rack places its sources as it always did: \
         peak {}",
        loudest(&open)
    );
}

/// **An export made to a loudness lands on it**: the mix is measured, the
/// master moved by the difference and the limiter holds the true peak under
/// the ceiling, so a delivery spec is met without a second tool.
///
/// A quiet tone with a short loud burst five times a second: lifting it to
/// the target pushes every burst well past the ceiling, and the limiter
/// takes back more than a unit of the lift, which a second measure puts
/// right.
#[test]
fn an_export_made_to_a_loudness_lands_within_half_a_unit() {
    let rate = 48_000u32;
    let frames = 3 * rate as usize;
    let mut samples = tone(rate, frames, 0.07).samples.clone();
    for start in (0..frames).step_by(rate as usize / 5) {
        for n in start..(start + rate as usize / 500).min(frames) {
            let phase = std::f32::consts::TAU * 1000.0 * (n - start) as f32 / rate as f32;
            samples[n * 2] += phase.sin() * 0.6;
            samples[n * 2 + 1] += phase.sin() * 0.6;
        }
    }
    let clicks = Arc::new(lumit_media::audio::AudioBuffer { rate, samples });
    let mut doc = Document::new();
    let song = push_footage_item(&mut doc, "song.wav");
    seed_has_audio(&doc, song);
    let comp = push_comp(&mut doc, "mix", 32, 32);
    push_layer(&mut doc, comp, LayerKind::Footage { item: song });
    let doc = Arc::new(doc);
    let c = doc.comp(comp).unwrap().clone();
    let jobs = AudioJobsBuilder::new().audio_jobs(&doc, &c);
    let source = Source::whole(Arc::clone(&clicks));
    let (mut plan, _) = super::graph::build_graph(
        &doc,
        &c,
        jobs,
        &|_| Some(Arc::clone(&source)),
        rate,
        3.0,
        &mut super::live::RackBakes::default(),
        None,
        true,
        &std::sync::atomic::AtomicBool::new(false),
        None,
    )
    .unwrap();

    let (lufs, true_peak_db) = (-16.0, -1.0);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let measured = super::render::measure(&plan, rate, &stop, &mut |_| {})
        .unwrap()
        .integrated;
    assert!(measured < lufs - 3.0, "the tone starts quieter: {measured}");
    let quiet = Arc::new(plan.clone());
    let reference = super::render::render(Arc::clone(&quiet), rate, true, &mut |_| {});
    compare_export_range(quiet, rate, &reference, 100137);
    let lifted = 0.6 * 10f64.powf((lufs - measured) / 20.0);
    assert!(lifted > 1.0, "the bursts go past the ceiling: {lifted}");
    let mut once = plan.clone();
    once.ceiling = lumit_audio::mix::db_to_gain(true_peak_db);
    super::render::lift(&mut once, lufs - measured);
    let once = super::render::measure(&once, rate, &stop, &mut |_| {})
        .unwrap()
        .integrated;
    assert!(
        lufs - once > 1.0,
        "one lift by the difference lands over a unit short: {once}"
    );
    super::render::aim(&mut plan, rate, lufs, true_peak_db, &stop, &mut |_| {}).unwrap();
    let plan = Arc::new(plan);
    let out = super::render::render(Arc::clone(&plan), rate, true, &mut |_| {});
    compare_export_range(plan, rate, &out, 100137);

    let mut meter = lumit_audio::loudness::Loudness::new(rate);
    meter.add(&out);
    let reading = meter.reading();
    assert!(
        (f64::from(reading.integrated) - lufs).abs() < 0.5,
        "integrated {} for a target of {lufs}",
        reading.integrated
    );
    let peak_db = 20.0 * f64::from(reading.true_peak).log10();
    assert!(
        peak_db <= true_peak_db + 0.05,
        "true peak {peak_db} dB over the {true_peak_db} dB ceiling"
    );
}

/// **A click through the distortion lands at the same comp time as
/// without it** (plan 2).
///
/// The oversampler's half-band pair is linear phase, so the whole click
/// arrives late by one fixed number of frames. The bake reports it and the
/// mixer places the run that many frames earlier, which puts the click
/// back where it was.
#[test]
fn a_click_through_the_distortion_lands_at_the_same_comp_time() {
    let rate = 48_000u32;
    let frames = 4_096usize;
    let at = 1_000usize;
    let mut input = vec![0.0f32; frames * 2];
    input[at * 2] = 0.2;
    input[at * 2 + 1] = 0.2;

    let job = racked_job(
        None,
        Some(audio_rack("audio_distortion", &[("drive", 0.0)])),
    );
    let (wet, latency) = job_bake(
        &job,
        &input,
        0,
        rate,
        true,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .expect("the distortion opens");
    assert!(latency > 0, "the half-band pair's delay is reported");
    let peak = (0..wet.len() / 2)
        .max_by(|a, b| wet[a * 2].abs().total_cmp(&wet[b * 2].abs()))
        .expect("a frame to be loudest");
    assert_eq!(
        peak as i64 - i64::from(latency),
        at as i64,
        "placed {latency} frames earlier the click is back where it started"
    );
}

#[test]
fn a_retimed_layer_trimmed_later_is_heard_to_its_new_end() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    let rate = 48_000u32;
    let key = |at: i64| Keyframe {
        time: lumit_core::time::Rational::new(at, 1).unwrap(),
        value: at as f64,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut job = racked_job(None, None);
    job.retime = Some(Arc::new(super::jobs::Retimed {
        map: Property {
            animation: Animation::Keyframed(vec![key(0), key(4)]),
            extra: Default::default(),
        },
        origin_s: 0.0,
        comp_start_s: 0.0,
        held: None,
        pitch_follows_speed: true,
    }));
    let file = Source::whole(tone(rate, rate as usize * 4, 0.5));
    let mut bakes = super::live::RackBakes::default();
    let mut plays = |out_s: f64| {
        job.out_s = out_s;
        let clips = super::live::place_clips(
            std::slice::from_ref(&job),
            uuid::Uuid::nil(),
            &|_| Some(Arc::clone(&file)),
            &|_| 0,
            rate,
            false,
            &mut bakes,
            &std::sync::atomic::AtomicBool::new(false),
        );
        clips.ok()?.clips.first().map(|clip| clip.len)
    };
    assert_eq!(plays(1.0), Some(rate as usize));
    assert_eq!(plays(2.0), Some(rate as usize * 2));
    assert_eq!(plays(0.5), Some(rate as usize / 2));
}

#[test]
fn a_cut_in_a_retimed_clip_is_not_heard() {
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    let rate = 48_000u32;
    let key = |frame: i64| Keyframe {
        time: lumit_core::time::Rational::new(frame, 24).unwrap(),
        value: 0.1 + frame as f64 / 12.0,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let file = Source::whole(tone(rate, rate as usize * 3, 0.5));
    let piece = |from: i64, to: i64| {
        let mut job = racked_job(None, None);
        (job.in_s, job.out_s) = (from as f64 / 24.0, to as f64 / 24.0);
        job.retime = Some(Arc::new(super::jobs::Retimed {
            map: Property {
                animation: Animation::Keyframed(vec![key(from), key(to)]),
                extra: Default::default(),
            },
            origin_s: 0.0,
            comp_start_s: 0.0,
            held: None,
            pitch_follows_speed: true,
        }));
        let never = std::sync::atomic::AtomicBool::new(false);
        super::mixdown::dry_run(&file, &job, rate, true, &never)
            .expect("the piece plays")
            .1
    };
    let whole = piece(0, 24);
    let mut cut = piece(0, 7);
    cut.extend(piece(7, 24));
    assert_eq!(whole.len(), cut.len());
    let apart = whole
        .iter()
        .zip(&cut)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    assert!(apart < 1e-3, "{apart} apart");
}

#[test]
fn an_expression_on_a_sound_effect_follows_the_time() {
    use lumit_core::anim::lanes::{Blend, Lane, Stack};
    use lumit_core::anim::{Animation, Property};
    let rate = 48_000u32;
    let curve = Animation::Expression("time * -20.0".into());
    let laned = Animation::Layered(Box::new(Stack {
        base: curve.clone(),
        lanes: vec![Lane {
            id: Uuid::nil(),
            name: String::new(),
            enabled: true,
            linked: false,
            blend: Blend::Additive,
            value: Property::zero(),
            weight: Property::fixed(100.0),
        }],
    }));
    for animation in [curve, laned] {
        let mut gain = audio_effect("audio_gain", &[]);
        for row in gain.params.iter_mut().filter(|p| p.id == "gain") {
            row.value = lumit_core::model::EffectValue::Float(Property {
                animation: animation.clone(),
                extra: Default::default(),
            });
        }
        assert!(super::jobs::expressed(std::slice::from_ref(&gain)));
        let dry = tone(rate, rate as usize, 0.5);
        let (wet, _) =
            super::bake::chain_bake(&rack_of(vec![gain]), &dry.samples, 0, rate, true).unwrap();
        let tenth = rate as usize / 10 * 2;
        let (first, last) = (loudest(&wet[..tenth]), loudest(&wet[wet.len() - tenth..]));
        assert!((first - 0.5).abs() < 0.06, "starts at {first}");
        assert!((last - 0.05).abs() < 0.02, "ends at {last}");
    }
}

#[test]
fn keys_after_an_effect_that_delays_stay_with_the_sound() {
    use lumit_audio::rack::RackOpener;
    use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
    use lumit_core::fx::audio_chain::AUDIO_BLOCK_FRAMES;

    let rate = 48_000u32;
    let key = |num: i64, value: f64| Keyframe {
        time: lumit_core::time::Rational::new(num, 2).unwrap(),
        value,
        interp_in: SideInterp::Hold,
        interp_out: SideInterp::Hold,
    };
    let mut gain = audio_effect("audio_gain", &[]);
    for row in gain.params.iter_mut().filter(|p| p.id == "gain") {
        row.value = lumit_core::model::EffectValue::Float(Property {
            animation: Animation::Keyframed(vec![key(0, 0.0), key(1, -60.0)]),
            extra: Default::default(),
        });
    }
    let slow = || audio_effect("audio_declick", &[]);
    let rack = rack_of(vec![slow(), slow(), gain]);
    let dry = tone(rate, rate as usize, 0.5);
    let (baked, latency) =
        super::bake::chain_bake(&rack, &dry.samples, 0, rate, true).expect("the rack opens");
    assert!(latency as usize > 2 * AUDIO_BLOCK_FRAMES, "{latency} late");

    let mut stream = super::rack_stream::NodeRack::new(rack, 0)
        .open(rate, true)
        .expect("the rack opens");
    let mut streamed = vec![0.0f32; dry.samples.len()];
    let block = AUDIO_BLOCK_FRAMES * 2;
    let blocks = dry
        .samples
        .chunks_exact(block)
        .zip(streamed.chunks_exact_mut(block));
    for (n, (from, to)) in blocks.enumerate() {
        stream.process(from, to, (n * AUDIO_BLOCK_FRAMES) as i64);
    }
    for (how, wet) in [("baked", baked), ("streamed", streamed)] {
        let end = wet.iter().rposition(|s| s.abs() > 0.2).unwrap_or(0) / 2;
        let off = end as i64 - i64::from(latency) - i64::from(rate) / 2;
        let soon = 0..2 * AUDIO_BLOCK_FRAMES as i64;
        assert!(soon.contains(&off), "{how}: the key lands {off} frames off");
    }
}

#[test]
fn a_wobble_keeps_its_place_wherever_its_run_starts() {
    use lumit_core::fx::audio_chain::AUDIO_BLOCK_FRAMES;

    let rate = 48_000;
    let start = 37 * AUDIO_BLOCK_FRAMES;
    let mut sound = vec![0.0f32; start * 2];
    for n in 0..rate as usize {
        let v = (n as f32 * 0.05).sin() * 0.5;
        sound.extend([v, v]);
    }
    for name in ["tremolo", "chorus", "phaser", "vibrato", "wah"] {
        let rack = audio_rack(&format!("audio_{name}"), &[("rate", 1.7)]);
        let bake = |samples: &[f32], at: usize| {
            super::bake::chain_bake(&rack, samples, at as i64, rate, true)
                .expect("the rack opens")
                .0
        };
        let whole = bake(&sound, 0);
        let part = bake(&sound[start * 2..], start);
        let apart = whole[start * 2..]
            .iter()
            .zip(&part)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(apart < 2e-3, "{name} is {apart} apart");
    }
}

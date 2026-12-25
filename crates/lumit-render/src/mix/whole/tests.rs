use lumit_audio::stream::Pool;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::mixer::Duck;
use lumit_core::model::{Document, Layer, LayerKind};
use lumit_core::routes::AudioSend;
use lumit_core::time::Rational;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use uuid::Uuid;

use crate::headless::tests::{push_comp, push_footage_item, push_layer, seed_has_audio};
use crate::headless::AudioJobsBuilder;
use crate::mix::graph::build_graph;
use crate::mix::live::RackBakes;
use crate::mix::tests::{audio_effect, loudest};

type Edit<'a> = &'a dyn Fn(&mut [Layer]);

const LOW: u32 = 8_000;

fn hummed_wav(path: &Path, hz: f32) {
    let sound = (0..LOW * 6).flat_map(|n| {
        let wave = |hz: f32| (std::f32::consts::TAU * hz * n as f32 / LOW as f32).sin();
        let v = ((wave(50.0) * 0.2 + wave(hz) * 0.3) * 32_000.0) as i16;
        [v, v / 2]
    });
    let data: Vec<u8> = sound.flat_map(i16::to_le_bytes).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav.extend([LOW, LOW * 4].into_iter().flat_map(u32::to_le_bytes));
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(path, wav).unwrap();
}

fn desk_of(files: &[&Path], buses: usize) -> (Document, Uuid) {
    let mut doc = Document::new();
    let comp = push_comp(&mut doc, "mix", 32, 32);
    for path in files {
        let song = push_footage_item(&mut doc, &path.to_string_lossy());
        seed_has_audio(&doc, song);
        push_layer(&mut doc, comp, LayerKind::Footage { item: song });
    }
    for _ in 0..buses {
        push_layer(&mut doc, comp, LayerKind::Null);
        let layers = &mut doc.comp_mut(comp).unwrap().layers;
        layers.last_mut().unwrap().audio_only = true;
    }
    (doc, comp)
}

fn whole_rack_of(
    doc: &Document,
    comp: Uuid,
    pool: &Arc<Pool>,
    bakes: &mut RackBakes,
) -> (i64, Vec<f32>) {
    let doc = Arc::new(doc.clone());
    let c = doc.comp(comp).unwrap().clone();
    let jobs = AudioJobsBuilder::new().audio_jobs(&doc, &c);
    let (plan, _) = build_graph(
        &doc,
        &c,
        jobs,
        &|job| Some(pool.source(&job.sound, LOW)),
        LOW,
        5.0,
        bakes,
        None,
        false,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    let mut clips = plan.clips.iter();
    let baked = clips.find(|c| !c.source.is_file()).expect("a baked rack");
    (baked.start_frame, baked.source.read(0, baked.len, false))
}

#[test]
fn a_row_that_hears_its_whole_input_is_read_again_only_when_it_changes() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["voice.wav", "music.wav", "spare.wav"].map(|name| dir.path().join(name));
    for (path, hz) in paths.iter().zip([440.0, 700.0, 300.0]) {
        hummed_wav(path, hz);
    }
    let (mut doc, comp) = desk_of(&[&paths[0], &paths[1]], 0);
    let hum = audio_effect("audio_dehum", &[]);
    doc.comp_mut(comp).unwrap().layers[0].effects = vec![hum];

    let pool = Pool::new(1);
    let [voice, music, spare] = paths.each_ref().map(|path| pool.file(path, LOW));
    let mut bakes = RackBakes::default();
    let first = whole_rack_of(&doc, comp, &pool, &mut bakes);

    for source in [&voice, &music] {
        let _ = source.read(0, LOW as usize * 6, false);
    }
    std::thread::sleep(std::time::Duration::from_millis(5));
    let _ = spare.read(0, LOW as usize, false);
    assert!(!voice.ready(0, 1) && !music.ready(0, 1), "both are let go");
    let other = &mut doc.comp_mut(comp).unwrap().layers[1];
    other.volume_db = Property::fixed(-6.0);
    other.start_offset.0 = Rational::new(1, 1).unwrap();
    let moved = whole_rack_of(&doc, comp, &pool, &mut bakes);
    assert!(
        !voice.ready(0, 1) && !music.ready(0, 1),
        "an edit to another row reads neither"
    );
    assert!(moved == first);

    let row = &mut doc.comp_mut(comp).unwrap().layers[0];
    row.out_point.0 = Rational::new(4, 1).unwrap();
    let trimmed = whole_rack_of(&doc, comp, &pool, &mut bakes);
    assert!(
        voice.ready(0, 1) && !music.ready(0, 1),
        "an edit to the row reads the row alone"
    );
    assert!(trimmed.1.len() < first.1.len());
}

#[test]
fn a_kept_whole_rack_is_the_one_a_fresh_build_makes() {
    let dir = tempfile::tempdir().unwrap();
    let paths = ["voice.wav", "music.wav"].map(|name| dir.path().join(name));
    for (path, hz) in paths.iter().zip([440.0, 700.0]) {
        hummed_wav(path, hz);
    }
    let (mut doc, comp) = desk_of(&[&paths[0], &paths[1]], 1);
    let layers = &mut doc.comp_mut(comp).unwrap().layers;
    let bus = layers[2].id;
    layers[2].effects = vec![audio_effect("audio_dehum", &[])];
    layers[0].audio_routes.output = Some(bus);
    layers[1].audio_routes.sends = vec![AudioSend {
        bus,
        level_db: Property::fixed(-3.0),
        pre: false,
        muted: false,
    }];

    let at = |quarters: i64| Rational::new(quarters, 4).unwrap();
    let rack = |db: f64| vec![audio_effect("audio_gain", &[("gain", db)])];
    let key = |t: i64, value: f64| Keyframe {
        time: at(t),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let keyed = Property {
        animation: Animation::Keyframed(vec![key(2, 0.0), key(8, -20.0)]),
        ..Property::zero()
    };
    let edits: [(&str, Edit<'_>); 17] = [
        ("volume", &|l| l[0].volume_db = Property::fixed(-4.0)),
        ("pan", &|l| l[0].pan = Property::fixed(30.0)),
        ("gain", &|l| l[0].audio_gain_db = 2.0),
        ("trim in", &|l| l[0].in_point.0 = at(2)),
        ("slip", &|l| l[0].start_offset.0 = at(1)),
        ("trim out", &|l| l[0].out_point.0 = at(16)),
        ("rack on the way in", &|l| l[0].effects = rack(3.0)),
        ("its value", &|l| l[0].effects = rack(5.0)),
        ("send level", &|l| {
            l[1].audio_routes.sends[0].level_db = Property::fixed(-9.0);
        }),
        ("the sender's volume", &|l| {
            l[1].volume_db = Property::fixed(-7.0);
        }),
        ("send before the fader", &|l| {
            l[1].audio_routes.sends[0].pre = true;
        }),
        ("lower behind", &|l| l[0].duck = Some(Duck::behind(l[1].id))),
        ("how far it lowers", &|l| {
            l[0].duck.as_mut().unwrap().depth_db = -3.0;
        }),
        ("what lowers it", &|l| l[1].in_point.0 = at(6)),
        ("keys", &|l| l[0].volume_db = keyed.clone()),
        ("send off", &|l| l[1].audio_routes.sends[0].muted = true),
        ("another file", &|l| l[0].kind = l[1].kind.clone()),
    ];
    let pool = Pool::new(1 << 24);
    let mut bakes = RackBakes::default();
    let mut last = whole_rack_of(&doc, comp, &pool, &mut bakes);
    for (name, edit) in edits {
        edit(&mut doc.comp_mut(comp).unwrap().layers);
        let kept = whole_rack_of(&doc, comp, &pool, &mut bakes);
        let fresh = whole_rack_of(&doc, comp, &pool, &mut Default::default());
        assert!(kept == fresh, "{name}: the sound before it was kept");
        assert!(kept != last, "{name}: it is not heard");
        last = kept;
    }
}

#[test]
fn a_whole_rack_baked_while_its_file_would_not_open_is_baked_again() {
    let dir = tempfile::tempdir().unwrap();
    let (made, path) = (dir.path().join("made.wav"), dir.path().join("late.wav"));
    hummed_wav(&made, 440.0);
    let sound = std::fs::read(&made).unwrap();
    let saved = std::time::SystemTime::now();
    let put = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(saved).unwrap();
    };
    put(&vec![0; sound.len()]);
    let (mut doc, comp) = desk_of(&[&path], 0);
    let hum = audio_effect("audio_dehum", &[]);
    doc.comp_mut(comp).unwrap().layers[0].effects = vec![hum];

    let pool = Pool::new(1 << 24);
    let mut bakes = RackBakes::default();
    let silent = whole_rack_of(&doc, comp, &pool, &mut bakes);
    assert_eq!(loudest(&silent.1), 0.0);
    put(&sound);
    let heard = whole_rack_of(&doc, comp, &pool, &mut bakes);
    assert!(loudest(&heard.1) > 0.1);
    assert!(heard == whole_rack_of(&doc, comp, &pool, &mut Default::default()));
}

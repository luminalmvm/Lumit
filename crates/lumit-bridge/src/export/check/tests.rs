use super::*;
use lumit_core::anim::{Animation, Keyframe, SideInterp};
use lumit_core::edits::base_layer;
use lumit_core::model::{FootageItem, LinearColour, MediaRef, SolidDef, TransformGroup};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{Duration, FrameRate};

fn seconds(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn layer(kind: LayerKind) -> Layer {
    base_layer("Layer".into(), kind, seconds(4), TransformGroup::default())
}

fn solid() -> Layer {
    layer(LayerKind::Solid {
        def: Uuid::now_v7(),
    })
}

fn sound(item: Uuid) -> Layer {
    let mut sound = layer(LayerKind::Footage { item });
    sound.audio_only = true;
    sound
}

fn scene(layers: Vec<Layer>) -> Composition {
    Composition {
        id: Uuid::now_v7(),
        name: "Scene".into(),
        width: 32,
        height: 16,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(seconds(4)),
        background: LinearColour::BLACK,
        work_area: None,
        layers,
        groups: Vec::new(),
        markers: Vec::new(),
        motion_blur: Default::default(),
        graph: None,
        master_volume_db: 0.0,
        master_keys: None,
        master_automation: Default::default(),
        loudness_target: None,
        lighting: Default::default(),
        blending: Default::default(),
        sound_mix: false,
        beat_grid: None,
        extra: serde_json::Map::new(),
    }
}

fn footage(file: &Path) -> ProjectItem {
    ProjectItem::Footage(FootageItem {
        id: Uuid::now_v7(),
        name: file.file_name().unwrap().to_string_lossy().into_owned(),
        media: MediaRef {
            relative_path: String::new(),
            absolute_path: file.to_string_lossy().into_owned(),
            fingerprint: None,
            extra: serde_json::Map::new(),
        },
        sequence: None,
        extra: serde_json::Map::new(),
        colour_space: None,
        source_layer: None,
        interpretation: Default::default(),
    })
}

fn tone(file: &Path) {
    let samples = [0u8, 16].repeat(4800);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(96_000u32.to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    std::fs::write(file, wav).unwrap();
}

fn faults(items: &[ProjectItem], comps: &[&Composition], path: &str) -> BridgeExportFaults {
    asked(items, comps, path, &BridgeExportSpec::default())
}

fn asked(
    items: &[ProjectItem],
    comps: &[&Composition],
    path: &str,
    spec: &BridgeExportSpec,
) -> BridgeExportFaults {
    let mut doc = Document::new();
    doc.items.extend(items.iter().cloned());
    for comp in comps {
        doc.items
            .push(ProjectItem::Composition(Arc::new((*comp).clone())));
    }
    Asked {
        project: Uuid::nil(),
        doc: Arc::new(doc),
        comp: comps[0].id,
        spec,
    }
    .faults(path, None)
}

fn clean() -> BridgeExportFaults {
    BridgeExportFaults {
        silent: true,
        shows_to: 120,
        ..Default::default()
    }
}

#[test]
fn a_fault_is_found_and_its_fix_clears_it() {
    let mut inner = scene(vec![solid(), solid()]);
    let outer = scene(vec![layer(LayerKind::Precomp { comp: inner.id })]);
    assert_eq!(faults(&[], &[&outer, &inner], ""), clean());

    inner.layers[0].switches.solo = true;
    assert_eq!(faults(&[], &[&outer, &inner], "").solo, 1);
    let ignored = BridgeExportSpec {
        honour_solo: false,
        ..Default::default()
    };
    assert_eq!(asked(&[], &[&outer, &inner], "", &ignored), clean());

    let gone = footage(Path::new("/no/such/clip.mov"));
    inner.layers = vec![layer(LayerKind::Footage { item: gone.id() })];
    let found = faults(&[gone], &[&outer, &inner], "");
    assert_eq!(found.missing.len(), 1);
    assert_eq!(found.missing_name, "clip.mov");
}

fn seen(
    (width, height): (u32, u32),
    solid: (u32, u32),
    quiet: bool,
    change: impl Fn(&mut Composition),
) -> Option<bool> {
    let colour = SolidDef {
        id: Uuid::now_v7(),
        name: "Colour".into(),
        colour: LinearColour([0.2, 0.4, 0.6, 1.0]),
        width: solid.0,
        height: solid.1,
        extra: serde_json::Map::new(),
    };
    let mut comp = scene(vec![layer(LayerKind::Solid { def: colour.id })]);
    (comp.width, comp.height) = (width, height);
    change(&mut comp);
    let (id, middle) = (comp.id, (comp.duration.0.to_f64() * 15.0) as u32);
    let mut doc = Document::new();
    doc.items.push(ProjectItem::Solid(colour));
    doc.items.push(ProjectItem::Composition(Arc::new(comp)));
    let doc = Arc::new(doc);
    crate::render::thumbnail(&doc, id, 0, 0.1)?;
    let asked = Asked {
        project: Uuid::nil(),
        doc,
        comp: id,
        spec: &BridgeExportSpec::default(),
    };
    Some(asked.see_through(middle, || quiet))
}

#[test]
fn only_a_title_over_the_default_black_is_see_through() {
    for size in [(1920, 1080), (1366, 768), (1000, 777), (607, 1080)] {
        let title = (size.0 / 2, size.1 / 4);
        let Some(over_black) = seen(size, title, false, |_| ()) else {
            eprintln!("no graphics adapter; skipping");
            return;
        };
        assert!(over_black, "a title, {size:?}");
        let blue = |comp: &mut Composition| {
            comp.background = LinearColour([0.0, 0.0, 0.5, 1.0]);
        };
        assert_eq!(seen(size, title, true, blue), Some(false), "a background");
        assert_eq!(seen(size, size, true, |_| ()), Some(false), "{size:?}");
    }
}

#[test]
fn a_gap_away_from_the_middle_is_see_through_and_a_fade_is_not() {
    let size = (640, 360);
    let short =
        |comp: &mut Composition| comp.layers[0].out_point = CompTime(Rational::new(5, 2).unwrap());
    let Some(gap) = seen(size, size, true, short) else {
        eprintln!("no graphics adapter; skipping");
        return;
    };
    assert!(gap, "nothing in the last quarter");
    let busy = seen(size, size, false, short);
    assert_eq!(
        busy,
        Some(false),
        "only the middle while something else draws"
    );

    let fades = |comp: &mut Composition| {
        comp.duration = Duration(seconds(10));
        let layer = &mut comp.layers[0];
        layer.out_point = CompTime(seconds(10));
        let keys = [(0, 0.0), (1, 100.0), (9, 100.0), (10, 0.0)];
        layer.transform.opacity.animation = Animation::Keyframed(
            keys.map(|(at, value)| Keyframe {
                time: seconds(at),
                value,
                interp_in: SideInterp::Linear,
                interp_out: SideInterp::Linear,
            })
            .into(),
        );
    };
    assert_eq!(
        seen(size, size, true, fades),
        Some(false),
        "a fade at each end"
    );
}

#[test]
fn the_frames_where_nothing_shows_are_left_out() {
    let mut comp = scene(vec![solid(), solid(), solid()]);
    comp.layers[0].in_point = CompTime(seconds(1));
    comp.layers[0].out_point = CompTime(seconds(3));
    comp.layers[1].switches.visible = false;
    comp.layers[2].switches.guide = true;
    assert_eq!(shown(&comp), Some((0, 120)));
    let found = faults(&[], &[&comp], "");
    assert_eq!((found.shows_from, found.shows_to), (30, 90));

    let clip = |start| {
        let source = ClipSource::Solid(Uuid::now_v7());
        Clip::new(
            source,
            Rational::ZERO,
            seconds(1),
            seconds(start),
            seconds(1),
        )
    };
    let mut row = layer(LayerKind::Sequence {
        clips: vec![clip(0), clip(1)].into(),
    });
    row.start_offset = CompTime(Rational::new(1, 2).unwrap());
    assert_eq!(shown(&scene(vec![row])), Some((15, 75)));
}

#[test]
fn sound_that_is_all_muted_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("music.wav");
    tone(&file);
    let music = footage(&file);
    let mut comp = scene(vec![solid(), sound(music.id()), sound(music.id())]);
    let muted = |comp: &Composition| faults(std::slice::from_ref(&music), &[comp], "").muted;
    assert!(muted(&comp).is_empty());
    comp.layers[1].switches.audible = false;
    assert!(muted(&comp).is_empty());
    comp.layers[2].switches.audible = false;
    assert_eq!(muted(&comp), [comp.layers[1].id, comp.layers[2].id]);
    assert!(!faults(std::slice::from_ref(&music), &[&comp], "").silent);
}

#[test]
fn a_file_in_the_way_is_named_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let comp = scene(vec![solid()]);
    let found = faults(&[], &[&comp], &at("shot.mp4"));
    assert_eq!((found.there, found.free), (None, None));
    assert!(found.room.is_some_and(|room| room > 0.0));

    std::fs::write(at("shot.mp4"), b"finished").unwrap();
    let found = faults(&[], &[&comp], &at("shot"));
    assert_eq!(found.there.as_deref(), Some("shot.mp4"));
    assert_eq!(found.free, Some(at("shot_2.mp4")));
    assert!(!found.own);
    assert_eq!(std::fs::read(at("shot.mp4")).unwrap(), b"finished");

    let clip = footage(Path::new(&at("shot.mp4")));
    let comp = scene(vec![layer(LayerKind::Footage { item: clip.id() })]);
    assert!(faults(&[clip], &[&comp], &at("shot.mp4")).own);
}

#[test]
fn a_stem_in_the_way_is_named() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    let mut bus = layer(LayerKind::Null);
    bus.audio_only = true;
    bus.name = "Music".into();
    let comp = scene(vec![solid(), bus]);
    std::fs::write(at("shot - Music.m4a"), b"finished").unwrap();
    let spec = BridgeExportSpec {
        stems: true,
        ..Default::default()
    };
    let found = asked(&[], &[&comp], &at("shot.mp4"), &spec);
    assert_eq!(found.there.as_deref(), Some("shot - Music.m4a"));
    assert_eq!(found.free, Some(at("shot_2.mp4")));

    std::fs::write(at("shot.wav"), b"the whole mix").unwrap();
    let alone = BridgeExportSpec {
        codec: "wav_stems".into(),
        ..Default::default()
    };
    let found = asked(&[], &[&comp], &at("shot.wav"), &alone);
    assert_eq!((found.there, found.free), (None, None));
    std::fs::write(at("shot - Music.wav"), b"finished").unwrap();
    let found = asked(&[], &[&comp], &at("shot.wav"), &alone);
    assert_eq!(found.there.as_deref(), Some("shot - Music.wav"));
}

#[test]
fn only_a_model_the_export_draws_is_asked_about() {
    let item = Uuid::now_v7();
    let settings = Default::default();
    let model = layer(LayerKind::Model { item, settings });
    let mut inner = scene(vec![model]);
    let nested = layer(LayerKind::Precomp { comp: inner.id });
    let mut outer = scene(vec![nested, solid()]);
    let asked = |outer: &Composition, inner: &Composition, range| {
        let mut doc = Document::new();
        for comp in [outer, inner] {
            let comp = Arc::new(comp.clone());
            doc.items.push(ProjectItem::Composition(comp));
        }
        let spec = ExportSpec {
            range: Some(range),
            ..Default::default()
        };
        !models(&doc, outer.id, &spec).is_empty()
    };
    assert!(asked(&outer, &inner, (0, 120)));

    outer.layers[0].in_point = CompTime(seconds(2));
    assert!(!asked(&outer, &inner, (0, 60)));
    assert!(asked(&outer, &inner, (0, 61)));

    inner.layers[0].switches.visible = false;
    assert!(!asked(&outer, &inner, (0, 120)));
    inner.layers[0].switches.visible = true;
    outer.layers[1].switches.solo = true;
    assert!(!asked(&outer, &inner, (0, 120)));
}

#[test]
fn a_model_in_a_clip_is_found_while_the_clip_is_exported() {
    let model = Uuid::now_v7();
    let inner = scene(vec![layer(LayerKind::Model {
        item: model,
        settings: Default::default(),
    })]);
    let clip = Clip::new(
        ClipSource::Comp(inner.id),
        seconds(0),
        seconds(1),
        seconds(2),
        seconds(1),
    );
    let outer = scene(vec![layer(LayerKind::Sequence {
        clips: vec![clip].into(),
    })]);
    let comp = outer.id;
    let mut doc = Document::new();
    for scene in [outer, inner] {
        doc.items.push(ProjectItem::Composition(Arc::new(scene)));
    }
    let mut spec = ExportSpec::default();
    assert_eq!(models(&doc, comp, &spec), [model]);
    spec.range = Some((0, 30));
    assert!(models(&doc, comp, &spec).is_empty());
}

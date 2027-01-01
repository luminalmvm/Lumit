use super::*;
use lumit_core::model::{
    Composition, Layer, LayerKind, LinearColour, MediaRef, ProjectItem, Switches, TransformGroup,
};
use lumit_core::time::{CompTime, Duration, FrameRate, Rational};
use std::collections::HashMap;

fn footage_comp() -> (std::sync::Arc<Document>, Composition, Uuid) {
    let mut doc = Document::new();
    let item = Uuid::now_v7();
    doc.items
        .push(ProjectItem::Footage(lumit_core::model::FootageItem {
            sequence: None,
            id: item,
            name: "clip.mp4".into(),
            media: MediaRef {
                relative_path: "clip.mp4".into(),
                absolute_path: "/media/clip.mp4".into(),
                fingerprint: None,
                extra: serde_json::Map::new(),
            },
            extra: serde_json::Map::new(),
            colour_space: None,
            source_layer: None,
            interpretation: Default::default(),
        }));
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
        id: Uuid::now_v7(),
        name: "Scene".into(),
        width: 64,
        height: 64,
        frame_rate: FrameRate::new(30, 1).unwrap(),
        duration: Duration(Rational::new(4, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "clip".into(),
            kind: LayerKind::Footage { item },
            in_point: CompTime(Rational::ZERO),
            out_point: CompTime(Rational::new(4, 1).unwrap()),
            start_offset: CompTime(Rational::ZERO),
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
            tracking: Default::default(),
            effects: Vec::new(),
            styles: Vec::new(),
            switches: Switches::default(),
            extra: serde_json::Map::new(),
        }],
        markers: Vec::new(),
        motion_blur: Default::default(),
        extra: serde_json::Map::new(),
    };
    doc.items
        .push(ProjectItem::Composition(comp.clone().into()));
    (std::sync::Arc::new(doc), comp, item)
}

fn probed(item: Uuid) -> HashMap<Uuid, SourceProbe> {
    let mut probes = HashMap::new();
    probes.insert(
        item,
        SourceProbe::Video {
            fps: 30.0,
            width: 64,
            height: 64,
            frames: 120,
            audio: false,
        },
    );
    probes
}

#[test]
fn an_unprobed_source_makes_the_frame_unkeyable() {
    let (doc, comp, item) = footage_comp();
    let q = Quality::default();
    assert!(
        frame_key(&doc, &comp, 0, q, &crate::source::NoProbes).is_none(),
        "unprobed footage must make the frame unkeyable"
    );
    assert!(frame_key(&doc, &comp, 0, q, &probed(item)).is_some());
}

#[test]
fn each_resolution_tier_names_separately() {
    let (doc, comp, item) = footage_comp();
    let probes = probed(item);
    let full = frame_key(&doc, &comp, 0, Quality::default(), &probes).unwrap();
    let half = frame_key(
        &doc,
        &comp,
        0,
        Quality {
            divisor: 2,
            ..Quality::default()
        },
        &probes,
    )
    .unwrap();
    assert_ne!(full, half);
}

#[test]
fn each_colour_depth_names_separately() {
    let (doc, comp, item) = footage_comp();
    let (q, probes) = (Quality::default(), probed(item));
    let names = [8, 16, 32].map(|bits| {
        let mut doc = (*doc).clone();
        doc.colour_depth = lumit_core::model::ColourDepth::from_bits(bits);
        frame_key(&std::sync::Arc::new(doc), &comp, 0, q, &probes).unwrap()
    });
    assert_eq!(names[1], frame_key(&doc, &comp, 0, q, &probes).unwrap());
    assert_ne!(names[0], names[1]);
    assert_ne!(names[2], names[1]);
    assert_ne!(names[0], names[2]);
}

#[test]
fn reimport_at_the_same_path_retires_old_composites() {
    let (doc, comp, item) = footage_comp();
    let probes = probed(item);
    let name = |hash: &str| {
        let mut doc = (*doc).clone();
        let ProjectItem::Footage(f) = &mut doc.items[0] else {
            unreachable!()
        };
        f.media.fingerprint = Some(lumit_core::model::Fingerprint {
            size: 1024,
            mtime_secs: 1,
            head_tail_hash: hash.into(),
        });
        let doc = std::sync::Arc::new(doc);
        frame_key(&doc, &comp, 60, Quality::default(), &probes).unwrap()
    };
    assert_eq!(name("transparent"), name("transparent"));
    assert_ne!(name("opaque"), name("transparent"));
}

#[test]
fn a_file_saved_over_names_new_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("clip.mp4");
    std::fs::write(&path, b"first").unwrap();
    let (doc, comp, item) = footage_comp();
    let mut doc = (*doc).clone();
    if let Some(ProjectItem::Footage(f)) = doc.items.first_mut() {
        f.media.absolute_path = path.to_string_lossy().into_owned();
    }
    let doc = std::sync::Arc::new(doc);
    let (q, probes) = (Quality::default(), probed(item));
    let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();
    // Past the half second a stamp is believed for.
    std::thread::sleep(std::time::Duration::from_millis(600));
    std::fs::write(&path, b"second take").unwrap();
    assert_ne!(frame_key(&doc, &comp, 0, q, &probes).unwrap(), before);
}

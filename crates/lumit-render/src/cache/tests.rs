use super::*;
use lumit_core::model::{
    Composition, Layer, LayerKind, LinearColour, MediaRef, ProjectItem, Switches,
    TransformGroup,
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

#[test]
fn a_picture_free_edit_keeps_the_frames_and_a_move_retires_them() {
    let (doc, comp, item) = footage_comp();
    let (q, probes) = (Quality::default(), probed(item));
    let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();

    let mut renamed = comp.clone();
    renamed.layers[0].name = "a much better name".into();
    assert_eq!(
        frame_key(&doc, &renamed, 0, q, &probes).unwrap(),
        before,
        "renaming a layer cannot change the picture, so the frame survives"
    );

    let mut moved = comp.clone();
    moved.layers[0].transform.position_x = lumit_core::anim::Property::fixed(17.0);
    assert_ne!(
        frame_key(&doc, &moved, 0, q, &probes).unwrap(),
        before,
        "moving a layer does change the picture"
    );
}

#[test]
fn the_fill_walk_covers_the_work_area_once_leaning_forward() {
    let order = fill_walk_order(5, 0, 12);
    assert_eq!(order.len(), 12, "every work-area frame appears");
    let mut sorted = order.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), 12, "no frame appears twice");
    assert_eq!(order[0], 5, "the playhead's own frame comes first");
    let ahead = order.iter().take(5).filter(|f| **f > 5).count();
    assert!(ahead >= 3, "the walk leans forward, got {order:?}");
    assert_eq!(fill_walk_order(0, 0, 4), vec![0, 1, 2, 3]);
    assert_eq!(fill_walk_order(0, 0, 1), vec![0]);
    assert!(fill_walk_order(5, 0, 0).is_empty());
    assert!(fill_walk_order(0, 0, 0).is_empty());
    assert!(fill_walk_order(99, 0, 12).is_empty());
}

/// The work area defaults to the whole comp and is otherwise read in
/// A paint stroke is part of the layer's picture, so it must retire the
/// frames that were named before it existed.
///
/// It did not. The key hashed a layer's masks but never its paint, so a
/// brush drag changed no name, every cached frame stayed valid, and the
/// stroke was invisible until something else in the comp moved — which is
/// exactly the report: "after letting go the line you drew disappears and
/// nothing makes it reappear".
#[test]
fn a_paint_stroke_retires_the_frames_it_changes() {
    use lumit_core::paint::{PaintMode, PaintStroke};
    let (doc, comp, item) = footage_comp();
    let (q, probes) = (Quality::default(), probed(item));
    let before = frame_key(&doc, &comp, 0, q, &probes).unwrap();

    let stroke = |width: f64| PaintStroke {
        id: Uuid::from_u128(7),
        name: "Brush 1".into(),
        points: vec![(1.0, 2.0), (30.0, 40.0)],
        pressures: Vec::new(),
        colour: lumit_core::model::LinearColour([1.0, 0.0, 0.0, 1.0]),
        width,
        hardness: 1.0,
        shape: lumit_core::paint::BrushShape::Round,
        opacity: 100.0,
        start: lumit_core::anim::Property::zero(),
        end: lumit_core::anim::Property::fixed(100.0),
        mode: PaintMode::Paint,
        blend: lumit_core::model::BlendMode::Normal,
        clone_offset: (0.0, 0.0),
        extra: serde_json::Map::new(),
    };

    let mut painted = comp.clone();
    painted.layers[0].paint = vec![stroke(12.0)];
    let with_paint = frame_key(&doc, &painted, 0, q, &probes).unwrap();
    assert_ne!(
        with_paint, before,
        "a stroke changes the picture, so it must change the frame's name"
    );

    let mut wider = comp.clone();
    wider.layers[0].paint = vec![stroke(24.0)];
    assert_ne!(
        frame_key(&doc, &wider, 0, q, &probes).unwrap(),
        with_paint,
        "a stroke's width is part of what it draws"
    );

    // A layer with no paint must hash exactly as it always did, so adding
    // this did not throw away every frame banked before it.
    let mut unpainted = comp.clone();
    unpainted.layers[0].paint = Vec::new();
    assert_eq!(
        frame_key(&doc, &unpainted, 0, q, &probes).unwrap(),
        before,
        "an unpainted layer keeps the name it had"
    );
}

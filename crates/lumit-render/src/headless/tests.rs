#[cfg(any(
    all(windows, feature = "shared-texture"),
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

mod precomp_layers;
#[cfg(not(target_arch = "wasm32"))]
mod video;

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
        AUDIO_STREAMS
            .lock()
            .unwrap()
            .insert(item, (SoundSource::file(footage_path(f)), 1));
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

mod cache;
mod clip_shutter;
mod depths;
mod edges;
mod film_strip;
mod fixtures;
mod graph_fixtures;
mod graph_host;
mod graph_time;
mod matrix;
mod motion;
mod neutral_export;
mod particles;
mod playback;
mod scene;
mod sequence;
mod sound;
mod submission;

use fixtures::*;
use graph_fixtures::*;

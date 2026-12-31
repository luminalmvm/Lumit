use std::time::{Duration, Instant};

use super::*;
use crate::api::track::{fire_effect_action, planar_status, track_status, BridgeTrackStage};
use lumit_core::fx::effects::{stabilise, track_points};
use lumit_core::model::LayerKind;
use lumit_core::planes::{task_of_name, DEPTH, DEPTH_POINTS, REMOVE_BACKGROUND};
use lumit_core::roto::ROTO_BRUSH;
use lumit_core::track::{CAMERA_TRACK, PLANAR_TRACK};

const EFFECTS: [&str; 8] = [
    CAMERA_TRACK,
    PLANAR_TRACK,
    track_points::MATCH_NAME,
    DEPTH,
    DEPTH_POINTS,
    REMOVE_BACKGROUND,
    ROTO_BRUSH,
    stabilise::MATCH_NAME,
];

#[test]
fn analyse_starts_on_a_placed_video_and_on_a_clip_in_it() {
    let dir = tempfile::tempdir().expect("temp dir");
    let Some(file) = lumit_media::index::tests_support::fixture(dir.path()) else {
        return;
    };
    let project = LumitBridgeState::new_project(None).expect("a new project");
    let comp = project.new_composition("Scene".into(), None).expect("comp");
    let footage = project
        .import_footage(file.to_string_lossy().into_owned())
        .expect("imported");
    for (name, on_clip) in EFFECTS.iter().flat_map(|n| [(*n, false), (*n, true)]) {
        comp.add_footage_layer(&footage, None, None)
            .expect("placed");
        let layer = comp.get_layers().expect("layers").remove(0);
        let clips = |layer: &LayerReference| match layer.item().expect("layer").kind {
            LayerKind::Sequence { clips } => clips,
            other => panic!("a video is placed as clips, not {other:?}"),
        };
        let effect = if on_clip {
            let clip = clips(&layer)[0].id;
            layer.add_clip_effect(clip, name.into()).expect("on it");
            clips(&layer)[0].effects[0].id
        } else {
            layer.add_effect(name.into()).expect("on it");
            layer.item().expect("layer").effects[0].id
        };

        let press = |param: &str| fire_effect_action(layer.clone(), effect, param.into(), Some(0));
        let brush = name == ROTO_BRUSH;
        let until = Instant::now() + Duration::from_secs(60);
        let pressed = loop {
            match press(if brush { "propagate" } else { "analyse" }) {
                Err(BridgeError::AnalysisBusy) if !brush && Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                done => break done,
            }
        };
        let started = match pressed {
            Ok(()) => true,
            Err(BridgeError::AddonMissing) => task_of_name(name).is_some(),
            Err(BridgeError::AnalysisBusy) => brush,
            Err(_) => false,
        };
        assert!(started, "{name}, on a clip {on_clip}: {pressed:?}");
        let stage = match name {
            CAMERA_TRACK => track_status(layer.clone()).stage,
            PLANAR_TRACK | track_points::MATCH_NAME => planar_status(layer.clone(), effect).stage,
            _ => BridgeTrackStage::Queued,
        };
        assert_ne!(stage, BridgeTrackStage::Idle, "{name}, on a clip {on_clip}");
        let _ = press("cancel");
    }
}

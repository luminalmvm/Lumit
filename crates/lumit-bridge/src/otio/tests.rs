use super::{read, time_json, write, Issue, Progress};
use crate::api::composition::BridgeCompSettings;
use crate::api::project::ProjectReference;
use lumit_core::edits::{base_layer, centred_transform};
use lumit_core::model::{Document, LayerKind};
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use lumit_core::sequence::{Clip, ClipSource};
use lumit_core::time::{FrameRate, Rational};
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

fn span(frames: i64) -> Value {
    json!({"OTIO_SCHEMA": "TimeRange.1",
        "start_time": {"OTIO_SCHEMA": "RationalTime.1", "rate": 25.0, "value": 0.0},
        "duration": {"OTIO_SCHEMA": "RationalTime.1", "rate": 25.0, "value": frames}})
}

fn clip(name: &str, range: Value) -> Value {
    json!({"OTIO_SCHEMA": "Clip.2", "name": name, "source_range": range, "metadata": {},
        "effects": [], "markers": [], "media_references": {}})
}

fn row(name: &str, kind: &str, children: Value) -> Value {
    json!({"OTIO_SCHEMA": "Track.1", "name": name, "kind": kind, "children": children,
        "source_range": null, "effects": [], "markers": []})
}

fn read(tracks: Value) -> super::Result<read::Import> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cut.otio");
    let timeline = json!({"OTIO_SCHEMA": "Timeline.1", "name": "Cut", "metadata": {},
        "tracks": {"OTIO_SCHEMA": "Stack.1", "children": tracks}});
    std::fs::write(&path, timeline.to_string()).unwrap();
    let stop = AtomicBool::new(false);
    read::read(&path, &mut Progress::new(&stop, &mut |_| {}))
}

#[test]
fn an_unusual_track_or_clip_is_listed_and_the_rest_comes_in() {
    let imported = read(json!([
        row(
            "Pictures",
            "Video",
            json!([
                clip("first", span(50)),
                clip("nameless range", Value::Null),
                clip("second", span(25)),
            ])
        ),
        row("Subtitles", "Data", json!([clip("words", span(25))])),
    ]))
    .unwrap();
    assert_eq!(imported.layers.len(), 1);
    let LayerKind::Sequence { clips } = &imported.layers[0].kind else {
        panic!("a sequence layer");
    };
    assert_eq!(clips.len(), 2);
    assert_eq!(clips[1].place_start, Rational::new(2, 1).unwrap());
    for name in ["nameless range", "Subtitles"] {
        assert!(imported.issues.contains(&(Issue::Omitted, name.to_owned())));
    }
    assert!(read(json!([row("Subtitles", "Data", json!([]))])).is_err());
}

#[test]
fn whole_frames_are_written_as_whole_numbers() {
    for rate in [
        FrameRate::FPS_25,
        FrameRate::new(24_000, 1001).unwrap(),
        FrameRate::new(60_000, 1001).unwrap(),
    ] {
        for frame in 0..5000 {
            let at = rate.time_of_frame(frame).unwrap().0;
            assert_eq!(time_json(at, rate)["value"].as_f64(), Some(frame as f64));
        }
    }
}

fn seconds(n: i64) -> Rational {
    Rational::new(n, 1).unwrap()
}

fn footage(start: i64, length: i64) -> Clip {
    Clip::new(
        ClipSource::Footage(Uuid::now_v7()),
        Rational::ZERO,
        seconds(length),
        seconds(start),
        seconds(length),
    )
}

fn written(clips: Vec<Clip>, sound: bool) -> (Value, super::Issues) {
    let mut settings = BridgeCompSettings::defaults();
    settings.fps_num = 25;
    settings.fps_den = 1;
    let mut doc = Document::new();
    let (id, ops) =
        ProjectReference::new_comp_ops(&doc, "Cut".into(), Some(settings), None).unwrap();
    for op in ops {
        lumit_core::ops::apply(&mut doc, &op).unwrap();
    }
    let mut comp = doc.comp(id).unwrap().clone();
    let mut layer = base_layer(
        "Row".into(),
        LayerKind::Sequence {
            clips: clips.into(),
        },
        comp.duration.0,
        centred_transform(1920.0, 1080.0, 1920, 1080),
    );
    layer.audio_only = sound;
    comp.layers.push(layer);
    let stop = AtomicBool::new(false);
    let mut told = |_| {};
    let (data, issues) = write::prepare(&doc, &comp, &mut Progress::new(&stop, &mut told)).unwrap();
    (serde_json::from_slice(&data).unwrap(), issues)
}

#[test]
fn a_sound_inside_another_is_written_on_a_track_of_its_own() {
    let clips = vec![footage(0, 9), footage(3, 2), footage(8, 2)];
    let (timeline, _) = written(clips, true);
    let rows = timeline["tracks"]["children"].as_array().unwrap();
    let count = |row: &Value| {
        let children = row["children"].as_array().unwrap();
        children
            .iter()
            .filter(|c| super::schema(c) == "Clip")
            .count()
    };
    assert_eq!(rows.iter().map(count).collect::<Vec<_>>(), [2, 1]);
}

#[test]
fn a_clip_whose_picture_is_changed_is_listed() {
    let written = |clip: Clip| written(vec![clip], false).1;
    let plain = footage(0, 2);
    assert!(!written(plain.clone())
        .iter()
        .any(|(kind, _)| matches!(kind, Issue::Picture | Issue::Transition)));

    let mut placed = plain.clone();
    placed.placement = Some(Box::new(PicturePlacement::new(
        (1920.0, 1080.0),
        (1920.0, 1080.0),
        Sizing::Fit,
    )));
    assert!(written(placed).iter().any(|i| i.0 == Issue::Picture));

    let mut edged = plain;
    edged.edges[0] =
        lumit_core::sequence::transition::fresh("linear_wipe", None, 1920.0, 1080.0).map(Box::new);
    assert!(edged.edges[0].is_some());
    assert!(written(edged).iter().any(|i| i.0 == Issue::Transition));
}

use super::*;

#[test]
fn a_marker_added_while_beats_are_detected_is_kept() {
    use crate::api::beats::BridgeBeatOptions;
    use crate::api::composition::BridgeMarker;

    let dir = tempfile::tempdir().expect("temp dir");
    let clicks = dir.path().join("clicks.wav");
    std::fs::write(&clicks, click_wav()).expect("wrote the fixture");
    let project = LumitBridgeState::new_project(None).expect("project");
    let comp = add_comp(&project, "Cut");
    let footage = project
        .import_footage(clicks.to_string_lossy().into_owned())
        .expect("imported");
    comp.add_footage_layer(&footage, false, None, None)
        .expect("placed");
    let music = comp.get_layers().expect("layers").remove(0);
    if !music.has_audio().expect("asked") {
        return;
    }

    let options = BridgeBeatOptions {
        sensitivity_percent: 80,
        min_spacing_ms: 200,
        bpm_override: 120.0,
        ..BridgeBeatOptions::standard()
    };
    let mut added = false;
    let found = comp
        .detect_beats_reporting(options, &mut |_| {
            if !std::mem::replace(&mut added, true) {
                comp.set_markers(vec![BridgeMarker {
                    duration_frames: None,
                    colour: None,
                    is_beat: false,
                    id: Uuid::now_v7(),
                    time: crate::api::effect::BridgeRational { num: 1, den: 2 },
                    label: "Chorus".into(),
                }])
                .expect("a marker of my own");
            }
        })
        .expect("detected");
    assert!(added && found.placed > 0);
    let markers = comp.get_markers().expect("markers");
    assert!(markers.iter().any(|m| m.label == "Chorus"));
}

#[cfg(feature = "media")]
use super::caps::format_caps;
use super::*;

/// A zero size, a zero rate and a negative range all mean "the
/// composition's own", which is what the dialogue's untouched fields say —
/// never a frame of 0×0 or a range of nothing.
#[test]
#[cfg(feature = "media")]
fn the_untouched_fields_mean_the_composition_s_own() {
    let resolved = to_export_spec(&BridgeExportSpec::default(), 640, 360).unwrap();
    assert_eq!(resolved.target, None, "zero size is the comp's own frame");
    assert_eq!(resolved.fps, None, "zero rate is the comp's own");
    assert_eq!(resolved.range, None, "a negative range is the work area");
    assert_eq!(resolved.resample, lumit_core::pixels::Resample::High);

    let spec = BridgeExportSpec {
        width: 1920,
        height: 1080,
        fps: 29.97,
        range_start_frame: 12,
        range_end_frame: 48,
        ..BridgeExportSpec::default()
    };
    let resolved = to_export_spec(&spec, 640, 360).unwrap();
    assert_eq!(resolved.target, Some((1920, 1080)));
    assert_eq!(resolved.fps, Some(29.97));
    assert_eq!(resolved.range, Some((12, 48)));

    // A backwards range is no range rather than a clamped one: it is a slip
    // of the fingers, not an instruction.
    let backwards = BridgeExportSpec {
        range_start_frame: 48,
        range_end_frame: 12,
        ..BridgeExportSpec::default()
    };
    assert_eq!(to_export_spec(&backwards, 640, 360).unwrap().range, None);
}

#[test]
#[cfg(feature = "media")]
fn a_still_stems_and_captions_are_exports_of_their_own() {
    let asked = |codec: &str| {
        let spec = BridgeExportSpec {
            codec: codec.into(),
            fps: 60.0,
            range_start_frame: 12,
            range_end_frame: 40,
            ..BridgeExportSpec::default()
        };
        to_export_spec(&spec, 640, 360).unwrap()
    };
    let still = asked("png_still");
    assert_eq!((still.range, still.fps), (Some((12, 13)), None));
    let stems = asked("wav_stems");
    assert!(stems.stems && stems.range == Some((12, 40)));
    assert_eq!(
        asked("vtt").captions,
        CaptionsOut::File(SubtitleFormat::Vtt)
    );
    for codec in ["png_still", "wav_stems", "vtt"] {
        assert!(asked(codec).check().is_ok(), "{codec}");
    }
}

#[test]
fn the_crop_answers_the_typed_insets_or_the_region() {
    let typed = BridgeExportSpec {
        crop_top: 10,
        crop_left: 20,
        crop_bottom: 30,
        crop_right: 40,
        ..BridgeExportSpec::default()
    };
    let crop = crop_for(&typed, 1000, 500);
    assert_eq!(
        (crop.top, crop.left, crop.bottom, crop.right),
        (10, 20, 30, 40)
    );
    assert_eq!((crop.width, crop.height), (940, 460));

    let region = BridgeExportSpec {
        use_region_of_interest: true,
        region: vec![0.25, 0.0, 0.75, 1.0],
        ..typed.clone()
    };
    let crop = crop_for(&region, 1000, 500);
    assert_eq!((crop.left, crop.right), (250, 250));
    assert_eq!((crop.width, crop.height), (500, 500));

    let degenerate = BridgeExportSpec {
        region: vec![0.5, 0.5, 0.5, 0.5],
        ..region
    };
    assert_eq!(crop_for(&degenerate, 1000, 500).left, 20);
}

#[test]
#[cfg(feature = "media")]
fn a_spec_survives_the_round_trip_through_the_engine_s_own() {
    let spec = BridgeExportSpec {
        preset: String::new(),
        codec: "tiff".to_owned(),
        width: 1280,
        height: 720,
        bitrate_mbps: 0.0,
        peak_mbps: 0.0,
        bitrate_auto: false,
        fps: 24.0,
        range_start_frame: 5,
        range_end_frame: 25,
        include_audio: false,
        audio_bit_rate: 192_000,
        depth: 16,
        alpha_channel: true,
        straight_alpha: true,
        colour_space: String::new(),
        crop_top: 1,
        crop_left: 2,
        crop_bottom: 3,
        crop_right: 4,
        use_region_of_interest: false,
        region: Vec::new(),
        metadata: vec![
            BridgeMetadataField {
                key: "title".to_owned(),
                value: "Scene 1".to_owned(),
            },
            BridgeMetadataField {
                key: "artist".to_owned(),
                value: "Nobody".to_owned(),
            },
        ],
        quality_divisor: 2,
        effects: false,
        honour_solo: false,
        // The sound settings come back *resolved*, never as the zero that
        // asked for the default: a preset the dialogue loads has to fill a
        // dropdown, and "whatever the default is" selects nothing. So the
        // round trip is exact only from a spec that states them, which is
        // exactly what a saved preset is.
        audio_rate: 48_000,
        audio_depth: 16,
        audio_channels: 2,
        ..BridgeExportSpec::default()
    };
    let resolved = to_export_spec(&spec, 1920, 1080).unwrap();
    let back = from_export_spec(&resolved).unwrap();
    assert_eq!(back, spec);
    let mut older = serde_json::to_value(&resolved).unwrap();
    older["render"]["disk_cache"] = "ReadOnly".into();
    let older = serde_json::from_value(older).unwrap();
    assert_eq!(from_export_spec(&older).unwrap(), spec);
    assert_eq!(
        resolved.metadata.iter().map(|(k, _)| k).collect::<Vec<_>>(),
        ["title", "artist"],
        "metadata keeps the order it was given — the order lands in the file"
    );
}

#[test]
#[cfg(feature = "media")]
fn a_part_of_a_megabit_and_a_max_size_come_back_as_they_went() {
    let of = |bitrate_mbps, max_bytes| BridgeExportSpec {
        bitrate_mbps,
        max_bytes,
        bitrate_auto: max_bytes > 0,
        ..BridgeExportSpec::default()
    };
    for spec in [of(0.4, 0), of(16.0, 0), of(0.0, 10_000_000)] {
        let back = from_export_spec(&to_export_spec(&spec, 1920, 1080).unwrap()).unwrap();
        assert_eq!(
            (back.bitrate_mbps, back.max_bytes, back.bitrate_auto),
            (spec.bitrate_mbps, spec.max_bytes, spec.bitrate_auto)
        );
        let kept = serde_json::to_value(&spec).unwrap();
        assert_eq!(kept["bitrate_mbps"].is_u64(), spec.bitrate_mbps != 0.4);
        assert_eq!(
            serde_json::from_value::<BridgeExportSpec>(kept).unwrap(),
            spec
        );
    }
    let rate = |spec: &BridgeExportSpec| resolved_bitrate(spec, (1920, 1080), 30.0, 1800);
    assert_eq!(rate(&of(0.4, 0)), 400_000);
    let fits = rate(&of(0.0, 10_000_000));
    assert!((900_000..1_000_000).contains(&fits), "{fits}");
    assert_eq!(rate(&of(0.0, 100_000)), 0);
    let master = BridgeExportSpec {
        codec: "prores_hq".into(),
        ..of(0.0, 10_000_000)
    };
    let master = to_export_spec(&master, 1920, 1080).unwrap();
    assert_eq!(master.bitrate, lumit_render::export::Bitrate::Auto);
}

/// `export_audio_rates` is one list standing in for every format's, so it is
/// asserted against `FormatCaps` itself for every format there is — which is
/// what makes the flattening safe rather than merely tidy.
#[test]
#[cfg(feature = "media")]
fn the_caps_row_says_what_the_engine_says() {
    use lumit_render::export::EXPORT_AUDIO_RATES;

    assert_eq!(audio_rates(), EXPORT_AUDIO_RATES.to_vec());

    for codec in [
        "h264",
        "hevc",
        "prores_proxy",
        "prores_lt",
        "prores_422",
        "prores_hq",
        "prores_4444",
        "prores_4444xq",
        "hap",
        "hap_alpha",
        "hap_q",
        "dnxhr_sq",
        "dnxhr_hqx",
        "cineform",
        "ffv1",
        "utvideo",
        "magicyuv",
        "jpeg2000",
        "mpeg2",
        "mjpeg",
        "png",
        "tiff",
        "m4a",
        "wav",
        "flac",
    ] {
        let engine = export_format(codec).unwrap().caps();

        // Rates do not vary by format: a format either carries sound and
        // carries all of them, or carries none — which is what lets
        // `export_audio_rates` be one call rather than a caps row.
        if engine.audio {
            assert_eq!(engine.audio_rates, EXPORT_AUDIO_RATES, "{codec}");
        } else {
            assert!(engine.audio_rates.is_empty(), "{codec}");
        }
    }

    // The names are the ones `colour_space` is set with, and the default
    // space is the empty string so a spec that never sets one is the space
    // every export has always written in.
    assert!(format_caps("h264").colour_spaces.contains(&String::new()));
    assert!(format_caps("h264")
        .colour_spaces
        .contains(&"rec2020".to_owned()));
    assert!(format_caps("png").colour_spaces == vec![String::new()]);
    assert!(format_caps("wav").colour_spaces.is_empty());
}

#[test]
#[cfg(feature = "media")]
fn a_container_and_codec_keep_their_key_and_their_file_ending() {
    use lumit_render::export::container::Container;
    let mut pairs = 0;
    for codec in [
        "h264",
        "hevc",
        "av1",
        "prores_hq",
        "hap",
        "qtrle",
        "vp9",
        "dnxhr_lb",
        "dnxhr_sq",
        "dnxhr_hq",
        "dnxhr_hqx",
        "dnxhr_444",
        "cineform",
        "ffv1",
        "utvideo",
        "magicyuv",
        "jpeg2000",
        "mpeg2",
        "mjpeg",
    ] {
        for container in Container::ALL.map(Container::extension) {
            for sound in ["aac", "pcm", "opus"] {
                let Ok(format) = export_format(&format!("{codec}.{container}.{sound}")) else {
                    continue;
                };
                let key = format_key(format);
                assert_eq!(export_format(&key), Ok(format));
                let sent = serde_json::to_string(&format).unwrap();
                assert_eq!(serde_json::from_str::<ExportFormat>(&sent).unwrap(), format);
                assert!(key.starts_with(codec) && format_caps(&key).video);
                let named = with_format_extension("film", &key);
                assert_eq!(named, format!("film.{container}"));
                pairs += 1;
            }
        }
    }
    assert_eq!(pairs, 91);
    assert_eq!(pairs::in_file("h264", "film.mov".as_ref()), "h264.mov.aac");
    assert_eq!(pairs::in_file("h264.mov.pcm", "film.mp4".as_ref()), "h264");
    assert_eq!(pairs::in_file("av1", "film.mp4".as_ref()), "av1.mp4.aac");
    let mut deep = BridgeExportSpec {
        codec: "h264.mov.pcm".into(),
        audio_depth: 24,
        ..BridgeExportSpec::default()
    };
    pairs::settle(&mut deep, "film.mov".as_ref());
    assert_eq!(deep.audio_depth, 24);
    pairs::settle(&mut deep, "film.mp4".as_ref());
    assert_eq!((deep.codec.as_str(), deep.audio_depth), ("h264", 16));
    for bad in [
        "prores_hq.mp4.aac",
        "h264.mov",
        "png.mov.aac",
        "h264.mov.aac.",
    ] {
        assert!(export_format(bad).is_err(), "{bad}");
    }
}

#[test]
#[cfg(feature = "media")]
fn keep_both_finds_a_name_that_writes_over_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
    std::fs::write(at("shot.mp4"), b"").unwrap();
    std::fs::write(at("shot_2.mp4"), b"").unwrap();
    let burn = BridgeCaptionsOut::Burn;
    assert!(taken::path_taken(&at("shot.mp4"), "h264", burn, &[]));
    assert_eq!(
        taken::free_path(&at("shot.mp4"), "h264", burn, &[]),
        at("shot_3.mp4")
    );
    assert_eq!(
        taken::free_path(&at("shot_2.mp4"), "h264", burn, &[]),
        at("shot_3.mp4")
    );
    std::fs::write(at("take_7.mp4"), b"").unwrap();
    assert_eq!(
        taken::free_path(&at("take_7.mp4"), "h264", burn, &[]),
        at("take_7_2.mp4")
    );

    std::fs::write(at("frames.00001.png"), b"").unwrap();
    assert!(taken::path_taken(&at("frames.png"), "png", burn, &[]));
    assert_eq!(
        taken::free_path(&at("frames.png"), "png", burn, &[]),
        at("frames_2.png")
    );
    assert!(!taken::path_taken(&at("other.png"), "png", burn, &[]));
    assert_eq!(
        to_reveal(&at("frames.png")),
        Some(at("frames.00001.png").into())
    );
    assert_eq!(to_reveal(&at("other.png")), None);

    std::fs::write(at("talk.en.srt"), b"").unwrap();
    assert!(!taken::path_taken(&at("talk.mp4"), "h264", burn, &[]));
    assert!(taken::path_taken(
        &at("talk.mp4"),
        "h264",
        BridgeCaptionsOut::Srt,
        &[]
    ));
    assert!(!taken::path_taken(
        &at("talk.mp4"),
        "h264",
        BridgeCaptionsOut::Vtt,
        &[]
    ));
}

#[test]
fn a_file_name_says_which_preset_it_came_from() {
    let named = |preset, template| names::export_default_file_name(preset, "Intro", template);
    let both = "{comp} {preset}";
    assert_eq!(named("YouTube 1080p60", both), "Intro youtube-1080p60.mp4");
    assert_eq!(named("YouTube 4K", both), "Intro YouTube 4K.mp4");
    assert_eq!(named("Client: rough", both), "Intro Client_ rough.mp4");
    assert_eq!(named("", both), "Intro export.mp4");
    assert_eq!(named("Client: rough", ""), "export.mp4");
}

#[cfg(all(feature = "media", not(target_arch = "wasm32")))]
#[test]
fn an_export_keeps_all_that_was_analysed_before_its_project_closed() {
    use crate::api::composition::BridgeCompSettings;
    use crate::api::effect::BridgeRational;
    use crate::api::state::LumitBridgeState;
    use lumit_core::fx::builtins::instantiate;
    use lumit_core::roto::{RotoBlock, RotoPrompt, ROTO_BRUSH};
    use lumit_media::encode::sequence_frame_path;
    use lumit_render::{planes, roto, track};
    use lumit_track::solve::{CameraSolve, PoseSource, SolveSegment, SolvedPose};
    use std::sync::Arc;
    use std::time::Duration;
    use uuid::Uuid;

    let _store = crate::api::tests::track_store_test();
    let _queue = crate::api::tests::export_queue_test();
    let project = LumitBridgeState::new_project(None).unwrap();
    let settings = BridgeCompSettings {
        name: "Shot".into(),
        width: 64,
        height: 48,
        fps_num: 25,
        fps_den: 1,
        duration: BridgeRational { num: 1, den: 1 },
        background: [0.0, 0.0, 0.0, 1.0],
        shutter_angle: 180.0,
        motion_blur_samples: 16,
        motion_blur_limit: 128,
    };
    let comp = project
        .new_composition("Shot".into(), Some(settings))
        .unwrap();
    let footage = project.import_footage("tracked.mov".into()).unwrap();
    comp.add_footage_layer(&footage, None, None).unwrap();
    let shot = comp.get_layers().unwrap().remove(0);
    shot.add_effect(lumit_core::track::CAMERA_TRACK.to_owned())
        .unwrap();
    crate::api::track::add_solved_camera(shot.clone()).unwrap();
    let solid = comp.add_solid_layer(None).unwrap();
    let store = project.state().unwrap().read().unwrap().store.clone();
    let mut doc = store.snapshot();
    let scene = Arc::make_mut(&mut doc).comp_mut(comp.id()).unwrap();
    scene
        .layers
        .iter_mut()
        .find(|l| l.id == shot.id())
        .unwrap()
        .switches
        .visible = false;
    let layer = scene
        .layers
        .iter_mut()
        .find(|l| l.id == solid.id())
        .unwrap();
    layer.switches.three_d = true;
    let depth = instantiate(lumit_core::planes::DEPTH).unwrap();
    let mut brush = instantiate(ROTO_BRUSH).unwrap();
    brush.roto = Some(RotoBlock {
        base_frame: Some(0),
        prompts: vec![RotoPrompt {
            id: Uuid::now_v7(),
            frame: 0,
            points: vec![(12.0, 12.0)],
            labels: vec![1],
        }],
        ..RotoBlock::default()
    });
    let (depth_id, brush_id) = (depth.id, brush.id);
    layer.effects = vec![depth, brush];
    store.replace_document((*doc).clone());

    let plane = planes::PlaneOut {
        width: 64,
        height: 48,
        kind: planes::PlaneKind::Depth,
        data: (0..64 * 48)
            .flat_map(|i| ((i % 64 * 1000) as u16).to_le_bytes())
            .collect(),
    };
    let depth_frames: Vec<_> = (0..6).map(|frame| (frame, plane.clone())).collect();
    let matte: Vec<u8> = (0..64 * 48)
        .map(|i| if i % 64 < 32 { 255 } else { 0 })
        .collect();
    let mattes: Vec<_> = (0..6)
        .map(|frame| (frame, [1; 32], matte.clone()))
        .collect();
    let solve = CameraSolve {
        poses: (0..6)
            .map(|frame| SolvedPose {
                frame,
                rotation: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                position: [32.0 + frame as f64, 24.0, -64.0],
                segment: 0,
                focal_px: 64.0,
                mean_reprojection_px: 0.0,
                source: PoseSource::Keyframe,
            })
            .collect(),
        segments: vec![SolveSegment {
            first_frame: 0,
            last_frame: 5,
            focal_px: 64.0,
            ramp: false,
        }],
        points: vec![],
        keyframes: vec![0, 5],
        mean_reprojection_px: 0.0,
        notes: vec![],
    };
    let dir = tempfile::tempdir().unwrap();
    let queue = |name: &str| {
        let spec = BridgeExportSpec {
            codec: "png".into(),
            range_start_frame: 0,
            range_end_frame: 6,
            include_audio: false,
            ..BridgeExportSpec::default()
        };
        let path = dir.path().join(name);
        let out = path.to_str().unwrap();
        let id = queue_add(doc.clone(), comp.id(), "Shot".into(), &spec, out, false).unwrap();
        (id, path)
    };
    let state = |id| {
        let rows = queue_list();
        rows.into_iter().find(|row| row.id == id).unwrap().state
    };
    let until = std::time::Instant::now() + Duration::from_secs(180);
    let wait = || {
        assert!(std::time::Instant::now() < until, "the queue has stopped");
        std::thread::sleep(Duration::from_millis(5));
    };
    let frames = |(id, path): (u32, std::path::PathBuf)| loop {
        match state(id) {
            QueueRowState::Done { .. } => {
                let read = |n| std::fs::read(sequence_frame_path(&path, n)).unwrap();
                let read = (1..=6).map(read).collect::<Vec<_>>();
                queue_remove(id);
                break Some(read);
            }
            QueueRowState::Failed(error) if error.starts_with("export renderer:") => {
                lumit_gpu::no_adapter();
                break None;
            }
            QueueRowState::Failed(error) => panic!("{error}"),
            _ => wait(),
        }
    };

    let bare = queue("bare.png");
    queue_start();
    let Some(bare) = frames(bare) else {
        project.close().unwrap();
        return;
    };
    let paused = |export: &(u32, std::path::PathBuf)| {
        queue_start();
        queue_pause(export.0, true);
        while !matches!(state(export.0), QueueRowState::Running { total: 6, .. }) {
            wait();
        }
    };
    let edited = queue("edited.png");
    paused(&edited);
    let early = queue("early.png");
    planes::publish(
        depth_id,
        planes::run_from_planes(25.0, 6, "test", &depth_frames).unwrap(),
    );
    roto::publish(
        brush_id,
        roto::run_from_planes(64, 48, 25.0, 6, &mattes).unwrap(),
    );
    track::publish(footage.id(), 25.0, 6, solve);
    let mut changed = lumit_core::model::Document::clone(&doc);
    changed.notes = "An edit".into();
    let (changed, id) = (Arc::new(changed), edited.0);
    assert!(driving::snapshots::update_snapshot(
        id,
        comp.id(),
        changed,
        false
    ));
    let edited = frames(edited).unwrap();
    let whole = queue("whole.png");
    queue_start();
    let (early, whole) = (frames(early).unwrap(), frames(whole).unwrap());
    assert!(bare != whole, "the analyses are not in the picture");
    assert!(
        early == whole,
        "an export missed what was analysed after it was queued"
    );
    assert!(edited == whole, "an export resumed with edits missed it");

    let (running, waiting) = (queue("running.png"), queue("waiting.png"));
    let held = Arc::downgrade(&track::solved(footage.id(), 0).unwrap());
    paused(&running);
    project.close().unwrap();
    let next = LumitBridgeState::new_project(None).unwrap();
    assert!(planes::analysed(depth_id).is_none());
    assert!(track::solved(footage.id(), 0).is_none());
    assert!(roto::propagated(brush_id).is_none());
    queue_pause(running.0, false);
    for export in [running, waiting] {
        assert!(
            frames(export).unwrap() == whole,
            "File > New changed an export"
        );
    }
    while held.upgrade().is_some() {
        wait();
    }
    next.close().unwrap();
}

#[cfg(feature = "media")]
#[test]
fn a_row_says_when_its_composition_or_its_files_have_changed() {
    use crate::api::composition::CompositionReference;
    use crate::api::state::LumitBridgeState;
    use lumit_media::encode::sequence_frame_path;

    let _queue = crate::api::tests::export_queue_test();
    let project = LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Outer".into(), None).unwrap();
    let other = project.new_composition("Other".into(), None).unwrap();
    let solid = comp.add_solid_layer(None).unwrap().id();
    comp.precompose(vec![solid], "Inner".into(), true, false, None)
        .unwrap();
    let packed = comp.composition().unwrap().layers[0].kind.clone();
    let lumit_core::model::LayerKind::Precomp { comp: inner } = packed else {
        panic!("not nested");
    };
    let inner = CompositionReference::new(project.id, inner);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let spec = BridgeExportSpec {
        codec: "png".into(),
        range_start_frame: 0,
        range_end_frame: 3,
        ..BridgeExportSpec::default()
    };
    let id = comp
        .queue_export(spec, path.to_str().unwrap().into(), false)
        .unwrap();
    let facts = || {
        driving::facts::pass_for_test();
        let row = queue_list().into_iter().find(|row| row.id == id).unwrap();
        (row.facts.edited, row.facts.missing, row.facts.frames)
    };
    assert_eq!(facts(), (false, false, 3));
    other.add_solid_layer(None).unwrap();
    assert_eq!(facts(), (false, false, 3));
    inner.add_solid_layer(None).unwrap();
    assert_eq!(facts(), (true, false, 3));

    queue_done_for_test(id);
    assert_eq!(facts(), (true, true, 3));
    for n in 1..=4 {
        std::fs::write(sequence_frame_path(&path, n), b"").unwrap();
    }
    assert_eq!(facts(), (true, false, 3));
    assert_eq!(driving::finished::files(id).len(), 3);
    queue_remove(id);
    project.close().unwrap();
}

#[cfg(feature = "media")]
#[test]
fn an_export_knows_its_project_from_another_with_the_same_compositions() {
    use crate::api::state::LumitBridgeState;

    let _queue = crate::api::tests::export_queue_test();
    let dir = tempfile::tempdir().unwrap();
    let project = LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Titles".into(), None).unwrap();
    let id = comp
        .queue_export(
            BridgeExportSpec {
                codec: "png".into(),
                ..BridgeExportSpec::default()
            },
            dir.path().join("shot.png").to_str().unwrap().into(),
            false,
        )
        .unwrap();
    let facts = || {
        driving::facts::pass_for_test();
        let row = queue_list().into_iter().find(|row| row.id == id).unwrap();
        let facts = crate::api::export::finished::facts(&row);
        (facts.elsewhere, facts.edited)
    };
    comp.add_solid_layer(None).unwrap();
    assert_eq!(facts(), (false, true));

    let own = project.state().unwrap().read().unwrap().store.snapshot().id;
    let set_id = |id| {
        let state = project.state().unwrap();
        let mut state = state.write().unwrap();
        let mut doc = (*state.store.snapshot()).clone();
        doc.id = id;
        state.store = std::sync::Arc::new(lumit_core::store::DocumentStore::new(doc));
    };
    set_id(uuid::Uuid::now_v7());
    assert_eq!(facts(), (true, false));
    assert!(!comp.update_export_snapshot(id).unwrap());
    set_id(own);
    assert_eq!(facts(), (false, true));
    assert!(comp.update_export_snapshot(id).unwrap());
    queue_remove(id);
    project.close().unwrap();
}

#[cfg(feature = "media")]
#[test]
fn a_waiting_export_keeps_its_pictures_when_the_trimmed_edit_replaces_its_own() {
    use crate::api::effect::BridgeRational;
    use crate::api::layer::BridgeSpan;
    use crate::api::state::LumitBridgeState;

    let _queue = crate::api::tests::export_queue_test();
    let project = LumitBridgeState::new_project(None).unwrap();
    let comp = project.new_composition("Shot".into(), None).unwrap();
    comp.add_solid_layer(None).unwrap();
    let (num, den) = {
        let settings = comp.get_settings().unwrap();
        (i64::from(settings.fps_num), i64::from(settings.fps_den))
    };
    let at = |frame: i64| BridgeRational {
        num: frame * den,
        den: num,
    };
    let dir = tempfile::tempdir().unwrap();
    let queue = |start: i64, end: i64| {
        let spec = BridgeExportSpec {
            codec: "png".into(),
            range_start_frame: start,
            range_end_frame: end,
            ..BridgeExportSpec::default()
        };
        let out = dir.path().join(format!("{start}.png"));
        comp.queue_export(spec, out.to_string_lossy().into_owned(), false)
            .unwrap()
    };
    let (inside, across) = (queue(150, 250), queue(180, 600));
    let trim = |start: i64, end: i64| {
        comp.set_work_area(Some(BridgeSpan {
            in_point: at(start),
            out_point: at(end),
            start_offset: at(0),
        }))
        .unwrap();
        comp.trim_to_work_area().unwrap();
    };
    trim(100, 200);
    let range = |id| {
        let rows = queue_list();
        rows.into_iter().find(|row| row.id == id).unwrap().range
    };
    assert_eq!(range(inside), Some((150, 250)));
    for id in [inside, across] {
        assert!(comp.update_export_snapshot(id).unwrap());
    }
    assert_eq!(range(inside), Some((50, 100)));
    assert_eq!(range(across), Some((80, 100)));

    trim(0, 90);
    for id in [inside, across] {
        assert!(comp.update_export_snapshot(id).unwrap());
    }
    assert_eq!(range(inside), Some((50, 90)));
    assert_eq!(range(across), Some((80, 90)));
    for id in [inside, across] {
        queue_remove(id);
    }
    project.close().unwrap();
}

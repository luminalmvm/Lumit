use super::*;

/// **A view names its frames apart rather than leaving them nameless.** The
/// look is baked into the display-encoded pixels the tiers hold, so a frame
/// under one is a different picture and takes a different name — which is
/// what lets the caches keep working while an exposure is dialled in, where
/// the old rule switched all three off for as long as a control was
/// engaged. Neutral keeps the name it always had, so frames banked before
/// this still come back. Needs no adapter — naming is a hash of the
/// document, not a render.
#[test]
fn a_view_names_its_frames_apart_rather_than_leaving_them_nameless() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 8, 8);
    let doc = store.snapshot();
    let q = crate::plan::Quality::default();

    let neutral = r.frame_key(&doc, comp_id, 0, q);
    assert!(neutral.is_some(), "a neutral view names its frames");
    assert_eq!(
        r.frame_key_presynced(&doc, comp_id, 0, q),
        neutral,
        "both naming entry points agree while neutral"
    );

    let mut seen = vec![neutral];
    for view in [
        lumit_gpu::DisplayParams::from_stops(1.0, false),
        lumit_gpu::DisplayParams::from_stops(0.0, true),
        lumit_gpu::DisplayParams::from_stops(-2.3, true),
    ] {
        r.set_display_view(view);
        let named = r.frame_key(&doc, comp_id, 0, q);
        assert!(named.is_some(), "{view:?} must still name the frame");
        assert!(
            !seen.contains(&named),
            "{view:?} must not share a name with a look already seen"
        );
        assert_eq!(
            r.frame_key_presynced(&doc, comp_id, 0, q),
            named,
            "{view:?}: both naming entry points must agree under a look"
        );
        assert_eq!(
            r.frame_namer(&doc)
                .base_name(comp_id, 0, q)
                .map(|base| r.named_under_view(base)),
            named,
            "{view:?}: a name made off the worker must agree under a look"
        );
        // Asked twice under the same look, the name must not move, or a
        // frame would be banked under a name nothing looks up again.
        assert_eq!(
            r.frame_key(&doc, comp_id, 0, q),
            named,
            "{view:?}: naming is deterministic"
        );
        seen.push(named);
    }

    r.set_display_view(lumit_gpu::DisplayParams::NEUTRAL);
    assert_eq!(
        r.frame_key(&doc, comp_id, 0, q),
        neutral,
        "returning to neutral returns the frame's own name"
    );

    // The backdrop is part of the picture too: a frame composited
    // without it must never be served as one composited with it, so the
    // transparency-grid flag names frames apart exactly as a view does.
    r.set_transparent_background(true);
    let transparent = r.frame_key(&doc, comp_id, 0, q);
    assert!(
        transparent.is_some(),
        "a transparent backdrop still names the frame"
    );
    assert!(
        !seen.contains(&transparent),
        "the two backdrops are two different pictures"
    );
    r.set_transparent_background(false);
    assert_eq!(
        r.frame_key(&doc, comp_id, 0, q),
        neutral,
        "backdrop back, name back — frames banked opaque are hits again"
    );
}

#[test]
fn a_cancelled_frame_stops_and_the_next_one_renders() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([1.0, 0.0, 0.0, 1.0]), 8, 8);
    let doc = store.snapshot();
    let q = crate::plan::Quality::default();
    let name = r.frame_key(&doc, comp_id, 0, q);
    let epoch = lumit_eval::epoch::Epoch::new();
    {
        let _stop = crate::cancel::Scope::new(epoch.token());
        epoch.bump();
        let out = r.render_prepared_named(&doc, comp_id, 0, q, false, name);
        assert_eq!(out.err().as_deref(), Some(crate::cancel::CANCELLED));
        assert!(
            !r.has_frame_texture(name.expect("named"), false),
            "nothing of a cancelled frame is kept"
        );
    }
    assert!(
        r.render_prepared_named(&doc, comp_id, 0, q, false, name)
            .is_ok(),
        "the next frame renders once the scope has ended"
    );
}

/// Audio-only media (a readable file with no video stream) must not draw
/// the missing-footage slate: it is a valid source, not a broken one. Bugs
/// here previously conflated the two (`Probe::Slate`), which painted the
/// colour bars over a perfectly good audio-only layer in the Flutter
/// Viewer. Bypasses real FFmpeg probing by seeding the probe cache directly
/// with the outcome `probe_item` would give the file, so the test needs
/// no media fixture. A genuinely missing file is asserted to still slate,
/// so a regression collapsing `NoVideo` back onto `Slate` fails this test.
#[test]
fn audio_only_media_is_omitted_not_slated() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, _comp_id) = doc_with_solid(LinearColour([1.0, 1.0, 1.0, 1.0]), 4, 4);
    let mut doc = (*store.snapshot()).clone();
    let sized = push_comp(&mut doc, "sized", 64, 64);

    let audio_id = push_footage_item(&mut doc, "audio.wav");
    push_layer(&mut doc, sized, LayerKind::Footage { item: audio_id });
    r.probes.borrow_mut().originals.insert(
        audio_id,
        (
            lumit_media::sequence::MediaSource::file("audio.wav"),
            Probe::NoVideo,
        ),
    );
    let missing_id = push_footage_item(&mut doc, "gone.mp4");
    push_layer(&mut doc, sized, LayerKind::Footage { item: missing_id });
    let video_id = push_footage_item(&mut doc, "music-video.mp4");
    push_layer(&mut doc, sized, LayerKind::Footage { item: video_id });
    if let Some(c) = doc.comp_mut(sized) {
        c.layers
            .last_mut()
            .expect("the layer just pushed")
            .audio_only = true;
    }
    let doc = Arc::new(doc);

    let view = ProbeView {
        doc: &doc,
        probes: &r.probes,
    };
    assert!(
        view.probe(audio_id) == SourceProbe::AudioOnly,
        "audio-only media must contribute no picture, not a missing slate"
    );
    assert!(
        view.probe(missing_id) == SourceProbe::Missing,
        "a missing/unreadable file still slates"
    );

    // Naming a frame asks about every file the frame shows, and a layer
    // placed for its sound alone shows none: the video behind it is never
    // opened or frame-indexed for a picture nobody will see.
    assert!(r
        .frame_key(&doc, sized, 0, crate::plan::Quality::default())
        .is_some());
    assert!(
        !r.probes.borrow().originals.contains_key(&video_id),
        "a video placed for its sound alone contributes no picture"
    );
}

/// Relinking a missing clip should drop its slate in the Viewer, without
/// reopening the project.
/// An export of part of a composition names the source frames under that
/// part and no others, which is what lets a machine without the clip ask
/// for those frames alone.
#[test]
fn an_export_names_the_source_frames_it_reads() {
    let Some((_fixture_dir, clip)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "comp", 32, 32);
    let item = push_footage_item(&mut doc, "clip.mp4");
    if let Some(ProjectItem::Footage(f)) = doc.item_mut(item) {
        f.media.absolute_path = clip.to_string_lossy().into_owned();
    }
    push_layer(&mut doc, comp_id, LayerKind::Footage { item });
    let fps = doc.comp(comp_id).expect("comp").frame_rate.fps();
    let (first, end) = ((fps * 0.5).round() as usize, fps.round() as usize);
    let spec = crate::export::ExportSpec {
        range: Some((first, end)),
        ..Default::default()
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let used = source_frames_used(&Arc::new(doc), comp_id, &spec, &stop);
    let frames = used.get(&item).expect("the clip is read");
    let (low, high) = (*frames.first().unwrap(), *frames.last().unwrap());
    assert!((28..=32).contains(&low), "from half a second in: {low}");
    assert!((56..=62).contains(&high), "to a second in: {high}");
}

#[test]
fn frames_asked_for_early_follow_an_expression_that_reads_the_comp() {
    let Some((_fixture_dir, clip)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "comp", 32, 32);
    let item = push_footage_item(&mut doc, "clip.mp4");
    if let Some(ProjectItem::Footage(f)) = doc.item_mut(item) {
        f.media.absolute_path = clip.to_string_lossy().into_owned();
    }
    push_layer(&mut doc, comp_id, LayerKind::Footage { item });
    let mut warp = lumit_core::fx::builtins::instantiate("timewarp").expect("built in");
    for p in &mut warp.params {
        match (p.id.as_str(), &mut p.value) {
            ("adjust", v) => *v = lumit_core::model::EffectValue::Choice(1),
            ("source_frame", lumit_core::model::EffectValue::Float(f)) => {
                f.animation =
                    lumit_core::anim::Animation::Expression("num_layers * 20.0 + 1.0".into());
            }
            _ => {}
        }
    }
    let comp = doc.comp_mut(comp_id).expect("comp");
    comp.layers.last_mut().expect("the clip").effects.push(warp);
    let doc = Arc::new(doc);

    let spec = crate::export::ExportSpec {
        range: Some((3, 4)),
        ..Default::default()
    };
    let stop = std::sync::atomic::AtomicBool::new(false);
    let used = source_frames_used(&doc, comp_id, &spec, &stop);
    let frames = used.get(&item).expect("the clip is read");
    assert!(frames.contains(&42), "an export asks for {frames:?}");

    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let wants = r.prefetch_wants(&doc, comp_id, 3, crate::plan::Quality::default());
    let frames: Vec<_> = wants.iter().map(|w| w.frame).collect();
    assert!(frames.contains(&42), "read ahead asks for {frames:?}");
}

#[test]
fn a_relinked_clip_loses_its_slate() {
    let r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let Some((_fixture_dir, clip)) = footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI to write the footage fixture");
        return;
    };
    let mut doc = Document::new();
    let comp_id = push_comp(&mut doc, "comp", 32, 32);
    let item = push_footage_item(&mut doc, "gone.mp4");
    push_layer(&mut doc, comp_id, LayerKind::Footage { item });

    let asked = |doc: &Document| {
        ProbeView {
            doc,
            probes: &r.probes,
        }
        .probe(item)
    };
    assert!(asked(&doc) == SourceProbe::Missing);

    if let Some(ProjectItem::Footage(f)) = doc.item_mut(item) {
        f.media.absolute_path = clip.to_string_lossy().into_owned();
    }
    assert!(
        matches!(asked(&doc), SourceProbe::Video { .. }),
        "the relinked file was never probed"
    );
}

/// The zero-copy path renders a real comp into a shared GPU texture
/// and reports a non-zero NT handle whose dimensions are stable across two
/// frames (the texture is re-used, not re-created). Skips when there is no
/// GPU adapter; also skips calmly if this machine's wgpu is not on the D3D12
/// backend (the shared path needs D3D12 — the read-back path still works).
#[cfg(all(windows, feature = "shared-texture"))]
#[test]
fn solid_comp_renders_to_a_stable_shared_handle() {
    let mut r = match HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let (store, comp_id) = doc_with_solid(LinearColour([0.0, 0.0, 1.0, 1.0]), 32, 16);
    let doc = store.snapshot();
    let first = match r.render_to_shared(&doc, comp_id, 0, crate::plan::Quality::default(), true, 0)
    {
        Ok(info) => info,
        Err(e) => {
            eprintln!("skipping: shared texture unavailable here: {e}");
            return;
        }
    };
    assert_ne!(first.handle, 0, "a shared render yields a non-zero handle");
    assert_eq!((first.width, first.height), (32, 16));
    assert_eq!(first.format, "rgba8888");

    let second = r
        .render_to_shared(&doc, comp_id, 1, crate::plan::Quality::default(), true, 0)
        .expect("second shared render");
    assert_eq!((second.width, second.height), (32, 16));
    assert_eq!(
        second.handle, first.handle,
        "the handle is stable while the comp size is unchanged"
    );
}

#[test]
fn the_progress_bar_says_media_is_being_read_before_the_first_file_is() {
    use crate::profile::{FrameProgress, RenderStage};
    let Ok(mut r) = HeadlessRenderer::shared() else {
        lumit_gpu::no_adapter();
        return;
    };
    let Some((_dir, clip)) = super::fixtures::footage_fixture() else {
        eprintln!("skipping: no ffmpeg CLI");
        return;
    };
    let mut doc = Document::new();
    let item = push_footage_item(&mut doc, clip.to_str().unwrap());
    let comp = push_comp(&mut doc, "Slow clip", 64, 48);
    let layer = super::fixtures::matrix_layer("Clip", LayerKind::Footage { item }, 64, 48);
    doc.comp_mut(comp).unwrap().layers.push(layer);
    let doc = DocumentStore::new(doc).snapshot();
    let said = std::sync::Arc::new(std::sync::Mutex::new(Vec::<FrameProgress>::new()));
    let heard = said.clone();
    r.set_progress_sink(Some(std::sync::Arc::new(move |p| {
        heard.lock().unwrap().push(p);
    })));
    r.watch_frames(true);
    r.clear_decoded();
    r.render_preview(&doc, comp, 3, Quality::default(), 1.0)
        .unwrap();
    r.watch_frames(false);
    r.set_progress_sink(None);
    let said = said.lock().unwrap();
    let reading = said.iter().find(|p| p.stage == RenderStage::Decoding);
    assert_eq!(reading.map(|p| p.fraction), Some(0.05));
}

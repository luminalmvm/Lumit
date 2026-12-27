use super::*;

mod ahead_planes;
mod coming;
mod make_room;

fn pixels(bytes: usize) -> CompLayerPixels {
    CompLayerPixels {
        layer: Uuid::nil(),
        at: 0.0,
        elsewhere: Vec::new(),
        width: 4,
        height: 4,
        source: DecodedSource::Host(vec![0u8; bytes].into()),
        format: lumit_media::decode::PixelFormat::Srgb8,
        natural_w: 4,
        natural_h: 4,
        temporal: Vec::new(),
        flow_fields: Vec::new(),
        shutter: Vec::new(),
        source_key: 0,
        source_frame: 0,
        blend: None,
    }
}

/// **Everything a decoded frame holds is weighed** (issue #132 finding 12).
/// The frame is the obvious part; the neighbours a temporal effect needs,
/// the flow measured against them and the moments a shutter asked for are
/// each a whole raster again, and they are how a comp that looks like five
/// layers turns out to be holding forty.
#[test]
fn a_decoded_frame_weighs_its_neighbours_and_moments_as_well_as_itself() {
    let mut layer = pixels(100);
    assert_eq!(weigh(std::slice::from_ref(&layer)), 100);

    let frame = Arc::new(vec![0u8; 100]);
    layer.temporal = vec![(-1, Arc::clone(&frame), 1, 1), (1, frame, 1, 1)];
    assert_eq!(weigh(std::slice::from_ref(&layer)), 200);
    layer.temporal[1].1 = Arc::new(vec![0u8; 100]);
    assert_eq!(
        weigh(std::slice::from_ref(&layer)),
        300,
        "and its neighbours"
    );

    let field = Arc::new(lumit_flow::chain::Leg::from_planes(&[], &[], &[], 10, 1));
    layer.flow_fields = vec![(1, FlowFieldData::Measured(field))];
    assert_eq!(
        weigh(std::slice::from_ref(&layer)),
        300 + 160,
        "and the motion measured against them"
    );

    let moment = || Some(Box::new(pixels(100)));
    layer.shutter = vec![(0.0, moment()), (0.5, moment())];
    assert_eq!(
        weigh(std::slice::from_ref(&layer)),
        300 + 160 + 200,
        "and every moment the shutter asked for"
    );

    let both = [pixels(100), layer];
    assert_eq!(weigh(&both), 100 + 660);
}

#[test]
fn a_decoded_frame_holds_its_memory_until_it_is_dropped() {
    let ledger = lumit_budget::Ledger::with_budgets(1 << 30, 1 << 30);
    let mut pool = DecodePool::new();
    pool.account_against(std::sync::Arc::clone(&ledger));

    let made = CompFrame {
        comp: Uuid::nil(),
        frame: 0,
        media_epoch: 0,
        layers: vec![pixels(4096), pixels(2048)],
        render_cost: std::time::Duration::ZERO,
        held: None,
    };
    let charged = CompFrame {
        held: pool.charge(&made),
        ..made
    };
    assert_eq!(
        ledger.used(lumit_budget::Tier::Ram),
        6144,
        "the frame is on the books while it is in flight"
    );

    drop(charged);
    assert_eq!(
        ledger.used(lumit_budget::Tier::Ram),
        0,
        "and off them the moment it is let go"
    );
}

/// One at a time wherever the addons folder is pointed somewhere of its
/// own or the recorded refusal is written: both are process-wide, so two
/// overlapping tests would read each other's answers.
fn serially() -> std::sync::MutexGuard<'static, ()> {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    SERIAL.lock().unwrap_or_else(|held| held.into_inner())
}

/// **An export abandons the file rather than writing the built-in engine's
/// frame under the model's name.** Preview stands the other engine in and
/// says so on the row, because a shot you cannot look at is worse than one
/// drawn the other way; a file is a thing the user keeps, so the run stops
/// (docs/08 §3.1, docs/04 §10, docs/impl/addons.md §6.3).
#[test]
fn an_export_refuses_the_frame_a_model_would_not_paint() {
    let _serial = serially();
    let empty = tempfile::tempdir().unwrap();
    lumit_ml::store::with_dir(Some(empty.path().to_path_buf()));

    let (layer, item) = (Uuid::now_v7(), Uuid::now_v7());
    let frame = |value: u8| lumit_media::decode::DecodedFrame {
        width: 4,
        height: 4,
        rgba: vec![value; 4 * 4 * 4],
        format: lumit_media::decode::PixelFormat::Srgb8,
    };
    let job = || CompJob {
        layer,
        needs_host: true,
        at: 0.0,
        item,
        source: lumit_media::sequence::MediaSource::file("Z:/definitely/not/here/gone.mp4"),
        source_frame: 0,
        target_width: None,
        natural_w: 4,
        natural_h: 4,
        blend: Some((1, 0.5)),
        flow: Some(lumit_core::retime::FlowParams {
            engine: lumit_core::retime::FlowEngineChoice::Rife,
            ..Default::default()
        }),
        temporal: Vec::new(),
        cells: None,
        flow_neighbours: Vec::new(),
        slate: false,
        channels: None,
        shutter: Vec::new(),
        shutter_flow: None,
        cuts: Vec::new(),
    };

    let mut pool = DecodePool::new();
    pool.refuse_substitution();
    let read = lumit_media::sequence::MediaSource::file("clip.mov");
    pool.preload(item, &read, 0, None, frame(10));
    pool.preload(item, &read, 1, None, frame(200));
    let Err(why) = pool.decode_comp(Uuid::now_v7(), 0, &[job()], 0, &|_| {}) else {
        panic!("an export never writes the substitution");
    };
    assert!(!why.is_empty(), "and it says what stopped it: {why}");
    let fading = CompJob {
        blend: None,
        flow: None,
        cuts: vec![Cut::Under(0.5, Some(job()))],
        ..job()
    };
    let faded = pool.decode_comp(Uuid::now_v7(), 0, &[fading], 0, &|_| {});
    assert!(faded.is_err(), "nor loses the clip fading out");
    assert_eq!(
        synthesis_refusal(layer),
        None,
        "an export leaves no sentence on a row: it failed instead"
    );

    lumit_ml::store::with_dir(None);
}

#[test]
fn frames_are_named_apart_while_the_model_is_failing() {
    let _serial = serially();
    let layer = Uuid::now_v7();
    note_synthesis(layer, None);
    let pack = [7; 32];
    let working = named_for(pack);
    let start = model_turns();
    note_synthesis(layer, Some(SynthesisRefusal::Failed("no memory".into())));
    assert_eq!(model_turns(), start + 1);
    let failing = named_for(pack);
    assert_ne!(failing, working);
    note_synthesis(layer, Some(SynthesisRefusal::Failed("no memory".into())));
    assert_eq!(model_turns(), start + 1);
    note_synthesis(layer, None);
    assert_eq!(model_turns(), start + 2);
    assert_eq!(named_for(pack), working);
}

#[test]
fn a_changed_file_is_not_decoded_from_its_old_index() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = lumit_media::index::tests_support::fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    let cache = dir.path().join("media-index");
    let mut index = lumit_media::index::build_frame_index(&file).unwrap();
    index.entries = index.entries.iter().take(10).cloned().collect();
    index.save_to(&cache).unwrap();

    let Some(replacement) = lumit_media::index::tests_support::vfr_fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available for fixture generation");
        return;
    };
    std::fs::copy(&replacement, &file).unwrap();
    let frames = lumit_media::index::build_frame_index(&file)
        .unwrap()
        .frame_count();
    assert!(
        frames > 40,
        "the replacement must be longer than the stale index, got {frames} frames"
    );

    let mut pool = DecodePool::new();
    let px = crate::media_index::with_cache_dir(&cache, || {
        pool.decode_footage(&Request {
            generation: 0,
            item: Uuid::now_v7(),
            source: lumit_media::sequence::MediaSource::file(file.clone()),
            frame: 40,
            target_width: None,
            slate: None,
            channels: None,
        })
    })
    .expect("the replacement decodes");

    assert_eq!(
        px.frame, 40,
        "a fingerprint mismatch must rebuild the index, never reuse it"
    );
}

#[test]
fn a_live_still_never_overrides_a_resize_relink_or_clear() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let mut files = Vec::new();
    for shade in [0u8, 255] {
        let file = dir.path().join(format!("{shade}.png"));
        let mut png = png::Encoder::new(std::fs::File::create(&file)?, 32, 16);
        png.set_color(png::ColorType::Rgb);
        png.write_header()?
            .write_image_data(&[shade; 32 * 16 * 3])?;
        files.push(lumit_media::sequence::MediaSource::file(file));
    }
    let mut pool = DecodePool::new();
    pool.set_budget(0);
    let mut req = Request {
        generation: 0,
        item: Uuid::now_v7(),
        source: files.remove(0),
        frame: 0,
        target_width: None,
        slate: None,
        channels: None,
    };
    let original = pool.decode_footage(&req)?;
    assert!(Arc::ptr_eq(
        &original.rgba,
        &pool.decode_footage(&req)?.rgba
    ));
    pool.clear();
    let again = pool.decode_footage(&req)?;
    assert!(!Arc::ptr_eq(&original.rgba, &again.rgba));
    req.target_width = Some(16);
    let small = pool.decode_footage(&req)?;
    assert_eq!(small.width, 16);
    req.source = files.remove(0);
    let changed = pool.decode_footage(&req)?;
    assert_ne!(small.rgba[0], changed.rgba[0]);
    let live = Arc::downgrade(&changed.rgba);
    drop(changed);
    assert!(live.upgrade().is_none());
    Ok(())
}

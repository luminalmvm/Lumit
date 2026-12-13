use super::deliver::run;
use super::format::AudioFormat;
use super::*;
use lumit_media::encode::VideoCodec;

/// A 30 fps, 5 s solid comp — the smallest document a real export can run
/// against (mirrors the headless tests' builder; modules cannot share test
/// helpers without exporting them, and exporting a test helper is worse).
pub(super) fn solid_doc(w: u32, h: u32) -> (Arc<Document>, Uuid) {
    use lumit_core::model::{
        Composition, LayerKind, LinearColour, ProjectItem, SolidDef, Switches,
    };
    use lumit_core::time::{CompTime, Duration as CompDuration, FrameRate, Rational};
    let mut doc = Document::new();
    let solid_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Solid(SolidDef {
        id: solid_id,
        name: "Solid".into(),
        colour: LinearColour([0.9, 0.2, 0.1, 1.0]),
        width: w,
        height: h,
        extra: serde_json::Map::new(),
    }));
    let comp_id = Uuid::now_v7();
    doc.items.push(ProjectItem::Composition(Composition {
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
        duration: CompDuration(Rational::new(5, 1).unwrap()),
        background: LinearColour::BLACK,
        work_area: None,
        layers: vec![lumit_core::model::Layer {
            graph: Default::default(),
            markers: Vec::new(),
            id: Uuid::now_v7(),
            name: "Solid".into(),
            kind: LayerKind::Solid { def: solid_id },
            in_point: CompTime(Rational::new(0, 1).unwrap()),
            out_point: CompTime(Rational::new(5, 1).unwrap()),
            start_offset: CompTime(Rational::new(0, 1).unwrap()),
            transform: Default::default(),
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
        motion_blur: lumit_core::model::MotionBlur::default(),
        extra: serde_json::Map::new(),
    }));
    (Arc::new(doc), comp_id)
}

/// [`solid_doc`] with a top-to-bottom Gradient over it: a smooth ramp in
/// scene-linear float, which is the only kind of picture that can show
/// whether a sixteen-bit export is really sixteen bits.
fn gradient_doc(w: u32, h: u32) -> (Arc<Document>, Uuid) {
    let (doc, comp_id) = solid_doc(w, h);
    let mut doc = Document::clone(&doc);
    let mut fx = lumit_core::fx::builtins::instantiate("gradient").expect("gradient is a built-in");
    for p in &mut fx.params {
        let set = match p.id.as_str() {
            "start_x" | "start_y" | "end_x" => 0.0,
            "end_y" => f64::from(h),
            _ => continue,
        };
        p.value = lumit_core::model::EffectValue::Float(lumit_core::anim::Property::fixed(set));
    }
    for item in &mut doc.items {
        if let ProjectItem::Composition(comp) = item {
            if comp.id == comp_id {
                comp.layers[0].effects.push(fx.clone());
            }
        }
    }
    (Arc::new(doc), comp_id)
}

pub(super) fn spec(format: ExportFormat, w: u32, h: u32) -> ExportSpec {
    ExportSpec {
        format,
        target: Some((w, h)),
        include_audio: false,
        ..ExportSpec::default()
    }
}

/// Run an export to completion on this thread, skipping (Ok(None)) on a
/// machine with no GPU adapter — the lavapipe convention.
pub(super) fn run_now(
    doc: &Arc<Document>,
    comp: Uuid,
    path: &std::path::Path,
    spec: &ExportSpec,
) -> Option<Result<(), String>> {
    let (tx, _rx) = channel();
    let cancel = AtomicBool::new(false);
    match run(
        doc,
        comp,
        &[],
        path,
        spec,
        &tx,
        &cancel,
        &AtomicBool::new(false),
        &mut Vec::new(),
    ) {
        Err(e) if e.starts_with("export renderer:") => {
            lumit_gpu::no_adapter();
            None
        }
        other => Some(other),
    }
}

#[test]
fn fps_rational_keeps_fractional_rates_exact() {
    assert_eq!(fps_rational(60.0), (60, 1));
    assert_eq!(fps_rational(29.97), (2997, 100));
    assert_eq!(fps_rational(23.976), (2997, 125));
    assert_eq!(fps_rational(0.0), (1, 1), "clamped, never zero");
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
#[test]
#[ignore = "requires a Vulkan Video encode adapter"]
fn rendered_vulkan_frames_round_trip_through_export() {
    use lumit_core::model::ProjectItem;
    use lumit_core::time::{CompTime, Rational};
    use lumit_media::encode::VideoCodec;
    let (mut doc, id) = solid_doc(320, 240);
    let ProjectItem::Composition(comp) = Arc::make_mut(&mut doc).item_mut(id).unwrap() else {
        unreachable!()
    };
    comp.layers[0].out_point = CompTime(Rational::new(8, 30).unwrap());
    let dir = tempfile::tempdir().unwrap();
    for codec in [VideoCodec::H264, VideoCodec::Hevc] {
        let path = dir.path().join(format!("{codec:?}.mp4"));
        let mut setup = spec(ExportFormat::Video(codec), 320, 240);
        setup.range = Some((0, 16));
        let (tx, rx) = channel();
        crate::vulkan_export::COPIES.with(|n| n.set(0));
        run(
            &doc,
            id,
            &[],
            &path,
            &setup,
            &tx,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
            &mut Vec::new(),
        )
        .unwrap();
        assert!(rx
            .try_iter()
            .any(|e| matches!(e, ExportEvent::Encoder("Vulkan Video"))));
        crate::vulkan_export::COPIES.with(|n| assert_eq!(n.get(), 16));
        let index = lumit_media::index::build_frame_index(&path).unwrap();
        assert_eq!(index.frame_count(), 16);
        let mut decoded =
            lumit_media::decode::VideoDecoder::open_with(&path, index, false).unwrap();
        let mut reference = crate::headless::HeadlessRenderer::new().unwrap();
        for frame in [0, 7, 8, 15] {
            let (pixels, _, _) = reference
                .render_preview(&doc, id, frame as u64, setup.render.quality, 1.0)
                .unwrap();
            let actual = decoded.frame_rgba(frame, None).unwrap();
            let at = (120 * 320 + 160) * 4;
            for c in at..at + 3 {
                assert!(
                    pixels[c].abs_diff(actual.rgba[c]) <= 5,
                    "{codec:?} frame {frame}: expected {:?}, got {:?}",
                    &pixels[at..at + 3],
                    &actual.rgba[at..at + 3]
                );
            }
        }
    }
}

#[test]
fn an_explicit_range_exports_exactly_its_frames_as_stills() {
    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((10, 20));
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    for n in 1..=10 {
        assert!(
            lumit_media::encode::sequence_frame_path(&path, n).exists(),
            "frame {n} missing"
        );
    }
    assert!(
        !lumit_media::encode::sequence_frame_path(&path, 11).exists(),
        "ten frames were asked for, ten written"
    );
}

#[test]
fn a_spec_the_format_cannot_honour_is_refused() {
    use lumit_media::encode::ImageFormat;
    let base = spec(ExportFormat::Video(VideoCodec::H264), 320, 240);
    base.check().expect("the plain case runs");

    let deep = ExportSpec {
        depth: BitDepth::Sixteen,
        ..base.clone()
    };
    assert!(deep.check().is_err(), "mp4 cannot carry 16-bit");

    let transparent = ExportSpec {
        channels: Channels::RgbAlpha,
        ..base.clone()
    };
    assert!(transparent.check().is_err(), "mp4 cannot carry alpha");

    let stills = ExportSpec {
        format: ExportFormat::Images(ImageFormat::Png),
        depth: BitDepth::Sixteen,
        channels: Channels::RgbAlpha,
        ..base.clone()
    };
    stills.check().expect("a PNG carries both");

    let ocio = ExportSpec {
        colour_space: ColourSpace::Ocio("ACES - ACEScg".into()),
        ..base
    };
    assert!(ocio.check().is_err());
    assert!(ColourSpace::SrgbRec709.is_available());
    assert!(!ColourSpace::Ocio("anything".into()).is_available());
}

#[test]
fn crop_maths_keeps_the_window_it_says_it_keeps() {
    let crop = Crop {
        top: 1,
        left: 2,
        bottom: 3,
        right: 4,
    };
    assert_eq!(crop.output_size(10, 10), (4, 6));
    assert_eq!(crop.window(10, 10), (2, 1, 4, 6));
    assert!(Crop::NONE.is_none());
    assert_eq!(Crop::NONE.output_size(10, 10), (10, 10));

    let silly = Crop {
        top: 99,
        left: 99,
        bottom: 99,
        right: 99,
    };
    assert_eq!(silly.output_size(10, 10), (1, 1));
    let (x, y, w, h) = silly.window(10, 10);
    assert_eq!((w, h), (1, 1));
    assert!(x < 10 && y < 10, "the window stays inside the frame");

    let frame: Vec<u8> = (0..12).collect();
    let one_off_each_side = Crop {
        top: 1,
        left: 1,
        bottom: 1,
        right: 1,
    };
    assert_eq!(one_off_each_side.apply(frame.clone(), 4, 3, 1), vec![5, 6]);
    let rgba: Vec<u8> = (0..(4 * 2 * 2)).collect();
    let right_half = Crop {
        top: 0,
        left: 1,
        bottom: 0,
        right: 0,
    };
    assert_eq!(
        right_half.apply(rgba, 2, 2, 4),
        vec![4, 5, 6, 7, 12, 13, 14, 15]
    );
    assert_eq!(Crop::NONE.apply(frame.clone(), 4, 3, 1), frame);
    assert_eq!(
        one_off_each_side.apply(vec![1, 2, 3], 4, 3, 1),
        vec![1, 2, 3]
    );
    // Regression: a zero-sized frame used to index past an empty buffer.
    assert!(one_off_each_side
        .apply::<u8>(Vec::new(), 0, 0, 4)
        .is_empty());
    assert!(one_off_each_side
        .apply::<u8>(Vec::new(), 4, 0, 4)
        .is_empty());
}

#[test]
fn the_pack_stage_writes_what_each_choice_asks_for() {
    let src = [100u8, 50, 0, 128, 10, 20, 30, 255];

    let rgb = pack_frame(&src, Channels::Rgb, AlphaMode::Premultiplied, None);
    assert_eq!(rgb, [100, 50, 0, 255, 10, 20, 30, 255]);

    let pre = pack_frame(&src, Channels::RgbAlpha, AlphaMode::Premultiplied, None);
    assert_eq!(pre, src);

    let straight = pack_frame(&src, Channels::RgbAlpha, AlphaMode::Straight, None);
    assert_eq!(straight[3], 128, "coverage itself is unchanged");
    assert_eq!(straight[0], 199, "100 / (128/255) rounds to 199");
    assert_eq!(straight[1], 100);
    assert_eq!(&straight[4..], &src[4..], "an opaque pixel is untouched");

    let odd = [200u8, 0, 0, 100, 9, 9, 9, 0];
    let straight = pack_frame(&odd, Channels::RgbAlpha, AlphaMode::Straight, None);
    assert_eq!(straight[0], 255);
    assert_eq!(&straight[4..], &[0, 0, 0, 0]);

    // Sixteen bits: the same rules on sixteen-bit input, written
    // little-endian and NOT widened from anything — the codes the deep
    // read-back gave are the codes the file gets.
    let deep = [40_000u16, 500, 0, 32_768, 1, 2, 3, 65_535];
    let wide = pack_frame(&deep, Channels::RgbAlpha, AlphaMode::Premultiplied, None);
    assert_eq!(wide.len(), deep.len() * 2);
    let samples: Vec<u16> = wide
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(samples, deep, "premultiplied sixteen-bit is a copy");

    let straight16 = pack_frame(&deep, Channels::RgbAlpha, AlphaMode::Straight, None);
    let first: Vec<u16> = straight16[..8]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(first[0], 65_535, "40000 over half coverage clamps to full");
    assert_eq!(first[1], 1_000, "500 over half coverage doubles");
    assert_eq!(first[3], 32_768, "coverage itself is unchanged");
    // A sixteen-bit frame carries values eight bits cannot hold at all:
    // the odd codes here survive, where the old widened path could only
    // ever have written multiples of 257.
    assert!(
        samples.iter().any(|v| v % 257 != 0),
        "nothing here is a stretched byte"
    );
}

#[test]
fn the_bitrate_choice_resolves_auto_manual_and_neither() {
    use lumit_media::encode::ImageFormat;
    let auto = spec(ExportFormat::Video(VideoCodec::H264), 1920, 1080);
    assert_eq!(auto.bitrate, Bitrate::Auto, "auto is the default");
    assert_eq!(
        auto.resolved_bitrate((1920, 1080), 60.0),
        Some((16_000_000, Some(24_000_000)))
    );

    let manual = ExportSpec {
        bitrate: Bitrate::Manual {
            target_bps: 10_000_000,
            peak_bps: None,
        },
        ..auto.clone()
    };
    assert_eq!(
        manual.resolved_bitrate((1920, 1080), 60.0),
        Some((10_000_000, Some(15_000_000)))
    );

    let comp_sized = ExportSpec {
        target: None,
        ..auto.clone()
    };
    assert_eq!(
        comp_sized.resolved_bitrate((1280, 720), 30.0),
        Some((4_000_000, Some(6_000_000)))
    );

    let stills = ExportSpec {
        format: ExportFormat::Images(ImageFormat::Png),
        ..auto.clone()
    };
    assert_eq!(stills.resolved_bitrate((1920, 1080), 60.0), None);
    let sound = ExportSpec {
        format: ExportFormat::Audio(AudioFormat::M4a),
        ..auto
    };
    assert_eq!(sound.resolved_bitrate((1920, 1080), 60.0), None);
}

/// A sound file takes no picture settings (the owner's 2026-08-30 ruling).
///
/// The one that actually reached the file was solo: `honour_solo: false`
/// clears every layer's solo switch, and the mixer counts solos across
/// *all* layers, so a picture setting decided what a `.wav`
/// contained. An audio-only spec now runs at the defaults, so the solos
/// stand and the mix is the mix.
#[test]
fn a_sound_file_takes_no_picture_settings() {
    let (doc, comp_id) = solid_doc(32, 16);
    let mut seeded = Document::clone(&doc);
    for item in &mut seeded.items {
        if let ProjectItem::Composition(c) = item {
            for l in &mut c.layers {
                l.switches.solo = true;
            }
        }
    }
    let seeded = Arc::new(seeded);

    let picture_settings = RenderOptions {
        effects: false,
        honour_solo: false,
        render_guides: true,
        quality: crate::plan::Quality {
            divisor: 4,
            ..crate::plan::Quality::default()
        },
        ..RenderOptions::default()
    };
    let with_settings = |format| ExportSpec {
        format,
        render: picture_settings,
        ..ExportSpec::default()
    };

    let sound = with_settings(ExportFormat::Audio(AudioFormat::Wav));
    assert_eq!(
        sound.render_options(),
        RenderOptions::default(),
        "a sound file draws nothing, so it takes no drawing settings"
    );
    assert!(
        apply_render_overrides(&seeded, &sound.render_options()).is_none(),
        "so the mix is made from the document as it stands"
    );
    assert!(
        seeded.comp(comp_id).unwrap().layers[0].switches.solo,
        "and the solo the mixer counts is still there"
    );

    let video = with_settings(ExportFormat::Video(lumit_media::encode::VideoCodec::H264));
    assert_eq!(video.render_options(), picture_settings);
    let patched = apply_render_overrides(&seeded, &video.render_options())
        .expect("a picture export still honours what was asked of it");
    assert!(!patched.comp(comp_id).unwrap().layers[0].switches.solo);
}

#[test]
fn the_audio_options_reach_the_written_file() {
    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();
    for (format, ext) in [(AudioFormat::Wav, "wav"), (AudioFormat::M4a, "m4a")] {
        for rate in EXPORT_AUDIO_RATES.iter().copied() {
            for depth in AudioDepth::ALL {
                for layout in AudioLayout::ALL {
                    let mut sp = spec(ExportFormat::Audio(format), 32, 16);
                    sp.include_audio = true;
                    sp.range = Some((0, 30));
                    sp.audio_rate = rate;
                    sp.audio_depth = depth;
                    sp.audio_layout = layout;
                    // AAC has no sample width, so only the default stands
                    // there — that refusal is its own test below.
                    if sp.check().is_err() {
                        continue;
                    }
                    let path = dir.path().join(format!(
                        "mix-{ext}-{rate}-{}-{}.{ext}",
                        depth.bits(),
                        layout.channels()
                    ));
                    let (tx, _rx) = channel();
                    let cancel = AtomicBool::new(false);
                    run(
                        &doc,
                        comp,
                        &[],
                        &path,
                        &sp,
                        &tx,
                        &cancel,
                        &AtomicBool::new(false),
                        &mut Vec::new(),
                    )
                    .unwrap_or_else(|e| panic!("{ext} {rate} Hz: {e}"));

                    let probe = lumit_media::probe::probe(&path).unwrap();
                    let audio = probe.audio.expect("it is all sound");
                    assert_eq!(
                        (audio.sample_rate as u32, audio.channels as u16),
                        (rate, layout.channels()),
                        "{ext} at {rate} Hz, {:?}",
                        layout
                    );
                    if format == AudioFormat::Wav {
                        let want = match depth {
                            AudioDepth::Sixteen => "pcm_s16le",
                            AudioDepth::TwentyFour => "pcm_s24le",
                        };
                        assert_eq!(audio.codec, want);
                    }
                    assert!(
                        (probe.duration_seconds - 1.0).abs() < 0.05,
                        "one second, not {}",
                        probe.duration_seconds
                    );
                }
            }
        }
    }
}

#[test]
fn a_crop_decides_the_exported_frame_size() {
    let (doc, comp) = solid_doc(64, 32);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cropped.png");
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        64,
        32,
    );
    sp.range = Some((0, 1));
    sp.crop = Crop {
        top: 4,
        left: 8,
        bottom: 4,
        right: 8,
    };
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    let frame = lumit_media::encode::sequence_frame_path(&path, 1);
    let probe = lumit_media::probe::probe(&frame).unwrap();
    let video = probe.video.expect("a still is a one-frame video");
    assert_eq!(
        (video.width, video.height),
        (48, 24),
        "64−8−8 by 32−4−4, in composition pixels"
    );
}

#[test]
fn a_sixteen_bit_still_export_runs_end_to_end() {
    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wide.png");
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((0, 2));
    sp.depth = BitDepth::Sixteen;
    sp.channels = Channels::RgbAlpha;
    sp.alpha = AlphaMode::Straight;
    let Some(result) = run_now(&doc, comp, &path, &sp) else {
        return;
    };
    result.expect("export runs");
    for n in 1..=2 {
        let frame = lumit_media::encode::sequence_frame_path(&path, n);
        let probe = lumit_media::probe::probe(&frame).unwrap();
        let video = probe.video.expect("frame {n} reads back");
        assert_eq!((video.width, video.height), (32, 16));
    }
}

/// A smooth float gradient exported at sixteen bits carries **more than
/// 256 distinct values a channel** — the assertion that fails on the old
/// widened path, where every value was a multiple of 257 and there were
/// never more than 256 of them (the recorded ceiling).
///
/// These are the two calls `run`'s frame loop makes at that depth, in that
/// order, so the bytes counted here are the bytes the file gets; the file
/// itself is proven by `a_sixteen_bit_still_export_runs_end_to_end`.
#[test]
fn a_sixteen_bit_export_carries_more_than_eight_bits_of_a_gradient() {
    let (doc, comp_id) = gradient_doc(512, 512);
    let mut renderer = match crate::headless::HeadlessRenderer::shared() {
        Ok(r) => r,
        Err(_) => {
            lumit_gpu::no_adapter();
            return;
        }
    };
    let quality = crate::plan::Quality::default();
    let (deep, w, h) = renderer
        .render_preview16(&doc, comp_id, 0, quality)
        .expect("the deep read-back runs");
    assert_eq!((w, h), (512, 512));
    let bytes = pack_frame(&deep, Channels::RgbAlpha, AlphaMode::Premultiplied, None);
    assert_eq!(bytes.len(), deep.len() * 2, "two bytes a channel");
    let reds: Vec<u16> = bytes
        .chunks_exact(8)
        .map(|px| u16::from_le_bytes([px[0], px[1]]))
        .collect();
    let distinct: std::collections::BTreeSet<u16> = reds.iter().copied().collect();
    assert!(
        distinct.len() > 256,
        "a sixteen-bit gradient must hold more than eight bits' worth: {} values",
        distinct.len()
    );
    assert!(
        reds.iter().any(|v| v % 257 != 0),
        "values no widened byte could produce"
    );

    // The same frame at eight bits cannot, by construction — which is why
    // widening it was a ceiling rather than an implementation.
    let (shallow, _, _) = renderer
        .render_preview(&doc, comp_id, 0, quality, 1.0)
        .expect("the eight-bit read-back runs");
    let shallow: std::collections::BTreeSet<u8> = shallow.chunks_exact(4).map(|px| px[0]).collect();
    assert!(shallow.len() <= 256);
}

/// The file says what it is. An mp4 carries a `colr` box in `nclx` form —
/// three ISO/IEC 23091-2 code points, sixteen bits each — and a player
/// that cannot read it has to guess, which is how a wide-gamut delivery
/// comes back looking wrong. Exported twice, the bytes are identical, so
/// the colour transform costs the export nothing in determinism.
#[test]
fn the_colour_space_reaches_the_containers_colr_box() {
    /// The `(primaries, transfer, matrix)` of the file's `colr` box.
    fn nclx(bytes: &[u8]) -> Option<(u16, u16, u16)> {
        let at = bytes
            .windows(8)
            .position(|w| &w[..4] == b"colr" && &w[4..] == b"nclx")?;
        let p = at + 8;
        let be = |i: usize| u16::from_be_bytes([bytes[i], bytes[i + 1]]);
        (bytes.len() > p + 6).then(|| (be(p), be(p + 2), be(p + 4)))
    }

    let (doc, comp) = solid_doc(32, 16);
    let dir = tempfile::tempdir().unwrap();

    // The default space: Rec.709 primaries (1), transfer (1) and
    // matrix (1).
    let plain = dir.path().join("srgb.mp4");
    let mut sp = spec(ExportFormat::Video(VideoCodec::H264), 32, 16);
    sp.range = Some((0, 5));
    let Some(result) = run_now(&doc, comp, &plain, &sp) else {
        return;
    };
    result.expect("export runs");
    let bytes = std::fs::read(&plain).unwrap();
    assert_eq!(
        nclx(&bytes),
        Some((1, 1, 1)),
        "the default export states Rec.709"
    );
    let at = bytes.windows(4).position(|w| w == b"nclx").unwrap();
    assert_eq!(bytes[at + 10] & 0x80, 0, "and limited range");

    // Rec.2020: primaries 9, the BT.2020 ten-bit curve 14, the
    // non-constant-luminance matrix 9.
    let wide = dir.path().join("rec2020.mp4");
    sp.colour_space = ColourSpace::Rec2020;
    run_now(&doc, comp, &wide, &sp)
        .expect("the pipeline was there a moment ago")
        .expect("export runs");
    let wide_bytes = std::fs::read(&wide).unwrap();
    assert_eq!(nclx(&wide_bytes), Some((9, 14, 9)), "Rec.2020 is stated");

    // The pixels changed too, not just the label — a file that says 2020
    // and carries 709 numbers is exactly the lie the tag exists to stop.
    assert_ne!(bytes, wide_bytes, "the transform reached the picture");

    let again = dir.path().join("rec2020-again.mp4");
    run_now(&doc, comp, &again, &sp)
        .expect("the pipeline was there a moment ago")
        .expect("export runs");
    assert_eq!(
        wide_bytes,
        std::fs::read(&again).unwrap(),
        "two runs of one spec write the same bytes"
    );
}

mod default_tags;
mod overrides;
mod viewer_projection;

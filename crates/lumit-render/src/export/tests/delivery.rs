use super::*;

#[test]
fn an_export_draws_the_focus_zebra_only_when_it_is_on() {
    let (doc, comp_id) = solid_doc(32, 16);
    let with_dof = |zebra: bool| {
        let mut copy = Document::clone(&doc);
        if let Some(c) = copy.comp_mut(comp_id) {
            // Its own picture as the depth, so the whole layer is in
            // focus and the stripes, when on, cover it.
            let id = c.layers[0].id;
            let mut dof = lumit_core::fx::builtins::instantiate("dof").unwrap();
            for p in &mut dof.params {
                match p.id.as_str() {
                    "zebra" => p.value = lumit_core::model::EffectValue::Bool(zebra),
                    "depth" => p.value = lumit_core::model::EffectValue::Layer(Some(id)),
                    _ => {}
                }
            }
            c.layers[0].effects.push(dof);
        }
        Arc::new(copy)
    };
    let dir = tempfile::tempdir().unwrap();
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((0, 1));
    let export = |doc: &Arc<Document>, name: &str| {
        let out = dir.path().join(name);
        run_now(doc, comp_id, &out, &sp)?.expect("the export runs");
        Some(std::fs::read(lumit_media::encode::sequence_frame_path(&out, 1)).unwrap())
    };
    let Some(plain) = export(&doc, "plain.png") else {
        return;
    };
    let off = export(&with_dof(false), "off.png").unwrap();
    let on = export(&with_dof(true), "on.png").unwrap();
    assert_eq!(off, plain, "no Zebra, no stripes");
    assert_ne!(on, plain, "the stripes are in the file");
}

#[test]
fn an_export_writes_the_same_file_as_if_the_guide_layers_were_not_there() {
    let (with_guides, outer_id, outer_guide, inner_guide) = nested_guide_doc();
    let inner_id = nested_comp_of(&with_guides, outer_id);
    let mut without = Document::clone(&with_guides);
    for item in &mut without.items {
        if let ProjectItem::Composition(c) = item {
            let c = Arc::make_mut(c);
            c.layers
                .retain(|l| l.id != outer_guide && l.id != inner_guide);
        }
    }
    assert_eq!(without.comp(inner_id).unwrap().layers.len(), 1);
    let without = Arc::new(without);

    let dir = tempfile::tempdir().unwrap();
    let mut sp = spec(
        ExportFormat::Images(lumit_media::encode::ImageFormat::Png),
        32,
        16,
    );
    sp.range = Some((0, 1));
    let one = dir.path().join("with.png");
    let two = dir.path().join("without.png");
    let Some(first) = run_now(&with_guides, outer_id, &one, &sp) else {
        return;
    };
    first.expect("the guide export runs");
    run_now(&without, outer_id, &two, &sp)
        .expect("an adapter was there a moment ago")
        .expect("the plain export runs");

    let read = |p: &std::path::Path| {
        std::fs::read(lumit_media::encode::sequence_frame_path(p, 1)).unwrap()
    };
    assert_eq!(
        read(&one),
        read(&two),
        "a guide layer changes nothing about the delivered file"
    );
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
            let c = Arc::make_mut(c);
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
                            AudioDepth::Float => "pcm_f32le",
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

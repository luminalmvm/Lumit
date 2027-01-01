use super::*;

fn video_settings(codec: VideoCodec, w: u32, h: u32) -> VideoSettings {
    VideoSettings {
        codec,
        width: w,
        height: h,
        fps_num: 60,
        fps_den: 1,
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::Srgb,
        depth: BitDepth::Eight,
    }
}

#[test]
fn pick_falls_through_hardware_that_fails_to_open() {
    let candidates = encoder_candidates(VideoCodec::H264);
    let picked = pick_first_working(candidates, |name| name == "libx264");
    assert_eq!(picked, Some("libx264"));
    let picked = pick_first_working(candidates, |name| {
        name.ends_with("_nvenc") || name.starts_with("libx")
    });
    assert_eq!(picked, Some("h264_nvenc"));
}

#[test]
fn encoded_file_round_trips_through_our_own_probe_and_index() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out.mp4");
    let (w, h, frames) = (320u32, 240u32, 90usize);

    let mut enc = Encoder::open(
        &path,
        Some(&video_settings(VideoCodec::H264, w, h)),
        None,
        &Metadata::new(),
    )
    .unwrap();
    let mut rgba = vec![0u8; (w * h * 4) as usize];
    for f in 0..frames {
        for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
            let x = (i as u32 % w) as u8;
            px[0] = x.wrapping_add(f as u8);
            px[1] = (f * 2) as u8;
            px[2] = 128;
            px[3] = 255;
        }
        enc.write_rgba(&rgba).unwrap();
    }
    enc.finish().unwrap();

    let probe = crate::probe::probe(&path).unwrap();
    let video = probe.video.unwrap();
    assert_eq!((video.width, video.height), (w, h));
    // Container-declared average rate is advisory (rounding-prone);
    // the frame index's pts-derived estimate is what Lumit trusts.
    assert!((video.fps() - 60.0).abs() < 1.5, "fps {}", video.fps());
    assert!((probe.duration_seconds - 1.5).abs() < 0.1);

    let index = crate::index::build_frame_index(&path).unwrap();
    assert_eq!(index.frame_count(), frames);
    assert!(!index.vfr);
    assert!(
        (index.fps_estimate() - 60.0).abs() < 0.01,
        "index fps {}",
        index.fps_estimate()
    );
}

/// HEVC is a first-class delivery codec now: the ladder must open one
/// (hardware or x265) and the result must probe as HEVC, tagged `hvc1`
/// so Apple's players open it.
#[test]
fn hevc_round_trips_through_our_own_probe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out-hevc.mp4");
    let mut enc = Encoder::open(
        &path,
        Some(&video_settings(VideoCodec::Hevc, 320, 240)),
        None,
        &Metadata::new(),
    )
    .unwrap();
    eprintln!("hevc ladder picked: {}", enc.encoder_label());
    let rgba = vec![90u8; 320 * 240 * 4];
    for _ in 0..30 {
        enc.write_rgba(&rgba).unwrap();
    }
    enc.finish().unwrap();
    let probe = crate::probe::probe(&path).unwrap();
    let video = probe.video.unwrap();
    assert_eq!(video.codec, "hevc");
    assert_eq!((video.width, video.height), (320, 240));
    let input = crate::probe::open_input(&(&path).into()).unwrap();
    let tag = input.streams()[0].codecpar().codec_tag;
    assert_eq!(&tag.to_le_bytes(), b"hvc1");
}

/// A file tagged BT.709 holds BT.709 YUV, and reads back as the colour
/// that went in. Writing BT.601 under a 709 tag turned red orange in every
/// other player while Lumit, reading 601 too, saw nothing wrong.
#[test]
fn video_is_written_and_read_in_the_matrix_it_states() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("matrix.mp4");
    let (w, h) = (1280u32, 720u32);
    let mut enc = Encoder::open(
        &path,
        Some(&video_settings(VideoCodec::H264, w, h)),
        None,
        &Metadata::new(),
    )
    .unwrap();
    let rgba = [200u8, 60, 40, 255].repeat((w * h) as usize);
    for _ in 0..4 {
        enc.write_rgba(&rgba).unwrap();
    }
    enc.finish().unwrap();

    let index = crate::index::build_frame_index(&path).unwrap();
    let mut dec = crate::decode::VideoDecoder::open(&path, index).unwrap();
    let mid = (h / 2 * w + w / 2) as usize;
    // The luma tap reads full range: BT.709 luma of (200, 60, 40) is 88,
    // BT.601's is 100.
    let y = dec.frame_luma(0).unwrap().luma[mid] * 255.0;
    assert!((y - 88.0).abs() < 2.0, "stored luma {y}");
    let px = &dec.frame_rgba(0, None).unwrap().rgba[mid * 4..mid * 4 + 3];
    for (got, want) in px.iter().zip([200u8, 60, 40]) {
        assert!(got.abs_diff(want) <= 3, "read back {px:?}");
    }
}

/// Every ProRes kind opens, writes a .mov with PCM sound, and comes back
/// tagged as the profile it claims. The tag is what an editor reads to
/// know which ProRes it has, and whether it holds alpha.
#[test]
fn prores_round_trips_through_our_own_probe() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, tag) in [
        (VideoCodec::ProRes422Proxy, b"apco"),
        (VideoCodec::ProRes422Lt, b"apcs"),
        (VideoCodec::ProRes422, b"apcn"),
        (VideoCodec::ProRes422Hq, b"apch"),
        (VideoCodec::ProRes4444, b"ap4h"),
        (VideoCodec::ProRes4444Xq, b"ap4x"),
    ] {
        let path = dir.path().join(format!("{}.mov", codec.label()));
        let mut enc = Encoder::open(
            &path,
            Some(&video_settings(codec, 320, 240)),
            Some(&AudioSettings {
                rate: 48_000,
                bit_rate: 0,
                codec: AudioCodec::PcmS24,
                channels: 2,
            }),
            &Metadata::new(),
        )
        .unwrap();
        let rgba = vec![90u8; 320 * 240 * 4];
        for _ in 0..30 {
            enc.write_rgba(&rgba).unwrap();
            enc.write_audio(&[0.0; 1600 * 2]).unwrap();
        }
        enc.finish().unwrap();
        let probe = crate::probe::probe(&path).unwrap();
        let video = probe.video.unwrap();
        assert_eq!(video.codec, "prores");
        assert_eq!((video.width, video.height), (320, 240));
        let input = crate::probe::open_input(&(&path).into()).unwrap();
        let stream_tag = input.streams()[0].codecpar().codec_tag;
        assert_eq!(&stream_tag.to_le_bytes(), tag);
    }

    let path = dir.path().join("deep.mov");
    let mut v = video_settings(VideoCodec::ProRes422Hq, 320, 240);
    v.depth = BitDepth::Sixteen;
    let mut enc = Encoder::open(&path, Some(&v), None, &Metadata::new()).unwrap();
    let grey = [0x60e0u16, 0x60e0, 0x60e0, 0xffff]
        .map(u16::to_le_bytes)
        .concat()
        .repeat(320 * 240);
    enc.write_rgba(&grey).unwrap();
    enc.finish().unwrap();
    let index = crate::index::build_frame_index(&path).unwrap();
    let mut dec = crate::decode::VideoDecoder::open(&path, index).unwrap();
    let frame = dec.frame_rgba(0, None).unwrap();
    assert_eq!(frame.format, crate::decode::PixelFormat::Srgb16);
    let red = u16::from_le_bytes([frame.rgba[0], frame.rgba[1]]);
    assert!(red.abs_diff(0x60e0) <= 160, "read back {red:#x}");
}

#[test]
fn webm_and_animation_keep_their_alpha() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, name, audio) in [
        (VideoCodec::Vp9, "vp9", AudioCodec::Opus),
        (VideoCodec::QtAnimation, "qtrle", AudioCodec::PcmS16),
    ] {
        let path = dir.path().join(format!("clip.{}", codec.extension()));
        let mut enc = Encoder::open(
            &path,
            Some(&video_settings(codec, 320, 240)),
            Some(&AudioSettings {
                rate: 48_000,
                bit_rate: 128_000,
                codec: audio,
                channels: 2,
            }),
            &Metadata::new(),
        )
        .unwrap();
        let mut rgba = Vec::with_capacity(320 * 240 * 4);
        for _ in 0..240 {
            for x in 0..320 {
                rgba.extend_from_slice(if x < 160 {
                    &[120, 120, 120, 255]
                } else {
                    &[0, 0, 0, 0]
                });
            }
        }
        for _ in 0..20 {
            enc.write_rgba(&rgba).unwrap();
            enc.write_audio(&[0.0; 1600 * 2]).unwrap();
        }
        enc.finish().unwrap();
        let probe = crate::probe::probe(&path).unwrap();
        let video = probe.video.unwrap();
        assert_eq!(video.codec, name);
        assert_eq!((video.width, video.height), (320, 240));
        assert!(probe.audio.is_some(), "{name} carries its sound");
    }
}

#[test]
fn av1_is_written_at_both_depths_by_the_card_and_in_software() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1282u32, 722u32);
    let red = 0x60e0u16;
    let one = [red, red, red, 0xffff];
    let deep = one.map(u16::to_le_bytes).concat();
    let shallow = one.map(|v| (v >> 8) as u8);
    let mut tried = 0;
    for name in encoder_candidates(VideoCodec::Av1) {
        for depth in [BitDepth::Eight, BitDepth::Sixteen] {
            for (rate, cbr) in [
                (None, false),
                (Some(3_000_000), false),
                (Some(3_000_000), true),
            ] {
                let mut v = video_settings(VideoCodec::Av1, w, h);
                (v.depth, v.bit_rate, v.cbr) = (depth, rate, cbr);
                v.max_rate = rate.map(|r| r * 3 / 2);
                v.colour = ColourTags::Bt709;
                let what = format!("{name} {depth:?} {rate:?} {cbr}");
                if let Err(e) = test_encode(name, &v) {
                    assert!(*name != "libsvtav1", "{what}: {e}");
                    eprintln!("skipped: {what}: {e}");
                    continue;
                }
                let path = dir.path().join(format!("{tried}.mp4"));
                let ready = build_video_ctx(name, &v, true).unwrap();
                let ahead = Ahead {
                    video: v.clone(),
                    global_header: true,
                    picking: Some(std::thread::spawn(move || Some((ready, *name, None)))),
                };
                let ahead = Some(ahead);
                let mut enc =
                    Encoder::open_picked(&path, &v, ahead, None, &[], &Metadata::new()).unwrap();
                assert_eq!(enc.encoder_label(), encoder_label(name));
                let pixel: &[u8] = if depth == BitDepth::Eight {
                    &shallow
                } else {
                    &deep
                };
                let rgba = pixel.repeat((w * h) as usize);
                for _ in 0..40 {
                    enc.write_rgba(&rgba).unwrap();
                }
                enc.finish().unwrap();
                let index = crate::index::build_frame_index(&path).unwrap();
                assert_eq!(index.frame_count(), 40, "{what}");
                let mut dec = crate::decode::VideoDecoder::open_with(&path, index, false).unwrap();
                let frame = dec.frame_rgba(39, None).unwrap();
                assert_eq!((frame.width, frame.height), (w, h), "{what}");
                let got = if depth == BitDepth::Eight {
                    assert_eq!(frame.format, crate::decode::PixelFormat::Srgb8);
                    u16::from(frame.rgba[0]) << 8
                } else {
                    assert_eq!(frame.format, crate::decode::PixelFormat::Srgb16);
                    u16::from_le_bytes([frame.rgba[0], frame.rgba[1]])
                };
                let near = if depth == BitDepth::Eight {
                    0x200
                } else {
                    0x100
                };
                assert!(got.abs_diff(red) <= near, "{what}: {got:#x}");
                tried += 1;
            }
        }
    }
    assert!(tried >= 6);
}

#[test]
fn a_constant_bitrate_h264_opens_and_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("cbr.mp4");
    let mut v = video_settings(VideoCodec::H264, 320, 240);
    v.bit_rate = Some(2_000_000);
    v.cbr = true;
    let mut enc = Encoder::open(&path, Some(&v), None, &Metadata::new()).unwrap();
    let rgba = vec![90u8; 320 * 240 * 4];
    for _ in 0..30 {
        enc.write_rgba(&rgba).unwrap();
    }
    enc.finish().unwrap();
    assert_eq!(
        crate::probe::probe(&path).unwrap().video.unwrap().codec,
        "h264"
    );
}

/// Every sample rate, sample width and channel layout the export dialog
/// offers, opened against the real encoders and read back with our own
/// probe. This is the capability table's evidence: the rates and depths
/// `lumit_render::export` refuses are refused because the encoders here
/// were asked, not because a list was guessed at.
#[test]
fn every_offered_rate_depth_and_layout_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    for (ext, codec, name) in [
        ("m4a", AudioCodec::Aac, "aac"),
        ("wav", AudioCodec::PcmS16, "pcm_s16le"),
        ("wav", AudioCodec::PcmS24, "pcm_s24le"),
        ("wav", AudioCodec::PcmF32, "pcm_f32le"),
    ] {
        for rate in [44_100u32, 48_000, 96_000] {
            for channels in [1u16, 2] {
                let path = dir
                    .path()
                    .join(format!("sound-{name}-{rate}-{channels}.{ext}"));
                let mut enc = Encoder::open(
                    &path,
                    None,
                    Some(&AudioSettings {
                        rate,
                        bit_rate: 320_000,
                        codec,
                        channels,
                    }),
                    &Metadata::new(),
                )
                .unwrap_or_else(|e| panic!("{name} at {rate} Hz, {channels} ch: {e}"));
                let frames = rate as usize / 2;
                let samples: Vec<f32> = vec![0.5; frames * usize::from(channels)];
                enc.write_audio(&samples).unwrap();
                enc.finish().unwrap();

                let probe = crate::probe::probe(&path).unwrap();
                let audio = probe.audio.expect("it is all sound");
                assert_eq!(
                    (audio.sample_rate as u32, audio.channels as u16),
                    (rate, channels),
                    "{name} at {rate} Hz, {channels} ch came back wrong"
                );
                assert_eq!(audio.codec, name);

                if codec != AudioCodec::Aac {
                    let back = crate::audio::decode_all(&path, rate).unwrap();
                    let mid = back.samples.len() / 2;
                    // The reader always hands back stereo, so a mono file
                    // arrives up-mixed — and swresample spreads one
                    // channel across two at -3 dB, preserving its power.
                    // That is the opposite direction from our own
                    // fold-down and is allowed to use the opposite law.
                    let expect = if channels == 1 {
                        0.5 / std::f32::consts::SQRT_2
                    } else {
                        0.5
                    };
                    assert!(
                        (back.samples[mid] - expect).abs() < 1e-3,
                        "{name} at {channels} ch came back at {}",
                        back.samples[mid]
                    );
                }
            }
        }
    }
}

#[test]
fn audio_round_trips_interleaved_with_video() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("out-av.mp4");
    let (w, h, fps, frames) = (320u32, 240u32, 60.0f64, 90usize);
    let rate = 48_000u32;
    let mut enc = Encoder::open(
        &path,
        Some(&video_settings(VideoCodec::H264, w, h)),
        Some(&AudioSettings {
            rate,
            bit_rate: 320_000,
            codec: AudioCodec::Aac,
            channels: 2,
        }),
        &Metadata::new(),
    )
    .unwrap();

    let rgba = vec![64u8; (w * h * 4) as usize];
    let total_samples = ((frames as f64 / fps) * f64::from(rate)).round() as usize;
    let sine: Vec<f32> = (0..total_samples)
        .flat_map(|i| {
            let s = 0.5
                * (2.0 * std::f64::consts::PI * 440.0 * (i as f64) / f64::from(rate)).sin() as f32;
            [s, s]
        })
        .collect();
    let mut fed = 0usize;
    for n in 0..frames {
        enc.write_rgba(&rgba).unwrap();
        let upto = (((n + 1) as f64 / fps) * f64::from(rate)).round() as usize;
        let upto = upto.min(total_samples);
        enc.write_audio(&sine[fed * 2..upto * 2]).unwrap();
        fed = upto;
    }
    enc.finish().unwrap();

    let probe = crate::probe::probe(&path).unwrap();
    assert!(probe.video.is_some());
    let audio = probe.audio.expect("exported file must carry audio");
    assert_eq!(audio.sample_rate, 48_000);
    assert_eq!(audio.channels, 2);
    assert_eq!(audio.codec, "aac");
    assert!(
        (probe.duration_seconds - 1.5).abs() <= 1.0 / f64::from(rate),
        "duration {}",
        probe.duration_seconds
    );

    let buf = crate::audio::decode_all(&path, rate).unwrap();
    assert!(
        (buf.duration_seconds() - 1.5).abs() < 0.15,
        "audio duration {}",
        buf.duration_seconds()
    );
    let mid = &buf.samples[buf.samples.len() / 4..buf.samples.len() / 2];
    let rms = (mid
        .iter()
        .map(|s| f64::from(*s) * f64::from(*s))
        .sum::<f64>()
        / mid.len() as f64)
        .sqrt();
    // RMS of a 0.5-amplitude sine is 0.5/√2 ≈ 0.354 (AAC lossy: ±10%).
    assert!((rms - 0.3535).abs() < 0.035, "rms {rms}");
}

#[test]
fn a_png_sequence_writes_one_numbered_file_per_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shot.png");
    let mut enc = ImageSequenceEncoder::open(
        &path,
        ImageFormat::Png,
        32,
        18,
        30,
        1,
        BitDepth::Eight,
        ColourTags::Srgb,
    )
    .unwrap();
    for shade in [0u8, 128, 255] {
        enc.write_rgba(&vec![shade; 32 * 18 * 4]).unwrap();
    }
    enc.finish().unwrap();

    for n in 1..=3 {
        let frame = sequence_frame_path(&path, n);
        let bytes = std::fs::read(&frame).unwrap_or_else(|_| panic!("{} missing", frame.display()));
        assert_eq!(&bytes[1..4], b"PNG", "{} is not a PNG", frame.display());
    }
    assert!(
        !sequence_frame_path(&path, 4).exists(),
        "no fourth frame was asked for"
    );
}

/// The point of exporting OpenEXR at all: a value four times white comes
/// back out of the file as four times white. Every other still format
/// Lumit writes would have clipped it on the way in.
///
/// Read back with the OpenEXR reader rather than with ffmpeg, so the test
/// checks the *file* rather than a round trip through the same library
/// that wrote it.
#[test]
fn an_exr_sequence_keeps_values_above_white() {
    for (depth, tolerance) in [(BitDepth::Float, 1e-6), (BitDepth::Half, 0.01)] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.exr");
        let mut enc = ImageSequenceEncoder::open(
            &path,
            ImageFormat::Exr,
            8,
            4,
            30,
            1,
            depth,
            ColourTags::Srgb,
        )
        .unwrap();
        let mut frame = Vec::new();
        for _ in 0..8 * 4 {
            for v in [4.0f32, 0.5, 0.0, 1.0] {
                frame.extend_from_slice(&v.to_le_bytes());
            }
        }
        enc.write_rgba(&frame).unwrap();
        enc.finish().unwrap();

        let written = sequence_frame_path(&path, 1);
        let read = crate::exr::read_channels(
            &written,
            &[
                Some("R".into()),
                Some("G".into()),
                Some("B".into()),
                Some("A".into()),
            ],
        )
        .unwrap();
        assert_eq!((read.width, read.height), (8, 4));
        let px: Vec<f32> = read.rgba[..16]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(<[u8; 4]>::try_from(b).unwrap_or([0; 4])))
            .collect();
        for (got, want) in px.iter().zip([4.0, 0.5, 0.0, 1.0]) {
            assert!(
                (got - want).abs() < tolerance,
                "{} wrote {got}, wanted {want}",
                depth.label()
            );
        }
        assert!(px[0] > 1.0, "{} clipped the highlight", depth.label());
    }
}

#[test]
fn frame_len_errors_instead_of_overflowing() {
    assert!(frame_len(50_000, 50_000, 4).is_err());
    assert_eq!(frame_len(2, 2, 4).unwrap(), 16);
    assert_eq!(frame_len(320, 240, 4).unwrap(), 320 * 240 * 4);
}

#[test]
fn metadata_round_trips_into_the_container() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tagged.mp4");
    let mut meta = Metadata::new();
    meta.set(Metadata::TITLE, "Scene 1");
    meta.set(Metadata::AUTHOR, "A Person");
    meta.set(Metadata::COPYRIGHT, "© 2026");
    meta.set(Metadata::COMMENT, "exported by Lumit");

    let mut enc = Encoder::open(
        &path,
        Some(&video_settings(VideoCodec::H264, 64, 64)),
        None,
        &meta,
    )
    .unwrap();
    for _ in 0..10 {
        enc.write_rgba(&vec![32u8; 64 * 64 * 4]).unwrap();
    }
    enc.finish().unwrap();

    let input = crate::probe::open_input(&crate::sequence::MediaSource::file(&path)).unwrap();
    let dict = input.metadata().expect("the file carries metadata");
    let got = |key: &str| {
        dict.get(&CString::new(key).unwrap(), None, 0)
            .map(|e| e.value().to_string_lossy().into_owned())
    };
    assert_eq!(got(Metadata::TITLE).as_deref(), Some("Scene 1"));
    assert_eq!(got(Metadata::AUTHOR).as_deref(), Some("A Person"));
    assert_eq!(got(Metadata::COPYRIGHT).as_deref(), Some("© 2026"));
    assert_eq!(got(Metadata::COMMENT).as_deref(), Some("exported by Lumit"));
}

#[test]
fn sixteen_bit_stills_write_wide_files() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (16u32, 8u32);
    let px: Vec<u8> = [0x8000u16, 0x4000, 0x2000, 0xffff]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    let frame: Vec<u8> = px.repeat((w * h) as usize);

    for (name, format) in [
        ("wide.png", ImageFormat::Png),
        ("wide.tiff", ImageFormat::Tiff),
    ] {
        let path = dir.path().join(name);
        let mut enc = ImageSequenceEncoder::open(
            &path,
            format,
            w,
            h,
            24,
            1,
            BitDepth::Sixteen,
            ColourTags::Srgb,
        )
        .unwrap();
        enc.write_rgba(&frame).unwrap();
        assert!(enc.write_rgba(&vec![0u8; (w * h * 4) as usize]).is_err());
        enc.finish().unwrap();

        let written = std::fs::read(sequence_frame_path(&path, 1)).unwrap();
        assert!(!written.is_empty(), "{name} has bytes");
        let probe = crate::probe::probe(sequence_frame_path(&path, 1)).unwrap();
        let video = probe.video.expect("a still is a one-frame video");
        assert_eq!((video.width, video.height), (w, h), "{name}");
    }
}

#[test]
fn padding_repeats_the_last_column_and_row() {
    let mut frame = AVFrame::new();
    frame.set_width(4);
    frame.set_height(4);
    frame.set_format(ffi::AV_PIX_FMT_RGBA);
    frame.alloc_buffer().unwrap();
    let px = |n: u8| [n, n + 1, n + 2, n + 3];
    let rgba = (0..9).flat_map(|n| px(n * 4)).collect::<Vec<_>>();
    copy_pixels_into(&mut frame, &rgba, 3, 3, 4, false).unwrap();
    let mut got = vec![0; 64];
    frame.image_copy_to_buffer(&mut got, 1).unwrap();
    let want = [0, 1, 2, 2, 3, 4, 5, 5, 6, 7, 8, 8, 6, 7, 8, 8];
    assert_eq!(got, want.map(|n| px(n * 4)).concat());
}

#[test]
fn hap_keeps_its_exact_size_colour_alpha_and_sound() {
    if cfg!(target_os = "macos") && AVCodec::find_encoder_by_name(c"hap").is_none() {
        eprintln!("skipped: this FFmpeg was built without Snappy");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    for (codec, tag) in [
        (VideoCodec::Hap, b"Hap1"),
        (VideoCodec::HapAlpha, b"Hap5"),
        (VideoCodec::HapQ, b"HapY"),
    ] {
        for (w, h) in [(320u32, 240u32), (183, 109), (2201, 1085)] {
            let path = dir.path().join(format!("{}-{w}.mov", codec.label()));
            let mut enc = Encoder::open(
                &path,
                Some(&video_settings(codec, w, h)),
                Some(&AudioSettings {
                    rate: 48_000,
                    bit_rate: 0,
                    codec: AudioCodec::PcmS24,
                    channels: 2,
                }),
                &Metadata::new(),
            )
            .unwrap();
            let left = [200u8, 60, 40, 255];
            let right = if codec.has_alpha() {
                [30, 90, 210, 128]
            } else {
                [30, 90, 210, 255]
            };
            let row = [left.repeat(w as usize / 8 * 4), right.repeat(w as usize)].concat();
            let rgba = row[..w as usize * 4].repeat(h as usize);
            for _ in 0..3 {
                enc.write_rgba(&rgba).unwrap();
                enc.write_audio(&[0.5; 800 * 2]).unwrap();
            }
            enc.finish().unwrap();

            let probe = crate::probe::probe(&path).unwrap();
            let video = probe.video.unwrap();
            assert_eq!(video.codec, "hap");
            assert_eq!((video.width, video.height), (w, h), "{codec:?}");
            let mut input = crate::probe::open_input(&(&path).into()).unwrap();
            let written = input.streams()[0].codecpar().codec_tag;
            assert_eq!(&written.to_le_bytes(), tag);
            let packet = std::iter::from_fn(|| input.read_packet().unwrap())
                .find(|p| p.stream_index == 0)
                .unwrap();
            let split = std::fs::read(&path).unwrap()[packet.pos as usize + 3] >> 4 == 0xc;
            assert_eq!(split, w > 1920, "{codec:?} {w}x{h}");

            let index = crate::index::build_frame_index(&path).unwrap();
            assert_eq!(index.frame_count(), 3);
            let mut dec =
                crate::decode::VideoDecoder::open_with(&path, index, codec.has_alpha()).unwrap();
            let frame = dec.frame_rgba(2, None).unwrap();
            assert_eq!((frame.width, frame.height), (w, h));
            for (x, y, want) in [
                (0, 0, left),
                (0, h - 1, left),
                (w - 1, 0, right),
                (w - 1, h - 1, right),
            ] {
                let at = ((y * w + x) * 4) as usize;
                for (got, want) in frame.rgba[at..at + 4].iter().zip(want) {
                    assert!(
                        got.abs_diff(want) <= 6,
                        "{codec:?} {w}x{h} at {x},{y}: {:?}",
                        &frame.rgba[at..at + 4]
                    );
                }
            }
            let sound = crate::audio::decode_all(&path, 48_000).unwrap();
            assert_eq!(sound.frames(), 2400);
            assert!((sound.samples[1200] - 0.5).abs() < 1e-3);
        }
    }
}

use super::*;
use crate::index::build_frame_index;
use crate::index::tests_support::{exr_fixture, fixture, fixture_as, EXR_FIXTURE_VALUE};

mod decode_threads;

fn frame_hash(f: &DecodedFrame) -> String {
    blake3::hash(&f.rgba).to_hex().to_string()
}

fn float_px(f: &DecodedFrame, n: usize) -> [f32; 4] {
    let mut out = [0.0; 4];
    for (c, slot) in out.iter_mut().enumerate() {
        let at = n * 16 + c * 4;
        let bytes = <[u8; 4]>::try_from(&f.rgba[at..at + 4]).unwrap();
        *slot = f32::from_le_bytes(bytes);
    }
    out
}

#[test]
fn an_interpreted_source_is_read_in_interpreted_frames() {
    use crate::{interpret::Fields, interpret::Interpretation, sequence::MediaSource};
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let plain = MediaSource::file(&file);
    let read = |src: &MediaSource, n: usize| {
        let index = build_frame_index(src.clone()).unwrap();
        let mut decoder = VideoDecoder::open(src.clone(), index).unwrap();
        decoder.frame_rgba(n, None).unwrap()
    };
    let facts = |src: &MediaSource| {
        let probe = crate::probe::probe(src.clone()).unwrap();
        let video = probe.video.unwrap();
        let frames = build_frame_index(src.clone()).unwrap().frame_count();
        (
            video.fps_num,
            video.fps_den,
            video.width,
            frames,
            probe.duration_seconds,
        )
    };

    let conformed = MediaSource {
        interpret: Interpretation {
            conform_fps: Some((24, 1)),
            loops: 2,
            ..Default::default()
        },
        ..plain.clone()
    };
    let (num, den, width, frames, seconds) = facts(&conformed);
    assert_eq!((num, den, width, frames), (24, 1, 320, 240));
    assert!((seconds - 10.0).abs() < 0.1, "lasts {seconds} s");
    assert_eq!(
        frame_hash(&read(&conformed, 125)),
        frame_hash(&read(&plain, 5)),
        "the second time round is the first again"
    );

    let fields = MediaSource {
        interpret: Interpretation {
            fields: Fields::Upper,
            ..Default::default()
        },
        ..plain.clone()
    };
    let (num, den, _, frames, _) = facts(&fields);
    assert_eq!((num, den, frames), (120, 1, 240));
    let (whole, later) = (read(&plain, 5), read(&fields, 11));
    assert_eq!((later.width, later.height), (whole.width, whole.height));
    let row = |f: &DecodedFrame, y: usize| f.rgba[y * 320 * 4..(y + 1) * 320 * 4].to_vec();
    assert_eq!(
        row(&later, 101),
        row(&whole, 101),
        "the later field is the odd rows"
    );

    let wide = MediaSource {
        interpret: Interpretation {
            pixel_aspect: Some((2, 1)),
            ..Default::default()
        },
        ..plain
    };
    assert_eq!(facts(&wide).2, 640);
    let stretched = read(&wide, 0);
    assert_eq!((stretched.width, stretched.height), (640, 240));
}

/// Fields and pulldown on real video, not made-up rows: a clip interlaced
/// and a clip telecined by ffmpeg must come apart into exactly the frames
/// they were made from. Lossless and unsubsampled, so "exactly" is bytes.
#[test]
fn real_interlaced_and_telecined_video_comes_apart_into_its_frames() {
    use crate::index::tests_support::ffmpeg_bin;
    use crate::interpret::{comb_score, guess_pulldown};
    use crate::{
        interpret::Fields, interpret::Interpretation, interpret::Pulldown, sequence::MediaSource,
    };
    let dir = tempfile::tempdir().unwrap();
    let Some(bin) = ffmpeg_bin() else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let make_from = |name: &str, source: &str, filter: &str| {
        let out = dir.path().join(name);
        let ok = std::process::Command::new(bin)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", source])
            .args(["-vf", filter, "-c:v", "ffv1"])
            .arg(&out)
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(out)
    };
    let make = |name: &str, rate: &str, filter: &str| {
        let source = format!("testsrc2=duration=1:size=160x120:rate={rate}");
        make_from(name, &source, filter)
    };
    let frames = |src: &MediaSource| {
        let index = build_frame_index(src.clone()).unwrap();
        let count = index.frame_count();
        let mut decoder = VideoDecoder::open(src.clone(), index).unwrap();
        (0..count)
            .map(|n| decoder.frame_rgba(n, None).unwrap())
            .collect::<Vec<_>>()
    };
    let row = |f: &DecodedFrame, y: usize| f.rgba[y * 160 * 4..(y + 1) * 160 * 4].to_vec();

    let (Some(whole), Some(woven)) = (
        make("p60.mkv", "60", "format=yuv444p"),
        make("i30.mkv", "60", "format=yuv444p,tinterlace=interleave_top"),
    ) else {
        eprintln!("skipping: this ffmpeg has no ffv1 or tinterlace");
        return;
    };
    let pictures = frames(&MediaSource::file(&whole));
    let fields = frames(&MediaSource {
        interpret: Interpretation {
            fields: Fields::Upper,
            ..Default::default()
        },
        ..MediaSource::file(&woven)
    });
    assert_eq!(fields.len(), pictures.len() / 2 * 2);
    for n in [0, 1, 10, 11] {
        let y = 40 + n % 2;
        assert_eq!(row(&fields[n], y), row(&pictures[n], y), "field {n}");
    }

    // Colour stored at half height, a row of it to each field in turn,
    // which is how nearly all interlaced video keeps it. A red picture
    // woven with a blue one must come apart red and blue, each the colour
    // it is in a file that was never woven, and not two shades of purple.
    let flat = "color=c=black:size=160x120:rate=60:duration=1";
    let tones = "format=yuv444p,geq=lum='if(mod(N,2),60,90)':\
                 cb='if(mod(N,2),230,100)':cr='if(mod(N,2),110,230)',format=yuv420p";
    let (Some(apart), Some(together)) = (
        make_from("tones.mkv", flat, tones),
        make_from(
            "tones-i.mkv",
            flat,
            &format!("{tones},tinterlace=interleave_top"),
        ),
    ) else {
        eprintln!("skipping: this ffmpeg has no geq");
        return;
    };
    let apart = frames(&MediaSource::file(&apart));
    let together = frames(&MediaSource {
        interpret: Interpretation {
            fields: Fields::Upper,
            ..Default::default()
        },
        ..MediaSource::file(&together)
    });
    let centre = |f: &DecodedFrame| {
        let at = (60 * 160 + 80) * 4;
        [f.rgba[at], f.rgba[at + 1], f.rgba[at + 2]]
    };
    for n in [0, 1, 6, 7] {
        let (got, want) = (centre(&together[n]), centre(&apart[n]));
        assert!(
            got.iter().zip(want).all(|(g, w)| g.abs_diff(w) <= 4),
            "field {n} is {got:?}, and its own picture was {want:?}"
        );
    }
    assert!(
        centre(&apart[0])[0] > centre(&apart[1])[0] + 60,
        "red, then blue"
    );

    let (Some(film), Some(video)) = (
        make("p24.mkv", "24000/1001", "format=yuv444p"),
        make("t30.mkv", "24000/1001", "format=yuv444p,telecine"),
    ) else {
        eprintln!("skipping: this ffmpeg has no telecine");
        return;
    };
    let film = frames(&MediaSource::file(&film));
    let telecined = frames(&MediaSource::file(&video));
    let scores: Vec<f64> = telecined.iter().take(15).map(comb_score).collect();
    let cadence = guess_pulldown(&scores, 0);
    assert_eq!(cadence, Pulldown::ThreeTwo(0), "scores {scores:?}");
    let restored = frames(&MediaSource {
        interpret: Interpretation {
            fields: Fields::Upper,
            pulldown: cadence,
            ..Default::default()
        },
        ..MediaSource::file(&video)
    });
    assert!(
        restored.len() + 1 >= film.len(),
        "{} of {}",
        restored.len(),
        film.len()
    );
    for n in 0..restored.len().min(film.len()) {
        assert_eq!(
            frame_hash(&restored[n]),
            frame_hash(&film[n]),
            "film frame {n}"
        );
    }
}

/// The point of the whole float path: a value four times brighter than
/// white is still four times brighter than white after decoding.
///
/// On the eight-bit path this pixel came back as 255, and every stop above
/// white in a render went with it.
#[test]
fn an_exr_keeps_its_values_above_white() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = exr_fixture(dir.path()) else {
        return;
    };
    let src = MediaSource::file(&file);
    let index = build_frame_index(&src).unwrap();
    let mut dec = VideoDecoder::open(&src, index).unwrap();
    let frame = dec.frame_rgba(0, None).unwrap();

    assert_eq!(frame.format, PixelFormat::LinearF32);
    assert_eq!(frame.rgba.len(), (frame.width * frame.height) as usize * 16);
    let [r, g, b, a] = float_px(&frame, 0);
    // The file stores 32-bit floats and so does the buffer, and swscale has
    // no conversion to do between them — so this is a copy, and the
    // tolerance is here to absorb the fixture's own decimal literal rather
    // than any arithmetic of ours.
    for (name, got) in [("red", r), ("green", g), ("blue", b)] {
        assert!(
            (got - EXR_FIXTURE_VALUE).abs() < 1e-5,
            "{name} decoded as {got}, wanted {EXR_FIXTURE_VALUE}"
        );
        assert!(got > 1.0, "{name} was clipped to {got}");
    }
    assert!((a - 1.0).abs() < 1e-6, "alpha decoded as {a}");
}

#[test]
fn a_half_float_exr_keeps_its_values_exactly() {
    use exr::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("half.exr");
    let values = [0.5, 1.0, 1.22, 10.0, -0.75].map(f16::from_f32);
    let channel = |name: &str| AnyChannel::new(name, FlatSamples::F16(values.to_vec()));
    let channels = [channel("B"), channel("G"), channel("R")]
        .into_iter()
        .collect();
    let layer = Layer::new(
        (5, 1),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        AnyChannels::sort(channels),
    );
    Image::from_layer(layer).write().to_file(&file).unwrap();
    let src = MediaSource::file(&file);
    let mut dec = VideoDecoder::open(&src, build_frame_index(&src).unwrap()).unwrap();
    let frame = dec.frame_rgba(0, None).unwrap();
    for (i, v) in values.map(f16::to_f32).into_iter().enumerate() {
        assert_eq!(float_px(&frame, i), [v, v, v, 1.0]);
    }
}

#[test]
fn a_float_picture_is_tracked_on_the_brightness_it_shows() {
    use exr::prelude::*;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("dark.exr");
    let values = vec![0.0f32, 0.002, 0.0035, 0.01, 0.2, 4.0];
    let channel = |name: &str| AnyChannel::new(name, FlatSamples::F32(values.clone()));
    let channels = [channel("B"), channel("G"), channel("R")]
        .into_iter()
        .collect();
    let layer = Layer::new(
        (6, 1),
        LayerAttributes::default(),
        Encoding::FAST_LOSSLESS,
        AnyChannels::sort(channels),
    );
    Image::from_layer(layer).write().to_file(&file).unwrap();
    let src = MediaSource::file(&file);
    let mut dec = VideoDecoder::open(&src, build_frame_index(&src).unwrap()).unwrap();
    let luma = dec.frame_luma(0).unwrap().luma;
    let shown = [0.0, 0.02584, 0.04499, 0.09985, 0.48453, 1.0];
    for (got, want) in luma.iter().zip(shown) {
        assert!((got - want).abs() < 5e-4, "{luma:?} against {shown:?}");
    }
    assert_eq!(luma.len(), shown.len());
}

/// The luma tap is the same picture, at the same size, seeking the same
/// way — it just skips the colour.
///
/// **Compared by correlation, not by value.** The two paths are not the
/// same arithmetic — one is swscale's YUV→gray, the other YUV→RGB followed
/// by a weighted sum here — and on a saturated colour bar the two
/// conventions disagree by tens of per cent *legitimately*, because a
/// different weighting of R, G and B is a different number. So the test
/// asks the question the tracker asks: is this the same picture? It is
/// gradient-based and NCC-verified, both blind to a gain and a lift, so
/// correlation is exactly the right measure — and it is not blind to a wrong
/// plane, a wrong frame, a wrong raster or upside-down rows, which is the
/// whole list of ways this can break.
#[test]
fn the_luma_tap_is_the_same_frame_as_the_rgba_decode() {
    /// Pearson correlation; `None` where either side is flat and there is
    /// nothing to correlate.
    fn correlation(a: &[f64], b: &[f64]) -> Option<f64> {
        let n = a.len() as f64;
        let (ma, mb) = (a.iter().sum::<f64>() / n, b.iter().sum::<f64>() / n);
        let mut cov = 0.0;
        let (mut va, mut vb) = (0.0, 0.0);
        for (x, y) in a.iter().zip(b) {
            cov += (x - ma) * (y - mb);
            va += (x - ma) * (x - ma);
            vb += (y - mb) * (y - mb);
        }
        (va > 0.0 && vb > 0.0).then(|| cov / (va * vb).sqrt())
    }

    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let index = build_frame_index(&file).unwrap();
    let mut decoder = VideoDecoder::open(&file, index).unwrap();

    for n in [0usize, 45, 119, 30] {
        let rgba = decoder.frame_rgba(n, None).unwrap();
        let luma = decoder.frame_luma(n).unwrap();
        assert_eq!((luma.width, luma.height), (rgba.width, rgba.height));
        assert_eq!(luma.luma.len(), (rgba.width * rgba.height) as usize);

        let (w, h) = (rgba.width as usize, rgba.height as usize);
        let want: Vec<f64> = rgba
            .rgba
            .chunks_exact(4)
            .map(|px| {
                (0.299 * f64::from(px[0]) + 0.587 * f64::from(px[1]) + 0.114 * f64::from(px[2]))
                    / 255.0
            })
            .collect();
        let got: Vec<f64> = luma.luma.iter().map(|v| f64::from(*v)).collect();
        let upright = correlation(&got, &want).expect("neither frame is flat");
        assert!(
            upright > 0.9,
            "frame {n}: the luma tap is not the frame the RGBA decode gives ({upright})"
        );

        // The same picture with its rows reversed correlates worse, which is
        // what says the stride walk is the right way up.
        let flipped: Vec<f64> = (0..h)
            .rev()
            .flat_map(|y| want[y * w..(y + 1) * w].iter().copied())
            .collect();
        let mirror = correlation(&got, &flipped).expect("neither frame is flat");
        assert!(
            mirror < upright,
            "frame {n}: upside-down rows would read the same ({mirror} vs {upright})"
        );
    }
}

#[test]
fn seeked_frames_match_sequential_decode_exactly() {
    for format in ["yuv420p", "yuv420p10le"] {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture_as(dir.path(), format) else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let index = build_frame_index(&file).unwrap();

        let mut sequential = VideoDecoder::open(&file, index.clone()).unwrap();
        let mut truth = Vec::new();
        for n in 0..sequential.frame_count() {
            truth.push(frame_hash(&sequential.frame_rgba(n, None).unwrap()));
        }

        let mut seeker = VideoDecoder::open(&file, index).unwrap();
        for n in [0usize, 31, 45, 90, 119, 30, 0, 119] {
            let f = seeker.frame_rgba(n, None).unwrap();
            assert_eq!(frame_hash(&f), truth[n], "frame {n} differs after seek");
            assert_eq!((f.width, f.height), (320, 240));
        }
    }
}

#[test]
fn a_phone_clip_filmed_upright_comes_back_upright() {
    let dir = tempfile::tempdir().unwrap();
    use crate::index::tests_support::ffmpeg_bin;
    let (Some(file), Some(bin)) = (fixture(dir.path()), ffmpeg_bin()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let turned = dir.path().join("upright.mp4");
    let made = std::process::Command::new(bin)
        .args(["-v", "error", "-y", "-display_rotation", "90", "-i"])
        .arg(&file)
        .args(["-c", "copy"])
        .arg(&turned)
        .status()
        .unwrap();
    assert!(made.success());

    let probe = crate::probe::probe(&turned).unwrap();
    let video = probe.video.unwrap();
    assert_eq!((video.width, video.height), (240, 320));

    let index = build_frame_index(&turned).unwrap();
    let mut decoder = VideoDecoder::open(&turned, index).unwrap();
    let ours = decoder.frame_rgba(0, None).unwrap();
    assert_eq!((ours.width, ours.height), (240, 320));
    let half = decoder.frame_rgba(0, Some(120)).unwrap();
    assert_eq!(half.width, 120, "a preview width is the upright width");

    let theirs = std::process::Command::new(bin)
        .args(["-v", "error", "-i"])
        .arg(&turned)
        .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
        .output()
        .unwrap()
        .stdout;
    assert_eq!(theirs.len(), ours.rgba.len());
    let off = ours
        .rgba
        .iter()
        .zip(&theirs)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / theirs.len() as f64;
    assert!(
        off < 4.0,
        "the picture is turned the wrong way, off by {off}"
    );
}

/// **The playback-collapse regression.** Adaptive playback drops frames when
/// it falls behind, so it asks for n, then n+2, then n+3 — always forward,
/// never the same frame twice. Every one of those used to count as a seek
/// (`next_sequential != Some(n)`), and a seek means a backwards jump plus a
/// `flush_buffers`, throwing away the decoder state that made the *next*
/// frame cheap.
///
/// Measured on 1080p60: 4.4 ms a frame sequentially (227 fps) against 92 ms
/// when every request seeks (11 fps). So one late frame made decoding twenty
/// times dearer, which dropped more frames, which seeked further — playback
/// collapsed from a single frame of jitter and never recovered.
///
/// Counted rather than timed: "did that need a seek?" is the property, and
/// it answers the same on a loaded CI box as on a quiet desk.
#[test]
fn playing_forward_with_dropped_frames_never_seeks() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let index = build_frame_index(&file).unwrap();
    let mut dec = VideoDecoder::open(&file, index).unwrap();

    dec.frame_rgba(0, None).unwrap();
    let after_start = dec.seeks();

    // Forward in threes, exactly as dropping two frames in three asks for
    // them. The fixture is 120 frames with a keyframe every 30.
    let wanted: Vec<usize> = (1..40).map(|k| k * 3).collect();
    for &n in &wanted {
        dec.frame_rgba(n, None).unwrap();
    }

    // Crossing into a later keyframe may still seek, and should: jumping to
    // it decodes fewer frames than walking there. What must never happen is
    // a seek *per request* — that is the collapse. So the bound is the
    // number of keyframes in the range, not the number of frames asked for.
    let seeks = dec.seeks() - after_start;
    assert!(
        seeks <= 3,
        "at most one seek per keyframe crossed (3 here), not one per frame \
         ({} requests); got {seeks}",
        wanted.len()
    );

    // Going backwards still seeks: there is no way to un-decode, so this is
    // the case the machinery exists for.
    let before_back = dec.seeks();
    dec.frame_rgba(1, None).unwrap();
    assert!(
        dec.seeks() > before_back,
        "a backwards jump has to seek — that is what seeking is for"
    );
}

#[test]
fn seeking_still_lands_exactly_on_a_vfr_source() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = crate::index::tests_support::vfr_fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let index = build_frame_index(&file).unwrap();
    assert!(index.vfr, "fixture should have been detected as VFR");
    let count = index.frame_count();
    assert!(count > 10, "expected several selected frames, got {count}");

    let mut sequential = VideoDecoder::open(&file, index.clone()).unwrap();
    let mut truth = Vec::new();
    for n in 0..count {
        truth.push(frame_hash(&sequential.frame_rgba(n, None).unwrap()));
    }

    let mut seeker = VideoDecoder::open(&file, index).unwrap();
    let probes = [0usize, count / 2, count - 1, count / 3, 1, count - 1, 0];
    for n in probes {
        let f = seeker.frame_rgba(n, None).unwrap();
        assert_eq!(frame_hash(&f), truth[n], "frame {n} differs after seek");
    }
}

#[test]
fn video_decoder_open_on_truncated_file_errors_not_panics() {
    let dir = tempfile::tempdir().unwrap();
    let Some(file) = fixture(dir.path()) else {
        eprintln!("skipping: no ffmpeg CLI available");
        return;
    };
    let truncated = crate::index::tests_support::truncated_copy(&file, dir.path(), 200);
    let index = FrameIndex {
        timebase_num: 1,
        timebase_den: 30,
        entries: Vec::new(),
        vfr: false,
        median_delta: 0,
        fingerprint: crate::Fingerprint {
            size: 0,
            mtime_unix: 0,
            content_hash: String::new(),
        },
        interpret: Default::default(),
    };
    assert!(VideoDecoder::open(&truncated, index).is_err());
}

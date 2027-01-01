use crate::decode::{PixelFormat, VideoDecoder};
use crate::encode::audio_codec::AudioCodec;
use crate::encode::{
    AudioSettings, BitDepth, ColourTags, Encoder, Metadata, VideoCodec, VideoCodec::*,
    VideoSettings,
};
use rsmpeg::ffi;
use std::path::Path;

const FRAMES: usize = 20;
const LEFT: [u16; 3] = [0xc8c8, 0x3c3c, 0x2828];
const RIGHT: [u16; 3] = [0x1e1e, 0x5a5a, 0xd2d2];
const DEEP: u16 = 0x0055;

fn settings(codec: VideoCodec, (width, height): (u32, u32), depth: BitDepth) -> VideoSettings {
    VideoSettings {
        codec,
        width,
        height,
        fps_num: 30,
        fps_den: 1,
        bit_rate: None,
        max_rate: None,
        cbr: false,
        colour: ColourTags::Bt709,
        depth,
    }
}

fn sound() -> AudioSettings {
    AudioSettings {
        rate: 48_000,
        bit_rate: 192_000,
        codec: AudioCodec::PcmS16,
        channels: 2,
    }
}

fn pixel(colour: [u16; 3], alpha: u16, depth: BitDepth) -> Vec<u8> {
    let all = [colour[0], colour[1], colour[2], alpha];
    if depth == BitDepth::Eight {
        all.map(|v| (v >> 8) as u8).to_vec()
    } else {
        let deep = |v: u16| if v == 0xffff { v } else { v + DEEP };
        all.map(|v| deep(v).to_le_bytes()).concat()
    }
}

fn picture(v: &VideoSettings, n: usize) -> Vec<u8> {
    let (w, h) = (v.width as usize, v.height as usize);
    let clear = if v.codec.has_alpha() { 0x8080 } else { 0xffff };
    let [left, right] = [(LEFT, 0xffff), (RIGHT, clear)].map(|(c, a)| pixel(c, a, v.depth));
    let row = [left.repeat(w / 2), right.repeat(w - w / 2)].concat();
    let marked = [right.repeat(w / 2), left.repeat(w - w / 2)].concat();
    let band = h / FRAMES;
    (0..h)
        .flat_map(|y| if y / band == n { &marked } else { &row })
        .copied()
        .collect()
}

fn write(path: &Path, v: &VideoSettings) {
    let sound = sound();
    let sound = (v.codec != Mpeg2).then_some(&sound);
    let mut enc = Encoder::open(path, Some(v), sound, &Metadata::new())
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    for n in 0..FRAMES {
        enc.write_rgba(&picture(v, n)).unwrap();
        if sound.is_some() {
            enc.write_audio(&[0.25; 1600 * 2]).unwrap();
        }
    }
    enc.finish().unwrap();
}

fn comes_back(path: &Path, v: &VideoSettings, near: u16) {
    let what = path.file_name().unwrap().to_string_lossy();
    let index = crate::index::build_frame_index(path).unwrap();
    assert_eq!(index.frame_count(), FRAMES, "{what}");
    let fps = f64::from(v.fps_num) / f64::from(v.fps_den);
    assert!((index.fps_estimate() - fps).abs() < 0.5, "{what}");
    let read = crate::probe::probe(path).unwrap().video.unwrap();
    assert_eq!((read.width, read.height), (v.width, v.height), "{what}");
    assert!((read.fps() - fps).abs() < 0.05, "{what}: {}", read.fps());
    assert_eq!(
        crate::probe::facts(&path.into()).unwrap().has_alpha,
        v.codec.has_alpha(),
        "{what}"
    );

    let mut dec = VideoDecoder::open_with(path, index, v.codec.has_alpha()).unwrap();
    for n in [FRAMES - 1, 0, 7] {
        let frame = dec.frame_rgba(n, None).unwrap();
        assert_eq!((frame.width, frame.height), (v.width, v.height), "{what}");
        let always_deep = matches!(v.codec, DnxhrHqx | Dnxhr444 | CineForm);
        let wide = if v.depth == BitDepth::Eight && !always_deep {
            assert_eq!(frame.format, PixelFormat::Srgb8, "{what}");
            frame.rgba.iter().map(|b| u16::from(*b) * 257).collect()
        } else {
            assert_eq!(frame.format, PixelFormat::Srgb16, "{what}");
            let words = frame.rgba.chunks_exact(2);
            Vec::from_iter(words.map(|b| u16::from_le_bytes([b[0], b[1]])))
        };
        let sent = picture(v, n);
        let (w, h) = (v.width as usize, v.height as usize);
        let band = h / FRAMES;
        for (x, y) in [
            (4, band * n + band / 2),
            (w - 1, band * n + band / 2),
            (4, band * ((n + 5) % FRAMES) + band / 2),
            (w - 1, band * ((n + 5) % FRAMES) + band / 2),
        ] {
            for c in 0..4 {
                let at = (y * w + x) * 4 + c;
                let want = if v.depth == BitDepth::Eight {
                    u16::from(sent[at]) * 257
                } else {
                    u16::from_le_bytes([sent[at * 2], sent[at * 2 + 1]])
                };
                let got = wide[at];
                assert!(
                    got.abs_diff(want) <= near,
                    "{what} frame {n} at {x},{y} channel {c}: {got:#x} for {want:#x}"
                );
            }
        }
    }
}

fn tags(
    path: &Path,
) -> (
    ffi::AVColorPrimaries,
    ffi::AVColorTransferCharacteristic,
    ffi::AVColorSpace,
    ffi::AVColorRange,
) {
    let input = crate::probe::open_input(&path.into()).unwrap();
    let par = input.streams()[0].codecpar();
    (
        par.color_primaries,
        par.color_trc,
        par.color_space,
        par.color_range,
    )
}

#[test]
fn every_added_codec_keeps_its_frames_depth_colour_and_transparency() {
    let dir = tempfile::tempdir().unwrap();
    let mut written = 0;
    for (codec, name, endings, near) in [
        (DnxhrLb, "dnxhd", &["mov", "mkv"][..], 0x400),
        (DnxhrSq, "dnxhd", &["mov", "mkv"], 0x300),
        (DnxhrHq, "dnxhd", &["mov", "mkv"], 0x300),
        (DnxhrHqx, "dnxhd", &["mov", "mkv"], 0x200),
        (Dnxhr444, "dnxhd", &["mov", "mkv"], 0x200),
        (CineForm, "cfhd", &["mov", "mkv"], 0x100),
        (Ffv1, "ffv1", &["mov", "mkv"], 0),
        (UtVideo, "utvideo", &["mov", "mkv"], 0),
        (MagicYuv, "magicyuv", &["mov", "mkv"], 0),
        (Jpeg2000, "jpeg2000", &["mov", "mkv"], 0),
        (Mpeg2, "mpeg2video", &["mp4", "mov", "mkv"], 0x500),
        (MotionJpeg, "mjpeg", &["mov", "mkv"], 0x400),
    ] {
        for ending in endings {
            for depth in [BitDepth::Eight, BitDepth::Sixteen] {
                if depth == BitDepth::Sixteen && !codec.deep() {
                    continue;
                }
                let path = dir.path().join(format!("{codec:?} {depth:?}.{ending}"));
                let v = settings(codec, (360, 240), depth);
                write(&path, &v);
                let read = crate::probe::probe(&path).unwrap();
                assert_eq!(read.video.unwrap().codec, name);
                assert_eq!(read.audio.is_some(), codec != Mpeg2);
                comes_back(&path, &v, near);
                let (primaries, curve, matrix, range) = tags(&path);
                let what = format!("{codec:?} {depth:?} {ending}");
                assert_eq!((primaries, curve), (1, 1), "{what}");
                match codec {
                    MotionJpeg => assert!(matches!(matrix, 5 | 6), "{what}: {matrix}"),
                    c if c.rgb() => assert_eq!(matrix, 0, "{what}"),
                    _ => assert_eq!(matrix, 1, "{what}"),
                }
                let full = codec.rgb() || codec == MotionJpeg;
                let stated = if full {
                    ffi::AVCOL_RANGE_JPEG
                } else {
                    ffi::AVCOL_RANGE_MPEG
                };
                assert!(
                    [ffi::AVCOL_RANGE_UNSPECIFIED, stated].contains(&range),
                    "{what}: {range}"
                );
                if *ending == "mkv" {
                    assert_eq!(range, stated, "{what}");
                }
                written += 1;
            }
        }
    }
    assert_eq!(written, 35);
}

#[test]
fn sizes_and_rates_an_encoder_refuses_still_make_a_right_file() {
    let dir = tempfile::tempdir().unwrap();
    for ending in ["mov", "mkv"] {
        let path = dir.path().join(format!("tall.{ending}"));
        let v = settings(CineForm, (1080, 1920), BitDepth::Sixteen);
        write(&path, &v);
        comes_back(&path, &v, 0x100);
    }
    for (num, den) in [(23, 1), (24_000, 1001), (12, 1), (60, 1), (7, 2)] {
        let path = dir.path().join(format!("{num}-{den}.mp4"));
        let mut v = settings(Mpeg2, (360, 240), BitDepth::Eight);
        (v.fps_num, v.fps_den) = (num, den);
        write(&path, &v);
        comes_back(&path, &v, 0x500);
    }
    let small = settings(DnxhrHq, (200, 100), BitDepth::Eight);
    let path = dir.path().join("small.mov");
    let refused = Encoder::open(&path, Some(&small), None, &Metadata::new());
    let why = refused.err().unwrap().to_string();
    assert!(why.contains("DNxHR starts at 256 × 120"), "{why}");
}

#[test]
fn mpeg_2_holds_the_bitrate_it_is_given() {
    let dir = tempfile::tempdir().unwrap();
    let (w, h) = (1280u32, 720u32);
    let mut noise = 7u32;
    let frame: Vec<u8> = std::iter::repeat_with(|| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (noise >> 26) as u8 + 90
    })
    .take((w * h * 4) as usize)
    .collect();
    for (rate, cbr) in [
        (4_000_000, false),
        (24_000_000, false),
        (24_000_000, true),
        (150_000_000, false),
    ] {
        let path = dir.path().join(format!("{rate}-{cbr}.mp4"));
        let mut v = settings(Mpeg2, (w, h), BitDepth::Eight);
        (v.bit_rate, v.max_rate, v.cbr) = (Some(rate), Some(rate * 3 / 2), cbr);
        let mut enc = Encoder::open(&path, Some(&v), None, &Metadata::new()).unwrap();
        for n in 0..60 {
            let mut moved = frame.clone();
            moved.rotate_left(n * 400);
            enc.write_rgba(&moved).unwrap();
        }
        enc.finish().unwrap();
        let bits = std::fs::metadata(&path).unwrap().len() as f64 * 8.0 / 2.0;
        assert!(bits < rate as f64 * 1.6, "{rate} {cbr}: {bits}");
    }
}

#[test]
fn mp3_and_flac_keep_every_sample_and_the_tags() {
    let dir = tempfile::tempdir().unwrap();
    for (codec, ending, name, near) in [
        (AudioCodec::Mp3, "mp3", "mp3", 0.02),
        (AudioCodec::FlacS16, "flac", "flac", 1.0 / 32_000.0),
        (AudioCodec::FlacS24, "flac", "flac", 1.0 / 8_000_000.0),
    ] {
        for rate in [44_100u32, 48_000, 96_000] {
            if codec == AudioCodec::Mp3 && rate == 96_000 {
                continue;
            }
            for channels in [1u16, 2] {
                let what = format!("{codec:?}-{rate}-{channels}.{ending}");
                let path = dir.path().join(&what);
                let track = AudioSettings {
                    rate,
                    bit_rate: 640_000,
                    codec,
                    channels,
                };
                let wide = usize::from(channels);
                let wave =
                    |n: usize| (n as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
                let length = rate as usize + 777;
                let sent: Vec<f32> = (0..length * wide).map(|n| wave(n / wide) * 0.5).collect();
                let mut tags = Metadata::new();
                tags.set(Metadata::TITLE, "luminal");
                let mut enc = Encoder::open(&path, None, Some(&track), &tags).unwrap();
                enc.write_audio(&sent).unwrap();
                enc.finish().unwrap();
                let read = crate::probe::probe(&path).unwrap().audio.unwrap();
                assert_eq!((&*read.codec, read.channels), (name, i32::from(channels)));
                let heard = crate::audio::decode_all(&path, rate).unwrap();
                assert_eq!(heard.frames(), length, "{what}");
                let middle = length / 2;
                let level = if channels == 1 {
                    0.5 / std::f32::consts::SQRT_2
                } else {
                    0.5
                };
                for n in middle..middle + 200 {
                    let (got, want) = (heard.samples[n * 2], wave(n) * level);
                    assert!(
                        (got - want).abs() <= near,
                        "{what} at {n}: {got} for {want}"
                    );
                }
                let input = crate::probe::open_input(&(&path).into()).unwrap();
                let tags = input.metadata().unwrap();
                let title = tags.get(c"title", None, 0).unwrap();
                assert_eq!(title.value().to_str().unwrap(), "luminal", "{what}");
            }
        }
    }
}

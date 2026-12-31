//! Stand-ins: a copy of a footage file made to be sent to someone in a
//! shared project who has not got the file.
//!
//! # In plain terms
//!
//! A stand-in is the whole clip at the original's own size, rate and frame
//! count, with its sound, every audio stream of it, squeezed hard. A machine that lacks the original
//! reads the stand-in as if it were the file, so every layer sits where it
//! does for the person who has the original, and only the picture is
//! softer. That is the difference from a proxy, which is smaller in pixels
//! and needs its original beside it.
//!
//! The person making one can make it smaller still ([`Smaller`]). A half or
//! quarter size one carries its original's size, which `lumit-media` reads
//! it at, and one with fewer pictures shows each for two or four frames, so
//! it still has every frame. Either way it keeps the original's shape.
//!
//! The other thing made here is the stand-in an export wants: the same
//! whole-length file, with the frames the export reads kept at a quality
//! fit to deliver from and every other frame black, which costs next to
//! nothing to send. [`ranges`] says which frames those are.
//!
//! Runs on whichever thread asks, never the UI thread: a transcode is as
//! long as the clip.

use crate::made_ahead::made_ahead;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use lumit_media::audio::SoundReader;
use lumit_media::audio::SoundSource;
use lumit_media::encode::audio_codec::AudioCodec;
use lumit_media::encode::{
    AudioSettings, ColourTags, Encoder, Metadata, VideoCodec, VideoSettings,
};
use lumit_media::probe::STAND_IN_TAG;
use lumit_media::sequence::MediaSource;

/// How many bits a second a stand-in spends on each pixel of a frame, and
/// the least and most it comes to. Enough to cut by and no more.
const STAND_IN_BITS: f64 = 0.025;
const STAND_IN_RATE: (f64, f64) = (400e3, 8e6);

/// The same for the frames an export reads: about three times what Lumit's
/// own exports spend, so a delivery made from them loses nothing to see.
const PART_BITS: f64 = 0.35;
const PART_RATE: (f64, f64) = (4e6, 200e6);

const SMALLEST_RATE: f64 = 64e3;

/// How much smaller than its original a stand-in is made: its size divided
/// by `size` each way, and a new picture every `every` frames. Each is 1, 2
/// or 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Smaller {
    pub size: u32,
    pub every: u32,
}

impl Smaller {
    pub const NOT: Smaller = Smaller { size: 1, every: 1 };

    /// Held to 1, 2 or 4 each, as anything else would be.
    #[must_use]
    pub fn new(size: u32, every: u32) -> Smaller {
        let step = |n: u32| match n {
            0 | 1 => 1,
            2 | 3 => 2,
            _ => 4,
        };
        Smaller {
            size: step(size),
            every: step(every),
        }
    }
}

const SOUND_RATE: u32 = 48_000;
const STAND_IN_SOUND: i64 = 128_000;
const PART_SOUND: i64 = 320_000;

const TAIL_FRAMES: usize = SOUND_RATE as usize;

/// How many frames either side of one an export reads are kept with it, for
/// whatever reads a neighbour the plan did not name, and how small a gap
/// between two kept runs is closed up rather than cut.
const MARGIN: usize = 8;
const CLOSE_UP: usize = 90;

/// The frames to keep for an export that reads `frames` of a clip `total`
/// long: runs of them, first frame and one past the last, in order, each
/// with [`MARGIN`] round it and none closer together than [`CLOSE_UP`].
#[must_use]
pub fn ranges(frames: &BTreeSet<usize>, total: usize) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &frame in frames {
        if frame >= total {
            continue;
        }
        let (from, to) = (
            frame.saturating_sub(MARGIN),
            (frame + MARGIN + 1).min(total),
        );
        match runs.last_mut() {
            Some(last) if from <= last.1 + CLOSE_UP => last.1 = last.1.max(to),
            _ => runs.push((from, to)),
        }
    }
    runs
}

pub(crate) fn is_see_through(source: &MediaSource) -> bool {
    lumit_media::probe::facts(source).is_ok_and(|file| file.has_alpha)
}

#[must_use]
pub fn extension(source: &Path) -> &'static str {
    if is_see_through(&MediaSource::file(source)) {
        VideoCodec::Vp9.extension()
    } else {
        VideoCodec::H264.extension()
    }
}

/// Make a stand-in for `source` at `dest`. With `parts`, the frames in those
/// runs are kept at delivery quality and the rest are black, and `smaller`
/// is not looked at. Without, every frame is kept, small, and `smaller`
/// says how small.
///
/// Every frame is written, in order, so the file has exactly as many as the
/// original, at its size and its rate. `progress` is called after each, and
/// `cancel` checked before each. A cancelled run answers `Ok` with the file
/// part-written, which the caller throws away.
pub fn transcode(
    source: &Path,
    dest: &Path,
    parts: Option<&[(usize, usize)]>,
    smaller: Smaller,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(usize, usize),
) -> Result<(), String> {
    let probe = crate::media_index::probe(source).map_err(|e| e.to_string())?;
    let video = probe
        .video
        .as_ref()
        .ok_or_else(|| "a stand-in needs a picture to stand in for".to_string())?;
    let fps = video.fps();
    let index = crate::media_index::load_or_build_index(source).map_err(|e| e.to_string())?;
    let total = index.frame_count();
    if total == 0 {
        return Err("the source decodes no frames".into());
    }
    let mut decoder = lumit_media::decode::VideoDecoder::open(source, index.clone())
        .map_err(|e| e.to_string())?;
    let smaller = if parts.is_some() {
        Smaller::NOT
    } else {
        smaller
    };
    let see_through = is_see_through(&MediaSource::file(source));
    let odd = !see_through && (video.width | video.height) & 1 == 1;
    // The size a smaller one is made at, even each way as H.264 wants.
    let across = (smaller.size > 1)
        .then(|| (video.width / smaller.size + 1).max(2) & !1)
        .filter(|w| *w < video.width)
        .or_else(|| (odd && video.width > 2).then(|| (video.width - 1) & !1));
    // The first frame says what size the frames arrive in, which is the size
    // the file is opened at.
    let first = decoder
        .frame_rgba(0, across)
        .map_err(|e| e.to_string())?
        .narrowed();
    let (width, height) = (first.width, first.height);
    let pictures = fps.max(1.0) / f64::from(smaller.every);
    let pixels = f64::from(width) * f64::from(height) * pictures;
    let (bits, (least, most)) = match parts {
        Some(_) => (PART_BITS, PART_RATE),
        None => (STAND_IN_BITS, STAND_IN_RATE),
    };
    // The floor comes down with the size and the pictures kept, or a small
    // one of an ordinary clip would spend what a full one does.
    let fewer = f64::from(smaller.size * smaller.size * smaller.every);
    let least = (least / fewer).max(SMALLEST_RATE.min(least));
    let rate = (pixels * bits).clamp(least, most) as i64;
    let (fps_num, fps_den) = crate::export::fps_rational(fps);
    let settings = VideoSettings {
        codec: if see_through {
            VideoCodec::Vp9
        } else {
            VideoCodec::H264
        },
        width,
        height,
        fps_num,
        fps_den,
        bit_rate: Some(rate),
        max_rate: Some(rate.saturating_mul(2)),
        cbr: false,
        colour: ColourTags::default(),
        depth: lumit_media::encode::BitDepth::Eight,
    };
    let sound = probe.audio.as_ref().and_then(|_| {
        let mut sound = SoundReader::open(&SoundSource::file(source), SOUND_RATE).ok()?;
        sound.read(0, 1, true).ok()?;
        Some((sound, 0))
    });
    let sound_settings = sound.as_ref().map(|_| AudioSettings {
        rate: SOUND_RATE,
        bit_rate: if parts.is_some() {
            PART_SOUND
        } else {
            STAND_IN_SOUND
        },
        codec: if see_through {
            AudioCodec::Opus
        } else {
            AudioCodec::Aac
        },
        channels: 2,
    });
    // Every audio stream, each read as the frames go by. A layer set to the
    // microphone of a recording has to find it in the stand-in, in the place
    // it has in the file.
    let streams = match sound {
        Some(_) => probe.audio_streams().count() as u32,
        None => 0,
    };
    let more_sound = (1..streams).map_while(|place| {
        let stream = SoundSource::streams_of(source, &[place]);
        Some((SoundReader::open(&stream, SOUND_RATE).ok()?, 0))
    });
    let mut sounds: Vec<(SoundReader, u64)> = sound.into_iter().chain(more_sound).collect();
    // A smaller one says what size it stands in for, which is the size it
    // is read at.
    let mut said = Metadata::new();
    if across.is_some() {
        let original = format!("{STAND_IN_TAG} {}x{}", video.width, video.height);
        said.set(Metadata::COMMENT, &original);
    }
    let mut encoder = Encoder::open_with_sound(
        dest,
        Some(&settings),
        sound_settings.as_ref(),
        sounds.len().saturating_sub(1),
        &said,
    )
    .map_err(|e| e.to_string())?;

    let kept = |frame: usize| match parts {
        Some(runs) => runs.iter().any(|(from, to)| (*from..*to).contains(&frame)),
        None => true,
    };
    let held_over = |frame: usize| !frame.is_multiple_of(smaller.every as usize);
    let empty = [0, 0, 0, if see_through { 0 } else { 255 }];
    let black: Vec<u8> = empty.repeat(first.rgba.len() / 4);
    let mut held = first.rgba;
    let read = |n: usize| {
        if n == 0 || !kept(n) || held_over(n) {
            return None;
        }
        // A frame that will not decode in passing is asked for once
        // more from a decoder opened afresh. One that still will not,
        // as the tail of a recording cut short does not, is the frame
        // before it again: the file has to have every frame, and a
        // held one is the least wrong thing to put there.
        let again = || {
            let mut fresh = lumit_media::decode::VideoDecoder::open(source, index.clone()).ok()?;
            let frame = fresh.frame_rgba(n, across).ok()?;
            Some((fresh, frame))
        };
        let frame = match decoder.frame_rgba(n, across) {
            Ok(frame) => frame,
            Err(_) => {
                let (fresh, frame) = again()?;
                decoder = fresh;
                frame
            }
        };
        Some(frame.narrowed().rgba)
    };
    let whole = made_ahead(total, read, |frames| -> Result<bool, String> {
        for (n, fresh) in frames.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(false);
            }
            if !kept(n) {
                encoder.write_rgba(&black).map_err(|e| e.to_string())?;
            } else {
                held = fresh.unwrap_or(held);
                if held.len() != black.len() {
                    return Err(format!("stand-in frame {n} changed size"));
                }
                encoder.write_rgba(&held).map_err(|e| e.to_string())?;
            }
            let upto = (((n + 1) as f64 / fps.max(1.0)) * f64::from(SOUND_RATE)).round() as u64;
            for (place, (reader, at)) in sounds.iter_mut().enumerate() {
                let frames = usize::try_from(upto.saturating_sub(*at)).unwrap_or(0);
                // A stream that stops decoding is silence from there on, as a
                // stream that ends early is.
                let read = match reader.read(*at, frames, true) {
                    Ok((read, _)) => read,
                    Err(_) => vec![0.0; frames * 2],
                };
                *at = upto;
                if !read.is_empty() {
                    encoder
                        .write_audio_stream(place, &read)
                        .map_err(|e| e.to_string())?;
                }
            }
            progress(n + 1, total);
        }
        Ok(true)
    })?;
    if !whole {
        return Ok(());
    }
    for (place, (reader, at)) in sounds.iter_mut().enumerate() {
        while let Ok((read, _)) = reader.read(*at, TAIL_FRAMES, true) {
            if read.is_empty() {
                break;
            }
            *at += (read.len() / 2) as u64;
            encoder
                .write_audio_stream(place, &read)
                .map_err(|e| e.to_string())?;
        }
    }
    encoder.finish().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn frames_read_become_runs_with_room_round_them() {
        let frames: BTreeSet<usize> = [10, 11, 12, 100, 300, 900, 5000].into_iter().collect();
        assert_eq!(ranges(&frames, 1000), [(2, 109), (292, 309), (892, 909)]);
        assert!(ranges(&BTreeSet::new(), 1000).is_empty());
    }

    #[test]
    fn a_stand_in_matches_its_original_frame_for_frame() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.mp4");
        let settings = VideoSettings {
            codec: VideoCodec::H264,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let mut enc = Encoder::open(&source, Some(&settings), None, &Metadata::new()).unwrap();
        for n in 0..40u8 {
            let mut rgba = vec![0u8; 320 * 240 * 4];
            for px in rgba.chunks_exact_mut(4) {
                px[0] = 120 + n;
                px[1] = 160;
                px[2] = 200;
                px[3] = 255;
            }
            enc.write_rgba(&rgba).unwrap();
        }
        enc.finish().unwrap();
        let frames = |path: &Path| {
            crate::media_index::load_or_build_index(path)
                .unwrap()
                .frame_count()
        };

        let whole = dir.path().join("standin.mp4");
        transcode(
            &source,
            &whole,
            None,
            Smaller::NOT,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        let video = lumit_media::probe::probe(&whole).unwrap().video.unwrap();
        assert_eq!((video.width, video.height), (320, 240));
        assert_eq!(frames(&whole), frames(&source));

        let parts = dir.path().join("parts.mp4");
        let kept = [(20usize, 30usize)];
        transcode(
            &source,
            &parts,
            Some(&kept),
            Smaller::NOT,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        assert_eq!(frames(&parts), frames(&source));
        let index = crate::media_index::load_or_build_index(&parts).unwrap();
        let mut decoder = lumit_media::decode::VideoDecoder::open(&parts, index).unwrap();
        let red = |n: usize, decoder: &mut lumit_media::decode::VideoDecoder| {
            decoder.frame_rgba(n, None).unwrap().rgba[0]
        };
        assert!(
            red(5, &mut decoder) < 30,
            "a frame nobody asked for is black"
        );
        assert!(red(25, &mut decoder) > 100, "a frame asked for is kept");

        let small = dir.path().join("standin-2-2.mp4");
        let half = Smaller::new(2, 2);
        transcode(
            &source,
            &small,
            None,
            half,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        let video = lumit_media::probe::probe(&small).unwrap().video.unwrap();
        assert_eq!((video.width, video.height), (320, 240));
        assert_eq!(frames(&small), frames(&source));
        let index = crate::media_index::load_or_build_index(&small).unwrap();
        let mut decoder = lumit_media::decode::VideoDecoder::open(&small, index).unwrap();
        let frame = decoder.frame_rgba(7, None).unwrap();
        assert_eq!((frame.width, frame.height), (320, 240));

        let forged = dir.path().join("forged.mp4");
        let mut said = Metadata::new();
        said.set(Metadata::COMMENT, &format!("{STAND_IN_TAG} 16000x12000"));
        let mut enc = Encoder::open(&forged, Some(&settings), None, &said).unwrap();
        enc.write_rgba(&[0u8; 320 * 240 * 4]).unwrap();
        enc.finish().unwrap();
        let video = lumit_media::probe::probe(&forged).unwrap().video.unwrap();
        assert_eq!((video.width, video.height), (320, 240));
    }

    #[test]
    fn a_copy_reads_at_its_originals_size_whatever_that_is() {
        for (width, height) in [(321, 241), (498, 280)] {
            copies_of(width, height);
        }
    }

    fn copies_of(width: u32, height: u32) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("shot.mov");
        let settings = VideoSettings {
            codec: VideoCodec::ProRes422,
            width,
            height,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let mut enc = Encoder::open(&source, Some(&settings), None, &Metadata::new()).unwrap();
        for _ in 0..20 {
            enc.write_rgba(&[90u8, 160, 200, 255].repeat((width * height) as usize))
                .unwrap();
        }
        enc.finish().unwrap();
        for (name, smaller) in [
            ("whole", Smaller::NOT),
            ("half", Smaller::new(2, 1)),
            ("quarter", Smaller::new(4, 1)),
        ] {
            let made = dir.path().join(name).with_extension(extension(&source));
            let go = AtomicBool::new(false);
            transcode(&source, &made, None, smaller, &go, &mut |_, _| {}).unwrap();
            let video = lumit_media::probe::probe(&made).unwrap().video.unwrap();
            assert_eq!((video.width, video.height), (width, height), "{name}");
        }
    }

    #[test]
    fn a_see_through_clip_stays_see_through_in_its_copies() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("overlay.mov");
        let settings = VideoSettings {
            codec: VideoCodec::QtAnimation,
            width: 320,
            height: 240,
            fps_num: 30,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let mut enc = Encoder::open(&source, Some(&settings), None, &Metadata::new()).unwrap();
        let clear = [[200, 40, 40, 255], [0; 4]]
            .map(|px| px.repeat(160))
            .concat();
        for _ in 0..20 {
            enc.write_rgba(&clear.repeat(240)).unwrap();
        }
        enc.finish().unwrap();

        let go = AtomicBool::new(false);
        let copy = |name: &str, parts: Option<&[(usize, usize)]>, smaller| {
            let made = dir.path().join(name).with_extension(extension(&source));
            transcode(&source, &made, parts, smaller, &go, &mut |_, _| {}).unwrap();
            made
        };
        let proxy = dir.path().join("proxy.mov");
        crate::proxy::transcode(&source, &proxy, &go, &mut |_, _| {}).unwrap();
        for (path, kept) in [
            (copy("whole", None, Smaller::NOT), 0..20),
            (copy("smaller", None, Smaller::new(2, 2)), 0..20),
            (copy("parts", Some(&[(8, 12)]), Smaller::NOT), 8..12),
            (proxy, 0..20),
        ] {
            let index = crate::media_index::load_or_build_index(&path).unwrap();
            assert_eq!(index.frame_count(), 20, "{path:?}");
            let mut decoder = lumit_media::decode::VideoDecoder::open(&path, index).unwrap();
            for n in [3, 10] {
                let frame = decoder.frame_rgba(n, None).unwrap().narrowed();
                let row = (frame.height / 2 * frame.width) as usize;
                let alpha =
                    |across: usize| frame.rgba[(row + frame.width as usize * across / 8) * 4 + 3];
                assert_eq!(alpha(2) > 250, kept.contains(&n), "{path:?} {n}");
                assert!(alpha(6) < 5, "{path:?} {n}");
            }
        }
    }

    #[test]
    fn a_stand_ins_sound_is_the_one_written_whole() {
        let dir = tempfile::tempdir().unwrap();
        let video = |codec| VideoSettings {
            codec,
            width: 320,
            height: 240,
            fps_num: 10,
            fps_den: 1,
            bit_rate: None,
            max_rate: None,
            cbr: false,
            colour: ColourTags::default(),
            depth: lumit_media::encode::BitDepth::Eight,
        };
        let audio = |rate, codec| AudioSettings {
            rate,
            bit_rate: STAND_IN_SOUND,
            codec,
            channels: 2,
        };
        let clip = |name: &str, video: VideoSettings, audio: AudioSettings, sound: &[f32]| {
            let path = dir.path().join(name);
            let mut enc =
                Encoder::open(&path, Some(&video), Some(&audio), &Metadata::new()).unwrap();
            for _ in 0..4 {
                enc.write_rgba(&[90u8, 160, 200, 255].repeat(320 * 240))
                    .unwrap();
            }
            enc.write_audio(sound).unwrap();
            enc.finish().unwrap();
            path
        };
        let mut state = 1u32;
        let noise: Vec<f32> = (0..2 * 57_331)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                state as f32 / u32::MAX as f32 - 0.5
            })
            .collect();
        let source = clip(
            "shot.mov",
            video(VideoCodec::ProRes422),
            audio(44_100, AudioCodec::PcmS16),
            &noise,
        );
        let whole = lumit_media::audio::decode_all(&source, SOUND_RATE).unwrap();
        let written_whole = clip(
            "whole.mp4",
            video(VideoCodec::H264),
            audio(SOUND_RATE, AudioCodec::Aac),
            &whole.samples,
        );
        let made = dir.path().join("stand-in.mp4");
        let go = AtomicBool::new(false);
        transcode(&source, &made, None, Smaller::NOT, &go, &mut |_, _| {}).unwrap();

        let heard = |path: &Path| {
            lumit_media::audio::AudioReader::open(path, SOUND_RATE)
                .unwrap()
                .read(0, whole.frames() * 2, true)
                .unwrap()
                .0
        };
        let sound = heard(&made);
        assert!(sound.len() * 10 > whole.samples.len() * 9);
        assert!(sound == heard(&written_whole));
    }

    #[test]
    fn a_stand_in_keeps_each_audio_stream_in_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let Some(source) = lumit_media::index::tests_support::two_audio_streams(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let made = dir.path().join("stand-in.mp4");
        transcode(
            &source,
            &made,
            None,
            Smaller::NOT,
            &AtomicBool::new(false),
            &mut |_, _| {},
        )
        .unwrap();
        let probe = lumit_media::probe::probe(&made).unwrap();
        assert_eq!(probe.audio_streams().count(), 2);

        let pitch = |place: u32| {
            let stream = SoundSource::streams_of(&made, &[place]);
            let sound = lumit_media::audio::decode_sound(&stream, SOUND_RATE).unwrap();
            // A second from the middle, clear of the encoder's lead-in.
            let left: Vec<f32> = sound.samples[SOUND_RATE as usize * 2..SOUND_RATE as usize * 4]
                .iter()
                .step_by(2)
                .copied()
                .collect();
            left.windows(2)
                .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
                .count() as f64
        };
        assert!((pitch(0) - 220.0).abs() < 4.0, "the first is the low tone");
        assert!(
            (pitch(1) - 1760.0).abs() < 8.0,
            "the second is the high one"
        );
    }
}

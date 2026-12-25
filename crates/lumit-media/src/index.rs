#[cfg(not(target_arch = "wasm32"))]
mod mov;

use crate::sequence::MediaSource;
use crate::{Fingerprint, MediaError};
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;
use std::path::{Path, PathBuf};

const COARSE_TICKS: i64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct IndexEntry {
    pub pts: i64,
    pub keyframe: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FrameIndex {
    /// Stream timebase: pts × (num/den) = seconds.
    pub timebase_num: i32,
    pub timebase_den: i32,
    /// Sorted by pts (B-frames arrive reordered; we sort once at build).
    pub entries: std::sync::Arc<[IndexEntry]>,
    pub vfr: bool,
    pub median_delta: i64,
    pub fingerprint: Fingerprint,
    /// How the source this index was asked for reads its frames. Not part of
    /// the sidecar, which is the file's own and shared by every reading of it.
    #[serde(skip)]
    pub interpret: crate::interpret::Interpretation,
}

impl FrameIndex {
    /// How many frames the source plays, as it is interpreted. The file's own
    /// count is `entries.len()`, and the rest of this type speaks in those.
    pub fn frame_count(&self) -> usize {
        self.interpret.frame_count(self.entries.len())
    }

    pub fn pts_of_frame(&self, n: usize) -> Option<i64> {
        self.entries.get(n).map(|e| e.pts)
    }

    /// Frame number of the nearest keyframe at or before frame `n`.
    ///
    /// Returns 0 if the index has no entries at all (e.g. a video stream was
    /// declared in the container but no readable packets were found for it —
    /// a truncated-file scenario). 0 is not a valid frame number in that
    /// case either, but it is a well-defined, non-panicking answer; callers
    /// that care should check `frame_count() == 0` first.
    pub fn nearest_keyframe_at_or_before(&self, n: usize) -> usize {
        if self.entries.is_empty() {
            return 0;
        }
        let n = n.min(self.entries.len() - 1);
        (0..=n)
            .rev()
            .find(|&i| self.entries[i].keyframe)
            .unwrap_or(0)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn first_keyframe(&self) -> Option<usize> {
        self.entries.iter().position(|e| e.keyframe)
    }

    pub fn fps_estimate(&self) -> f64 {
        if self.median_delta <= 0 || self.timebase_num <= 0 {
            return 0.0;
        }
        f64::from(self.timebase_den) / (f64::from(self.timebase_num) * self.median_delta as f64)
    }

    pub fn cache_path(dir: &Path, fp: &Fingerprint) -> PathBuf {
        // The number is the table's meaning, not its layout: 4 is the first
        // that measures a rate the file leaves out. An older sidecar is simply
        // never read again.
        dir.join(format!("{}.4.kidx", fp.cache_key()))
    }

    pub fn save_to(&self, dir: &Path) -> Result<PathBuf, MediaError> {
        std::fs::create_dir_all(dir)?;
        let path = Self::cache_path(dir, &self.fingerprint);
        let bytes = bincode::serialize(self).map_err(|e| MediaError::IndexCache(e.to_string()))?;
        std::fs::write(&path, bytes)?;
        Ok(path)
    }

    pub fn load_cached(dir: &Path, fp: &Fingerprint) -> Option<Self> {
        let bytes = std::fs::read(Self::cache_path(dir, fp)).ok()?;
        let index: Self = bincode::deserialize(&bytes).ok()?;
        (index.fingerprint == *fp).then_some(index)
    }
}

/// Read `path`'s frame index from the sidecar cache when one is there for the
/// file's *current* content, else build it — a full packet scan — and write the
/// sidecar back so the next session starts warm.
///
/// This is the only way anything in the engine should obtain a frame index for
/// a file it is about to decode: a scan costs seconds on a long clip, and the
/// answer depends on nothing but the file's bytes.
///
/// `cache_dir` is where the sidecars live — `lumit_project::media_index_dir()`
/// in the running application, a temporary directory in tests. `None` means no
/// cache at all, and every call scans.
///
/// Three ways the cache declines to answer, none of them an error:
/// the file's content changed (its fingerprint no longer matches, so
/// [`FrameIndex::load_cached`] refuses the stale index and this rebuilds and
/// rewrites), the sidecar is unreadable or corrupt (same treatment — build), or
/// the cache directory cannot be written after a build (the index is still
/// returned; only the next session pays for it again).
pub fn load_or_build_index(
    src: impl Into<MediaSource>,
    cache_dir: Option<&Path>,
) -> Result<FrameIndex, MediaError> {
    load_or_build_index_until(src, cache_dir, || false)
}

pub fn load_or_build_index_until(
    src: impl Into<MediaSource>,
    cache_dir: Option<&Path>,
    stopped: impl Fn() -> bool,
) -> Result<FrameIndex, MediaError> {
    load_or_build_with(&src.into(), cache_dir, |src| {
        build_frame_index_until(src, &stopped)
    })
}

/// [`load_or_build_index`] with the build step injected, which is what lets the
/// cache decision — hit, stale, corrupt, absent — be tested without a media
/// file and without ffmpeg: the fake builder counts the scans that were avoided.
pub(crate) fn load_or_build_with(
    src: &MediaSource,
    cache_dir: Option<&Path>,
    build: impl FnOnce(&MediaSource) -> Result<FrameIndex, MediaError>,
) -> Result<FrameIndex, MediaError> {
    // An image sequence is never cached, and never needs to be: its index is
    // two packet reads and some arithmetic (see [`build_frame_index`]), while
    // the sidecar is named after one file's fingerprint and could not tell a
    // run of 300 frames from the same run with 400 in it.
    let cache_dir = cache_dir.filter(|_| src.sequence_fps.is_none());
    if let (Some(dir), Ok(fp)) = (cache_dir, Fingerprint::of(src.on_disk())) {
        if let Some(mut index) = FrameIndex::load_cached(dir, &fp) {
            index.interpret = src.interpret;
            return Ok(index);
        }
    }
    let mut index = build(src)?;
    index.interpret = src.interpret;
    if let Some(dir) = cache_dir {
        let _ = index.save_to(dir);
    }
    Ok(index)
}

/// Index the primary video stream from its container table when available,
/// otherwise by scanning packets without decoding. Seconds for an hour of 4K — run on a background thread. Prefer
/// [`load_or_build_index`], which pays this cost once per file rather than once
/// per session.
pub fn build_frame_index(src: impl Into<MediaSource>) -> Result<FrameIndex, MediaError> {
    build_frame_index_until(&src.into(), &|| false)
}

fn build_frame_index_until(
    src: &MediaSource,
    stopped: &impl Fn() -> bool,
) -> Result<FrameIndex, MediaError> {
    if stopped() {
        return Err(MediaError::Interrupted);
    }
    let fingerprint = Fingerprint::of(src.on_disk())?;
    // An Illustrator document or a Photoshop layer is one picture its own reader
    // reads, so its index is written out: one frame, on the clock ffmpeg gives a still.
    let layer = src.source_layer.is_some() && crate::psd::is_psd(src.on_disk());
    if crate::ai::is_ai(src.on_disk()) || layer {
        if layer {
            crate::psd::open(src.on_disk())?;
        } else {
            crate::ai::open(src.on_disk())?;
        }
        return Ok(FrameIndex {
            timebase_num: 1,
            timebase_den: 25,
            entries: std::sync::Arc::from([IndexEntry {
                pts: 0,
                keyframe: true,
            }]),
            vfr: false,
            median_delta: 0,
            fingerprint,
            interpret: src.interpret,
        });
    }
    scan(src, fingerprint, stopped)
}

/// A still the page reads itself is one frame, as an Illustrator document is.
/// Nothing else opens without FFmpeg.
#[cfg(target_arch = "wasm32")]
fn scan(
    src: &MediaSource,
    fingerprint: Fingerprint,
    _stopped: &impl Fn() -> bool,
) -> Result<FrameIndex, MediaError> {
    if let Some(mut index) = crate::web::index(src.on_disk()) {
        index.interpret = src.interpret;
        return Ok(index);
    }
    if !crate::web::reads_still(src.on_disk()) {
        return Err(crate::no_ffmpeg());
    }
    Ok(FrameIndex {
        timebase_num: 1,
        timebase_den: 25,
        entries: std::sync::Arc::from([IndexEntry {
            pts: 0,
            keyframe: true,
        }]),
        vfr: false,
        median_delta: 0,
        fingerprint,
        interpret: src.interpret,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn scan(
    src: &MediaSource,
    fingerprint: Fingerprint,
    stopped: &impl Fn() -> bool,
) -> Result<FrameIndex, MediaError> {
    let mut input = crate::probe::open_input(src)?;

    let (stream_index, timebase, rate) = crate::undated::picture(&input)
        .and_then(|at| input.streams().get(at))
        .map(|s| (s.index, s.time_base, crate::undated::rate(&input, s)))
        .ok_or(MediaError::NoStreams)?;

    // An image sequence needs no scan. Every file is one packet and one
    // keyframe, evenly spaced, and how many of them there are was already
    // counted off the directory — so reading the first two packets to learn
    // where the clock starts and how far it steps is enough to write the whole
    // table out. Read rather than assumed: `image2` sets the stream's timebase
    // from the frame rate we passed it, but `avformat_find_stream_info` is
    // entitled to refine both, and two file reads is a cheap way not to care.
    // The alternative is a scan that reads every file's bytes — tens of
    // gigabytes for a feature-length OpenEXR render, for a table this arithmetic
    // gives exactly.
    if let Some((run, _)) = src.run() {
        let mut first: Vec<i64> = Vec::new();
        while first.len() < 2 {
            if stopped() {
                return Err(MediaError::Interrupted);
            }
            let Some(packet) = input.read_packet()? else {
                break;
            };
            if packet.stream_index == stream_index && packet.pts != ffi::AV_NOPTS_VALUE {
                first.push(packet.pts);
            }
        }
        let start = first.first().copied().unwrap_or(0);
        let step = match (first.first(), first.get(1)) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => 1,
        };
        let entries = (0..i64::from(run.count))
            .map(|n| IndexEntry {
                pts: start + n * step,
                keyframe: true,
            })
            .collect();
        return Ok(FrameIndex {
            timebase_num: timebase.num,
            timebase_den: timebase.den,
            entries,
            vfr: false,
            median_delta: step,
            fingerprint,
            interpret: src.interpret,
        });
    }

    let mut entries = match mov::entries(&input, stream_index, src.on_disk()) {
        Some(entries) => entries,
        None => packet_entries(&mut input, stream_index, stopped)?,
    };
    if stopped() {
        return Err(MediaError::Interrupted);
    }
    entries.sort_by_key(|e| e.pts);
    entries.dedup_by_key(|e| e.pts);

    let clock = (timebase.num, timebase.den);
    let mut rate = (rate.num, rate.den);
    if rate.0 <= 0 || rate.1 <= 0 {
        let shown: Vec<i64> = entries.iter().map(|e| e.pts).collect();
        rate = crate::undated::rate_of(&shown, clock).unwrap_or(rate);
    }
    let (entries, vfr, median_delta) = evenly(entries, clock, rate);

    Ok(FrameIndex {
        timebase_num: timebase.num,
        timebase_den: timebase.den,
        entries: entries.into(),
        vfr,
        median_delta,
        fingerprint,
        interpret: src.interpret,
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn packet_entries(
    input: &mut rsmpeg::avformat::AVFormatContextInput,
    stream_index: i32,
    stopped: &impl Fn() -> bool,
) -> Result<Vec<IndexEntry>, MediaError> {
    let mut entries = Vec::new();
    while let Some(packet) = input.read_packet()? {
        if stopped() {
            return Err(MediaError::Interrupted);
        }
        if packet.stream_index != stream_index {
            continue;
        }
        // A packet the file marks to be decoded and thrown away, as one past
        // the end of an MP4's edit is, never comes back from the decoder as a
        // frame. Counting it promises a frame that asking for can only fail.
        if packet.flags & ffi::AV_PKT_FLAG_DISCARD as i32 != 0 {
            continue;
        }
        let pts = if packet.pts != ffi::AV_NOPTS_VALUE {
            packet.pts
        } else {
            packet.dts
        };
        if pts == ffi::AV_NOPTS_VALUE {
            continue;
        }
        entries.push(IndexEntry {
            pts,
            keyframe: packet.flags & ffi::AV_PKT_FLAG_KEY as i32 != 0,
        });
    }
    Ok(entries)
}

pub(crate) fn evenly(
    entries: Vec<IndexEntry>,
    timebase: (i32, i32),
    rate: (i32, i32),
) -> (Vec<IndexEntry>, bool, i64) {
    // VFR detection: > 1% of deltas deviating > 1% from the median, or one hole.
    let mut deltas: Vec<i64> = entries.windows(2).map(|w| w[1].pts - w[0].pts).collect();
    deltas.sort_unstable();
    let median_delta = deltas.get(deltas.len() / 2).copied().unwrap_or(0);
    let vfr = if median_delta > 0 && !deltas.is_empty() {
        let tolerance = (median_delta / 100).max(i64::from(median_delta > COARSE_TICKS));
        let outliers = deltas
            .iter()
            .filter(|&&d| (d - median_delta).abs() > tolerance)
            .count();
        let longest = deltas.last().map_or(0, |d| i128::from(d - median_delta));
        let hole = longest * i128::from(timebase.0) * 10 > i128::from(timebase.1);
        hole || outliers * 100 > deltas.len()
    } else {
        false
    };
    // Everything above this table treats footage as one frame every 1/fps
    // seconds, at the average rate the probe reports. A recording whose frames
    // are not evenly spaced is made to be that here, once: frame n is the
    // picture that was on screen n/fps seconds in. Read by count alone it
    // drifts against its own sound wherever the recording ran fast or slow.
    let laid = vfr.then(|| conformed(&entries, timebase, rate, median_delta));
    (laid.flatten().unwrap_or(entries), vfr, median_delta)
}

/// `entries` laid out at a constant `rate`: for each frame of that rate, the
/// entry whose picture is showing at its moment. A stretch recorded slower
/// than the rate repeats entries and one recorded faster skips some. `None`
/// when the rate or the timebase is not usable, or the answer would be
/// absurdly long, and the table is then left as it was read.
///
/// ponytail: the rate is the file's average, so a stretch recorded faster than
/// that loses frames. The upgrade is to conform to the recording's nominal
/// rate, which the probe would have to report as the item's rate as well.
fn conformed(
    entries: &[IndexEntry],
    timebase: (i32, i32),
    rate: (i32, i32),
    median_delta: i64,
) -> Option<Vec<IndexEntry>> {
    let (first, last) = (entries.first()?.pts, entries.last()?.pts);
    if rate.0 <= 0 || rate.1 <= 0 || timebase.0 <= 0 || timebase.1 <= 0 {
        return None;
    }
    let num = i128::from(rate.1) * i128::from(timebase.1);
    let den = i128::from(rate.0) * i128::from(timebase.0);
    // The last frame is on screen for a frame's length of its own.
    let span = i128::from(last) - i128::from(first) + i128::from(median_delta.max(1));
    let count = usize::try_from(((span * den + num / 2) / num).max(1)).ok()?;
    if count > entries.len().saturating_mul(16) {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    let mut at = 0;
    for n in 0..count {
        let moment = i128::from(first) + (n as i128 * num * 2 + den) / (den * 2);
        while at + 1 < entries.len() && i128::from(entries[at + 1].pts) <= moment {
            at += 1;
        }
        out.push(entries[at]);
    }
    Some(out)
}

/// Test fixtures shared by index/decode tests and downstream crates' tests
/// (enable the `test-fixtures` feature).
#[cfg(any(test, feature = "test-fixtures"))]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
pub mod tests_support {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    pub fn ffmpeg_bin() -> Option<&'static str> {
        [
            "ffmpeg",
            "/opt/homebrew/bin/ffmpeg",
            "/usr/local/bin/ffmpeg",
        ]
        .into_iter()
        .find(|candidate| {
            Command::new(candidate)
                .arg("-version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        })
    }

    /// 2 s of 60 fps test pattern, H.264, GOP 30 → 120 frames, keys at 0/30/60/90.
    pub fn fixture(dir: &Path) -> Option<PathBuf> {
        fixture_as(dir, "yuv420p")
    }

    pub fn fixture_as(dir: &Path, pix_fmt: &str) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("fixture.mp4");
        let encoder = if pix_fmt == "yuv420p10le" {
            "libx265"
        } else {
            "libx264"
        };
        let status = Command::new(bin)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=60",
                "-c:v",
                encoder,
                "-g",
                "30",
                "-pix_fmt",
                pix_fmt,
            ])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    /// A variable-frame-rate fixture: from a 60 fps source, keep only frames
    /// whose index is a multiple of 5 or of 13 and write with `-fps_mode
    /// vfr` so the container keeps the resulting irregular packet spacing
    /// (some gaps 5/60 s, some 13/60 s, some shorter where both coincide).
    /// This is the ShadowPlay/OBS-style case docs/impl/media-io.md §2 calls
    /// out: distinct pts deltas that are not all equal.
    pub fn vfr_fixture(dir: &Path) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("vfr_fixture.mp4");
        let status = Command::new(bin)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=3:size=320x240:rate=60",
                "-vf",
                "select='not(mod(n\\,5))+not(mod(n\\,13))'",
                "-fps_mode",
                "vfr",
                "-c:v",
                "libx264",
                "-g",
                "9999",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    /// A zero-byte file — the simplest malformed input a footage import can
    /// be pointed at.
    /// One second of a 440 Hz sine at half amplitude, stereo, as lossless
    /// FLAC — sound and nothing else, for the tests that need a layer whose
    /// only stream is audio (the Audio level driver's tap). Lossless so the
    /// samples that come back are the samples that went in, and the native
    /// encoder so any ffmpeg build makes it.
    pub fn tone(dir: &Path) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("tone.flac");
        let status = Command::new(bin)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1:sample_rate=48000",
                "-af",
                "volume=0.5,pan=stereo|c0=c0|c1=c0",
                "-c:a",
                "flac",
            ])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    /// A recording with two audio streams, the shape a screen capture with
    /// the game and the microphone kept apart has: four seconds of a small
    /// picture, three seconds of a 220 Hz tone on the first stream, named
    /// Game, and four of a 1760 Hz tone on the second, named Microphone and
    /// marked English. Uncompressed sound in a QuickTime file, so the samples
    /// that come back are the ones that went in and a reader can jump in it.
    pub fn two_audio_streams(dir: &Path) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("two_streams.mov");
        let status = Command::new(bin)
            .args(["-v", "error", "-y"])
            .args(["-f", "lavfi", "-i"])
            .arg("color=c=blue:size=64x64:rate=10:duration=4")
            .args(["-f", "lavfi", "-i"])
            .arg("sine=frequency=220:sample_rate=48000:duration=3")
            .args(["-f", "lavfi", "-i"])
            .arg("sine=frequency=1760:sample_rate=48000:duration=4")
            .args(["-map", "0:v", "-map", "1:a", "-map", "2:a"])
            .args([
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "pcm_s16le",
            ])
            .args(["-metadata:s:a:0", "title=Game"])
            .args(["-metadata:s:a:1", "title=Microphone"])
            .args(["-metadata:s:a:1", "language=eng"])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    /// An audio file with embedded cover art: one second of tone in a FLAC,
    /// plus a single still image written as an attached-picture stream — the
    /// shape of a music file with album artwork (native flac + png encoders,
    /// so any ffmpeg build makes it).
    pub fn audio_with_cover(dir: &Path) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("cover.flac");
        let status = Command::new(bin)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-f",
                "lavfi",
                "-i",
                "color=c=red:size=64x64:duration=1",
                "-map",
                "0:a",
                "-map",
                "1:v",
                "-frames:v",
                "1",
                "-c:a",
                "flac",
                "-c:v",
                "png",
                "-disposition:v",
                "attached_pic",
            ])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    /// One 4×4 OpenEXR frame carrying about four times white — a value no
    /// eight-bit buffer can hold, which is the whole point of it.
    ///
    /// The mixer's own gain is capped at two, so it runs twice. What lands in
    /// the file is 3.984619 rather than a round 4.0 because lavfi's white is
    /// 254/255 before the gain; it is the same number every run, which is what
    /// a fixture needs to be.
    pub fn exr_fixture(dir: &Path) -> Option<PathBuf> {
        let bin = ffmpeg_bin()?;
        let out = dir.join("hdr.exr");
        let status = Command::new(bin)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=white:s=4x4",
                "-vf",
                "format=gbrapf32le,colorchannelmixer=rr=2:gg=2:bb=2,\
                 colorchannelmixer=rr=2:gg=2:bb=2",
                "-frames:v",
                "1",
                "-c:v",
                "exr",
                "-format",
                "float",
            ])
            .arg(&out)
            .status()
            .ok()?;
        status.success().then_some(out)
    }

    pub const EXR_FIXTURE_VALUE: f32 = 3.984_619;

    /// A 4×4 OpenEXR holding more than a picture: `R`, `G`, `B`, `A`, a `Z`
    /// depth channel counting well past what half floats can hold, and an
    /// `N.X` normal — the shape a render actually leaves behind, and the one
    /// ffmpeg cannot describe.
    ///
    /// Written with the exr crate rather than the ffmpeg CLI because the CLI's
    /// encoder writes RGB and nothing else, so there would be no extra channel
    /// to go looking for.
    ///
    /// `Z` is `100 · (i + 1)`, which reaches 1600 at the last pixel: every
    /// value is exact in a float and the later ones are not exact in a half,
    /// which is what makes it worth asserting on.
    pub fn multichannel_exr(dir: &Path) -> PathBuf {
        use exr::prelude::*;

        let out = dir.join("aov.exr");
        let px = 16usize;
        let channel =
            |name: &str, values: Vec<f32>| AnyChannel::new(name, FlatSamples::F32(values));
        let layer = Layer::new(
            (4, 4),
            LayerAttributes::named("main"),
            Encoding::FAST_LOSSLESS,
            AnyChannels::sort(
                vec![
                    channel("A", vec![1.0; px]),
                    channel("B", vec![0.25; px]),
                    channel("G", vec![0.5; px]),
                    channel("N.X", vec![-1.0; px]),
                    channel("R", vec![0.75; px]),
                    channel(
                        "Z",
                        (0..px)
                            .map(|i| 100.0 * (i as f32 + 1.0))
                            .collect::<Vec<_>>(),
                    ),
                ]
                .into_iter()
                .collect(),
            ),
        );
        Image::from_layer(layer)
            .write()
            .to_file(&out)
            .expect("write the multi-channel EXR fixture");
        out
    }

    pub fn multichannel_depth_at(i: usize) -> f32 {
        100.0 * (i as f32 + 1.0)
    }

    pub fn zero_byte_file(dir: &Path) -> PathBuf {
        let path = dir.join("empty.bin");
        std::fs::write(&path, []).expect("write zero-byte fixture");
        path
    }

    /// Deterministic non-media bytes: not a zero-byte file, not any known
    /// container magic, just noise.
    pub fn garbage_file(dir: &Path) -> PathBuf {
        let path = dir.join("garbage.bin");
        let mut state: u32 = 0x9E3779B9;
        let bytes: Vec<u8> = (0..4096)
            .map(|_| {
                state = state.wrapping_mul(2_654_435_761).wrapping_add(1);
                (state >> 24) as u8
            })
            .collect();
        std::fs::write(&path, &bytes).expect("write garbage fixture");
        path
    }

    pub fn truncated_copy(src: &Path, dir: &Path, keep_bytes: usize) -> PathBuf {
        let bytes = std::fs::read(src).expect("read source fixture");
        let cut = &bytes[..keep_bytes.min(bytes.len())];
        let path = dir.join("truncated.mp4");
        std::fs::write(&path, cut).expect("write truncated fixture");
        path
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::tests_support::fixture;
    use super::*;

    #[test]
    fn a_variable_rate_is_conformed_by_time_and_not_by_count() {
        let entry = |pts: i64| IndexEntry {
            pts,
            keyframe: pts == 0,
        };
        let read: Vec<IndexEntry> = [0, 1, 2, 6, 7].into_iter().map(entry).collect();
        let laid = |rate| {
            let (laid, vfr, median) = evenly(read.clone(), (1, 30), rate);
            assert_eq!((vfr, median), (true, 1));
            laid.iter().map(|e| e.pts).collect::<Vec<i64>>()
        };
        assert_eq!(laid((30, 1)), [0, 1, 2, 2, 2, 2, 6, 7]);
        assert_eq!(laid((15, 1)), [0, 2, 2, 6]);
        assert_eq!(laid((0, 1)), [0, 1, 2, 6, 7], "left as it was read");
    }

    #[test]
    fn probe_and_index_agree_with_the_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available for fixture generation");
            return;
        };

        let probe = crate::probe::probe(&file).unwrap();
        let video = probe.video.as_ref().unwrap();
        assert_eq!((video.width, video.height), (320, 240));
        assert!((video.fps() - 60.0).abs() < 0.01, "fps {}", video.fps());
        assert!((probe.duration_seconds - 2.0).abs() < 0.1);

        let index = build_frame_index(&file).unwrap();
        assert_eq!(index.frame_count(), 120);
        assert!(!index.vfr);
        assert!((index.fps_estimate() - 60.0).abs() < 0.01);
        for (n, expect) in [(0, 0), (29, 0), (30, 30), (75, 60), (119, 90)] {
            assert_eq!(index.nearest_keyframe_at_or_before(n), expect, "frame {n}");
        }
        assert!(index.entries.windows(2).all(|w| w[0].pts < w[1].pts));
    }

    #[test]
    fn one_hole_in_a_recording_leaves_every_other_picture_in_time() {
        let dir = tempfile::tempdir().unwrap();
        let Some(bin) = super::tests_support::ffmpeg_bin() else {
            eprintln!("skipping: no ffmpeg CLI available");
            return;
        };
        let file = dir.path().join("hole.mp4");
        let made = std::process::Command::new(bin)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=20:size=64x64:rate=60")
            .args(["-vf", "select='not(between(t,8,10))'"])
            .args(["-fps_mode", "passthrough", "-c:v", "libx264"])
            .arg(&file)
            .status()
            .is_ok_and(|status| status.success());
        if !made {
            eprintln!("skipping: this ffmpeg cannot write the fixture");
            return;
        }
        let fps = crate::probe::probe(&file).unwrap().video.unwrap().fps();
        let index = build_frame_index(&file).unwrap();
        let tick = f64::from(index.timebase_num) / f64::from(index.timebase_den);
        for second in [2.0, 7.5, 12.0, 19.0] {
            let shown = index.pts_of_frame((second * fps) as usize).unwrap() as f64 * tick;
            assert!((shown - second).abs() < 0.04, "{second} s shows {shown}");
        }
    }

    #[test]
    fn nearest_keyframe_on_empty_index_does_not_panic() {
        let index = FrameIndex {
            timebase_num: 1,
            timebase_den: 30,
            entries: std::sync::Arc::default(),
            vfr: false,
            median_delta: 0,
            fingerprint: Fingerprint {
                size: 0,
                mtime_unix: 0,
                content_hash: String::new(),
            },
            interpret: Default::default(),
        };
        assert_eq!(index.frame_count(), 0);
        assert_eq!(index.nearest_keyframe_at_or_before(0), 0);
        assert_eq!(index.nearest_keyframe_at_or_before(50), 0);
        assert_eq!(index.pts_of_frame(0), None);
    }

    // ---- load-or-build: the cache decision on its own -------------------
    //
    // These need no media file and no ffmpeg at run time: the build step is
    // injected, so what is under test is exactly the choice between reading a
    // sidecar and paying for a packet scan. `frames` in the synthetic index
    // says which index the caller ended up with.

    fn synthetic_index(src: &MediaSource, frames: usize) -> FrameIndex {
        let path = src.on_disk();
        FrameIndex {
            timebase_num: 1,
            timebase_den: 60,
            entries: (0..frames)
                .map(|n| IndexEntry {
                    pts: n as i64,
                    keyframe: n == 0,
                })
                .collect(),
            vfr: false,
            median_delta: 1,
            fingerprint: Fingerprint::of(path).unwrap(),
            interpret: Default::default(),
        }
    }

    fn media_file(dir: &Path, bytes: u8, len: usize) -> PathBuf {
        let path = dir.join("clip.mp4");
        std::fs::write(&path, vec![bytes; len]).unwrap();
        path
    }

    #[test]
    fn a_matching_sidecar_is_reused_and_nothing_is_scanned() {
        let dir = tempfile::tempdir().unwrap();
        let file = media_file(dir.path(), 7, 4096);
        let cache = dir.path().join("media-index");
        synthetic_index(&MediaSource::file(&file), 7)
            .save_to(&cache)
            .unwrap();

        let scans = std::cell::Cell::new(0);
        let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
            scans.set(scans.get() + 1);
            Ok(synthetic_index(p, 99))
        })
        .unwrap();

        assert_eq!(scans.get(), 0, "a valid sidecar must not be re-scanned");
        assert_eq!(index.frame_count(), 7, "the cached index is the one used");
    }

    #[test]
    fn a_sidecar_for_different_content_is_rebuilt_and_rewritten() {
        let dir = tempfile::tempdir().unwrap();
        let file = media_file(dir.path(), 7, 4096);
        let cache = dir.path().join("media-index");
        synthetic_index(&MediaSource::file(&file), 7)
            .save_to(&cache)
            .unwrap();

        std::fs::write(&file, vec![9u8; 8192]).unwrap();

        let scans = std::cell::Cell::new(0);
        let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
            scans.set(scans.get() + 1);
            Ok(synthetic_index(p, 3))
        })
        .unwrap();

        assert_eq!(scans.get(), 1, "changed content must rebuild");
        assert_eq!(index.frame_count(), 3);

        let fp = Fingerprint::of(&file).unwrap();
        assert_eq!(
            FrameIndex::load_cached(&cache, &fp).expect("the rebuild was written back"),
            index,
            "the sidecar must hold exactly the index that was returned"
        );
    }

    #[test]
    fn a_corrupt_sidecar_falls_back_to_a_build() {
        let dir = tempfile::tempdir().unwrap();
        let file = media_file(dir.path(), 7, 4096);
        let cache = dir.path().join("media-index");
        let fp = Fingerprint::of(&file).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(FrameIndex::cache_path(&cache, &fp), b"not an index").unwrap();

        let scans = std::cell::Cell::new(0);
        let index = load_or_build_with(&MediaSource::file(&file), Some(&cache), |p| {
            scans.set(scans.get() + 1);
            Ok(synthetic_index(p, 5))
        })
        .unwrap();

        assert_eq!(scans.get(), 1, "an unreadable sidecar must rebuild");
        assert_eq!(index.frame_count(), 5);
        assert_eq!(
            FrameIndex::load_cached(&cache, &fp).expect("the good index replaced the bad one"),
            index
        );
    }

    #[test]
    fn build_frame_index_on_truncated_file_errors_not_panics() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture(dir.path()) else {
            eprintln!("skipping: no ffmpeg CLI available for fixture generation");
            return;
        };
        // Cut well before the moov atom (written at the end by default for
        // this muxer), so stream info can never be recovered.
        let truncated = tests_support::truncated_copy(&file, dir.path(), 200);
        assert!(build_frame_index(&truncated).is_err());
    }
}

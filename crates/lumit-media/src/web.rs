//! The browser build's side of footage. The page reads each file with the
//! browser's own decoders and hands in what it found: the file's numbers when
//! it is opened (here), its sound (`sound`), and each frame once it is decoded
//! (`frames`). The bytes stay with the page. The page writes an export's
//! file too (`export`). FFmpeg's encoders are not here, so opening one
//! answers an error and the methods of one can never be reached.

pub mod export;
pub mod frames;
pub mod sound;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::decode::DecodedFrame;
use crate::encode::gif::{GifEncoder, GifOptions};
use crate::encode::{
    AudioSettings, BitDepth, ColourTags, Encoder, ImageFormat, ImageSequenceEncoder, Metadata,
    VideoSettings,
};
use crate::index::{FrameIndex, IndexEntry};
use crate::probe::MediaProbe;
use crate::{no_ffmpeg, Fingerprint, MediaError};

pub struct Opened {
    pub probe: MediaProbe,
    pub size: u64,
    /// When the file was last changed, in seconds since 1970.
    pub modified: i64,
    /// The file's first 64 KiB, then its last 64 KiB when it is longer than
    /// twice that: what [`Fingerprint::of`] hashes on the desktop.
    pub ends: Vec<u8>,
    /// The picture's clock, in ticks a second.
    pub ticks: u32,
    /// Each frame's moment on that clock, and whether it is a keyframe.
    pub frames: Vec<(i64, bool)>,
}

struct Held {
    probe: MediaProbe,
    fingerprint: Fingerprint,
    index: FrameIndex,
    /// Each audio stream at the file's own rate, interleaved stereo.
    sound: Vec<Option<(u32, Arc<[f32]>)>>,
    resampled: HashMap<(u32, u32), Arc<[f32]>>,
}

thread_local! {
    static HELD: RefCell<HashMap<PathBuf, Held>> = RefCell::new(HashMap::new());
}

pub fn register(path: PathBuf, opened: Opened) {
    let fingerprint = Fingerprint {
        size: opened.size,
        mtime_unix: opened.modified,
        content_hash: blake3::hash(&opened.ends).to_hex().to_string(),
    };
    let mut entries: Vec<IndexEntry> = opened
        .frames
        .iter()
        .map(|&(pts, keyframe)| IndexEntry { pts, keyframe })
        .collect();
    entries.sort_by_key(|e| e.pts);
    entries.dedup_by_key(|e| e.pts);
    let ticks = i32::try_from(opened.ticks.max(1)).unwrap_or(i32::MAX);
    let video = opened.probe.video.as_ref();
    let rate = video.map_or((0, 1), |v| (v.fps_num, v.fps_den));
    let (entries, vfr, median_delta) = crate::index::evenly(entries, (1, ticks), rate);
    let index = FrameIndex {
        timebase_num: 1,
        timebase_den: ticks,
        entries: entries.into(),
        vfr,
        median_delta,
        fingerprint: fingerprint.clone(),
        interpret: Default::default(),
    };
    let held = Held {
        probe: opened.probe,
        fingerprint,
        index,
        sound: Vec::new(),
        resampled: HashMap::new(),
    };
    lumit_ingress::files::hold(&path);
    HELD.with(|files| files.borrow_mut().insert(path, held));
}

/// Audio stream `stream` of file `path`: interleaved stereo at `rate`.
pub fn register_sound(path: &Path, stream: u32, rate: u32, samples: Vec<f32>) {
    HELD.with(|files| {
        if let Some(held) = files.borrow_mut().get_mut(path) {
            let stream = stream as usize;
            if held.sound.len() <= stream {
                held.sound.resize(stream + 1, None);
            }
            held.sound[stream] = Some((rate, samples.into()));
            held.resampled.clear();
        }
    });
}

fn with<T>(path: &Path, read: impl FnOnce(&Held) -> T) -> Option<T> {
    HELD.with(|files| files.borrow().get(path).map(read))
}

pub(crate) fn holds(path: &Path) -> bool {
    with(path, |_| ()).is_some()
}

pub(crate) fn probe(path: &Path) -> Option<MediaProbe> {
    with(path, |held| held.probe.clone())
}

pub(crate) fn fingerprint(path: &Path) -> Option<Fingerprint> {
    with(path, |held| held.fingerprint.clone())
}

pub(crate) fn index(path: &Path) -> Option<FrameIndex> {
    with(path, |held| {
        held.probe.video.is_some().then(|| held.index.clone())
    })
    .flatten()
}

fn sound(path: &Path, stream: u32) -> Option<(u32, Arc<[f32]>)> {
    with(path, |held| {
        held.sound.get(stream as usize).cloned().flatten()
    })
    .flatten()
}

pub(crate) fn sound_at(path: &Path, stream: u32, rate: u32) -> Option<Arc<[f32]>> {
    let (from, samples) = sound(path, stream)?;
    if from == rate || from == 0 || rate == 0 {
        return Some(samples);
    }
    let kept = with(path, |held| held.resampled.get(&(stream, rate)).cloned());
    if let Some(kept) = kept.flatten() {
        return Some(kept);
    }
    let made: Arc<[f32]> = crate::audio::resample::stereo(&samples, from, rate).into();
    HELD.with(|files| {
        if let Some(held) = files.borrow_mut().get_mut(path) {
            held.resampled.insert((stream, rate), Arc::clone(&made));
        }
    });
    Some(made)
}

impl ImageSequenceEncoder {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        _path: &Path,
        _format: ImageFormat,
        _width: u32,
        _height: u32,
        _fps_num: i32,
        _fps_den: i32,
        _depth: BitDepth,
        _colour: ColourTags,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn write_rgba(&mut self, _rgba: &[u8]) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn finish(&mut self) -> Result<(), MediaError> {
        match self.0 {}
    }
}

impl GifEncoder {
    pub fn open(
        _path: &Path,
        _width: u32,
        _height: u32,
        _fps_num: i32,
        _fps_den: i32,
        _options: GifOptions,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn write_rgba(&mut self, _rgba: &[u8]) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn finish(&mut self) -> Result<(), MediaError> {
        match self.0 {}
    }
}

impl Encoder {
    pub fn open(
        _path: &Path,
        _video: Option<&VideoSettings>,
        _audio: Option<&AudioSettings>,
        _metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn open_with_sound(
        _path: &Path,
        _video: Option<&VideoSettings>,
        _audio: Option<&AudioSettings>,
        _more_sound: usize,
        _metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn open_sound(
        _path: &Path,
        _audio: &AudioSettings,
        _samples: usize,
        _metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn open_with_subtitles(
        _path: &Path,
        _video: Option<&VideoSettings>,
        _audio: Option<&AudioSettings>,
        _languages: &[String],
        _metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn open_picked(
        _path: &Path,
        _video: &VideoSettings,
        _ahead: Option<crate::encode::ahead::Ahead>,
        _audio: Option<&AudioSettings>,
        _languages: &[String],
        _metadata: &Metadata,
    ) -> Result<Self, MediaError> {
        Err(no_ffmpeg())
    }

    pub fn plane_weights(&self) -> Option<[[i32; 3]; 3]> {
        match self.0 {}
    }

    pub fn write_planes(
        &mut self,
        _planes: &[u8],
        _rows: (usize, usize),
    ) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn write_subtitle(
        &mut self,
        _stream: usize,
        _start_ms: i64,
        _end_ms: i64,
        _lines: &[String],
    ) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn encoder_label(&self) -> &'static str {
        match self.0 {}
    }

    pub fn write_rgba(&mut self, _rgba: &[u8]) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn write_audio(&mut self, _interleaved: &[f32]) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn write_audio_stream(
        &mut self,
        _stream: usize,
        _interleaved: &[f32],
    ) -> Result<(), MediaError> {
        match self.0 {}
    }

    pub fn finish(&mut self) -> Result<(), MediaError> {
        match self.0 {}
    }
}

/// Whether this is a still the page reads itself, with no FFmpeg: a PNG, a
/// JPEG, or an EXR by its own reader.
pub(crate) fn reads_still(path: &Path) -> bool {
    let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    ["png", "jpg", "jpeg", "exr"]
        .iter()
        .any(|known| extension.eq_ignore_ascii_case(known))
}

const STILL_MAX: u64 = 1 << 30;

pub(crate) fn read_still(path: &Path) -> Result<DecodedFrame, MediaError> {
    if crate::exr::is_exr(path) {
        return crate::exr::read_pass(path, None);
    }
    let bytes = lumit_ingress::read_capped(path, STILL_MAX)?;
    let unreadable = |e: String| MediaError::Ffmpeg(format!("could not read the picture: {e}"));
    let (width, height, samples) = if bytes.starts_with(b"\x89PNG") {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| unreadable(e.to_string()))?;
        let size = reader.output_buffer_size().ok_or(MediaError::NoStreams)?;
        let mut samples = vec![0; size];
        let info = reader
            .next_frame(&mut samples)
            .map_err(|e| unreadable(e.to_string()))?;
        samples.truncate(info.buffer_size());
        (info.width, info.height, samples)
    } else {
        let mut decoder = zune_jpeg::JpegDecoder::new(std::io::Cursor::new(&bytes));
        let samples = decoder.decode().map_err(|e| unreadable(e.to_string()))?;
        let info = decoder.info().ok_or(MediaError::NoStreams)?;
        (u32::from(info.width), u32::from(info.height), samples)
    };
    let area = lumit_ingress::checked_area(u64::from(width), u64::from(height))?;
    let channels = samples.len() / lumit_ingress::checked_usize(area.max(1))?;
    let mut budget = lumit_ingress::Budget::new(lumit_ingress::Limits::IMAGE);
    let mut rgba =
        budget.vec_with_capacity(lumit_ingress::checked_usize(area)?.saturating_mul(4))?;
    for px in samples.chunks_exact(channels.max(1)) {
        rgba.extend_from_slice(&match *px {
            [g] => [g, g, g, 255],
            [g, a] => [g, g, g, a],
            [r, g, b] => [r, g, b, 255],
            [r, g, b, a] => [r, g, b, a],
            _ => return Err(MediaError::NoStreams),
        });
    }
    Ok(DecodedFrame {
        width,
        height,
        rgba,
        format: crate::decode::PixelFormat::Srgb8,
    })
}

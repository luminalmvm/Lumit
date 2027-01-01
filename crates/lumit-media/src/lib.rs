pub mod ai;
#[cfg(not(target_arch = "wasm32"))]
mod alpha;
pub mod audio;
pub mod decode;
pub mod encode;
#[cfg(not(target_arch = "wasm32"))]
mod exif;
pub mod exr;
pub mod index;
pub mod interpret;
#[cfg(not(target_arch = "wasm32"))]
mod known;
pub mod probe;
pub mod psd;
pub mod sequence;
pub mod slate;
#[cfg(not(target_arch = "wasm32"))]
mod undated;
#[cfg(not(target_arch = "wasm32"))]
mod vaapi;
#[cfg(target_arch = "wasm32")]
pub mod web;

use std::path::Path;

// Bindgen reads the headers of the SDK being linked. Keep the supported
// libavutil/libavcodec major pairs explicit so a mixed SDK fails at build time.
#[cfg(not(target_arch = "wasm32"))]
const _: () = assert!(
    matches!(
        (
            rsmpeg::ffi::LIBAVUTIL_VERSION_MAJOR,
            rsmpeg::ffi::LIBAVCODEC_VERSION_MAJOR
        ),
        (60, 62) | (61, 63)
    ),
    "Lumit needs matching FFmpeg 8.x or 9.x headers and libraries. \
     See \"Building from source\" in README.md."
);

use decode::DecodedFrame;
use sequence::MediaSource;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("decode interrupted")]
    Interrupted,
    #[error("cancelled")]
    Cancelled,
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("ffmpeg: {0}")]
    Ffmpeg(String),
    #[error("path is not valid unicode")]
    BadPath,
    #[error("no streams found")]
    NoStreams,
    #[error("index cache: {0}")]
    IndexCache(String),
    /// A file whose own numbers ask for more memory or more entries than Lumit
    /// spends on one (docs/14 §5) — an EXR header claiming a picture bigger
    /// than any picture, a sidecar claiming more records than a timeline holds.
    #[error("this file is larger than Lumit reads: {0}")]
    TooLarge(#[from] lumit_ingress::IngressError),
    #[error("photoshop document: {0}")]
    Psd(&'static str),
    #[error("illustrator document: {0}")]
    Ai(&'static str),
}

impl MediaError {
    #[must_use]
    pub fn blames_the_file(&self) -> bool {
        const ENOMEM: i32 = 12;
        const EIO: i32 = 5;
        match self {
            Self::Interrupted | Self::Cancelled | Self::BadPath | Self::IndexCache(_) => false,
            Self::Io(e) => matches!(
                e.kind(),
                std::io::ErrorKind::InvalidData | std::io::ErrorKind::UnexpectedEof
            ),
            Self::Ffmpeg(why) => ![ENOMEM, EIO]
                .iter()
                .any(|code| why.contains(&format!("AVERROR(-{code})"))),
            Self::NoStreams | Self::TooLarge(_) | Self::Psd(_) | Self::Ai(_) => true,
        }
    }
}

/// Whether a reader of Lumit's own opens this source and ffmpeg does not: one
/// layer of a layered image file, an Illustrator document, which ffmpeg
/// can't open at all, or an EXR's render pass.
#[must_use]
pub fn reads_own(src: &MediaSource) -> bool {
    src.source_layer.is_some()
        || ai::is_ai(src.on_disk())
        || exr::reads_pass(src)
        || reads_still(src.on_disk())
}

/// Whether `path` is a file footage can be read from. In the browser build a
/// file the page has handed in (`web`) is one too, though no disk holds it.
#[must_use]
pub fn is_file(path: &Path) -> bool {
    #[cfg(target_arch = "wasm32")]
    if web::holds(path) {
        return true;
    }
    lumit_core::connections::permits(path) && lumit_ingress::files::is_file(path)
}

#[must_use]
pub fn exists(path: &Path) -> bool {
    lumit_core::connections::permits(path) && path.exists()
}

/// How many frames the page has handed in, in the browser build. Nought on the
/// desktop, which decodes its own.
#[must_use]
pub fn frames_landed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return web::frames::landed();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

/// Moves when a frame a render went without lands.
#[must_use]
pub fn missed_frames_landed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return web::frames::missed_landed();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

#[must_use]
pub fn shown_frames_landed() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return web::frames::shown_landed();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

pub fn aside(on: bool) {
    #[cfg(target_arch = "wasm32")]
    web::frames::aside(on);
    #[cfg(not(target_arch = "wasm32"))]
    let _ = on;
}

/// How many times a render has drawn another frame in place of one still on
/// its way, in the browser build. A picture drawn while this moved is never
/// kept. Nought on the desktop.
#[must_use]
pub fn stand_ins() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return web::frames::stand_ins();
    #[cfg(not(target_arch = "wasm32"))]
    0
}

#[cfg(not(target_arch = "wasm32"))]
impl decode::VideoDecoder {
    /// Frame `n` for a render, which may draw a stand-in while the real one is
    /// on its way. The desktop decodes every frame it is asked for, so this is
    /// [`Self::frame_rgba`]. The browser build's is in `web`.
    pub fn frame_or_stand_in(
        &mut self,
        n: usize,
        target_width: Option<u32>,
    ) -> Result<DecodedFrame, MediaError> {
        self.frame_rgba(n, target_width)
    }
}

/// The picture of a source that [`reads_own`], at `frame` when it is a run of
/// EXRs. `None` for everything else.
///
/// `target_width` asks for a narrower frame of the same shape, and never a
/// wider one.
pub fn read_own(
    src: &MediaSource,
    frame: usize,
    target_width: Option<u32>,
) -> Option<Result<DecodedFrame, MediaError>> {
    let path = src.on_disk();
    let frame = if exr::reads_pass(src) {
        let file = match src.run() {
            Some((run, _)) => {
                let raw = src.interpret.raw_frames(frame, run.count as usize).next();
                run.file_at(raw.unwrap_or(0))
            }
            None => path.to_path_buf(),
        };
        exr::read_pass(&file, src.render_pass.as_deref())
            .map(|frame| exr::downsample(frame, target_width))
    } else if ai::is_ai(path) {
        let (artboard, layer, run) = src
            .source_layer
            .map_or((0, None, None), |l| (l.artboard, Some(l.place), l.ai));
        ai::read_layer(path, artboard, layer, run, target_width)
    } else if let Some(layer) = src.source_layer {
        psd::read_layer(path, (layer.place, layer.id, layer.matted), target_width)
    } else if reads_still(path) {
        read_still(path).map(|frame| psd::downsample(frame, target_width))
    } else {
        return None;
    };
    let it = src.interpret;
    Some(frame.map(|mut frame| {
        if it.pixel_aspect.is_some() {
            frame = decode::fit(frame, target_width, it.pixel_aspect);
        }
        interpret::finish(frame, &it)
    }))
}

#[cfg(target_arch = "wasm32")]
use web::{read_still, reads_still};

/// A desktop leaves every plain still to FFmpeg. The browser build has none,
/// and reads some itself.
#[cfg(not(target_arch = "wasm32"))]
fn reads_still(_path: &Path) -> bool {
    false
}

#[cfg(not(target_arch = "wasm32"))]
fn read_still(_path: &Path) -> Result<DecodedFrame, MediaError> {
    Err(MediaError::NoStreams)
}

#[cfg(not(target_arch = "wasm32"))]
impl From<rsmpeg::error::RsmpegError> for MediaError {
    fn from(e: rsmpeg::error::RsmpegError) -> Self {
        MediaError::Ffmpeg(e.to_string())
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn ffmpeg_version() -> String {
    format!(
        "{}.{}.{}",
        rsmpeg::ffi::LIBAVFORMAT_VERSION_MAJOR,
        rsmpeg::ffi::LIBAVFORMAT_VERSION_MINOR,
        rsmpeg::ffi::LIBAVFORMAT_VERSION_MICRO
    )
}

/// The browser build has no FFmpeg.
#[cfg(target_arch = "wasm32")]
pub fn ffmpeg_version() -> String {
    "none".into()
}

/// What opening anything that needs FFmpeg answers in the browser build,
/// where the page decodes video and sound itself.
#[cfg(target_arch = "wasm32")]
pub(crate) fn no_ffmpeg() -> MediaError {
    MediaError::Ffmpeg("not in the browser build".into())
}

/// Content fingerprint for relinking and index-cache keys
/// (docs/03-DATA-MODEL.md §3): size + mtime + hash of head and tail.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Fingerprint {
    pub size: u64,
    pub mtime_unix: i64,
    pub content_hash: String, // blake3 of first + last 64 KiB, hex
}

impl Fingerprint {
    pub fn of(path: &Path) -> Result<Self, MediaError> {
        use std::io::{Read, Seek, SeekFrom};
        #[cfg(target_arch = "wasm32")]
        if let Some(print) = web::fingerprint(path) {
            return Ok(print);
        }
        if !lumit_core::connections::permits(path) {
            return Err(MediaError::BadPath);
        }
        let size = lumit_ingress::files::len(path)?;
        let mtime_unix = lumit_ingress::files::modified(path)?
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0);

        let mut file = lumit_ingress::files::open(path)?;
        let mut hasher = blake3::Hasher::new();
        let chunk = 64 * 1024;
        let mut buf = vec![0u8; chunk];
        let read = file.read(&mut buf)?;
        hasher.update(&buf[..read]);
        if size > (2 * chunk) as u64 {
            file.seek(SeekFrom::End(-(chunk as i64)))?;
            let read = file.read(&mut buf)?;
            hasher.update(&buf[..read]);
        }
        Ok(Self {
            size,
            mtime_unix,
            content_hash: hasher.finalize().to_hex().to_string(),
        })
    }

    /// Stable key for cache filenames.
    ///
    /// `content_hash` is always a 64-character blake3 hex digest when built
    /// via [`Fingerprint::of`], but this type is publicly constructible
    /// (e.g. round-tripped through a corrupted sidecar cache file), so a
    /// shorter string must not panic here — `str::get` returns `None`
    /// instead of indexing out of bounds.
    pub fn cache_key(&self) -> String {
        let prefix = self.content_hash.get(..32).unwrap_or(&self.content_hash);
        format!("{prefix}-{}", self.size)
    }
}

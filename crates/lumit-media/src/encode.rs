//! Video and audio encoding (docs/06-RENDER-PIPELINE.md §7.4; docs/impl/media-io.md §7).
//!
//! In plain terms: the compositor hands over finished RGBA frames (and the
//! mixer hands over finished stereo samples); this module compresses them
//! into an .mp4 (a .mov for ProRes). The video encoder is picked from a
//! ladder of hardware encoders, then software x264/x265, and
//! each rung is *proven* with a short test encode before it is trusted,
//! because hardware encoders can exist in the FFmpeg build yet fail at
//! runtime (wrong vendor's GPU, driver sessions exhausted). Whatever rung
//! works first wins; software always works, so export never fails just
//! because a GPU said no. Audio joins as AAC in the same file, interleaved
//! with the video so players can stream it.

#[cfg(not(target_arch = "wasm32"))]
use crate::MediaError;
use audio_codec::AudioCodec;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avcodec::{AVCodec, AVCodecContext};
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avformat::AVFormatContextOutput;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avutil::{AVDictionary, AVFrame, AVRational};
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::swscale::SwsContext;
#[cfg(not(target_arch = "wasm32"))]
use std::ffi::CString;
use std::path::Path;

#[cfg(not(target_arch = "wasm32"))]
pub mod ahead;
#[cfg(target_arch = "wasm32")]
pub mod ahead {
    pub struct Ahead;

    impl Ahead {
        pub fn start(_path: &std::path::Path, _video: super::VideoSettings) -> Option<Self> {
            None
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
mod audio;
#[cfg(not(target_arch = "wasm32"))]
use audio::{open_audio, pump_audio};
pub mod audio_codec;
pub mod gif;
mod hap;
#[cfg(not(target_arch = "wasm32"))]
pub mod image_alpha;
#[cfg(not(target_arch = "wasm32"))]
mod planes;
#[cfg(not(target_arch = "wasm32"))]
mod sound;
#[cfg(not(target_arch = "wasm32"))]
mod subtitles;
pub mod webp;
#[cfg(not(target_arch = "wasm32"))]
use ahead::{Ahead, Picked};
#[cfg(not(target_arch = "wasm32"))]
use planes::{blank_frame, copy_pixels_into, copy_planar_f32_into, frame_len};

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub mod vulkan;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum VideoCodec {
    H264,
    Hevc,
    /// The ProRes family, in a `.mov`, every frame a keyframe. The four 422
    /// kinds are ten-bit 4:2:2 at rising data rates; 422 HQ is the usual
    /// master to hand an editor.
    ProRes422Proxy,
    ProRes422Lt,
    ProRes422,
    ProRes422Hq,
    /// Ten-bit 4:4:4 with an alpha channel.
    ProRes4444,
    ProRes4444Xq,
    /// VP9 in a `.webm`, with an alpha channel, as a browser plays it.
    Vp9,
    /// QuickTime Animation in a `.mov`: lossless eight-bit RGB with an alpha
    /// channel, the classic QuickTime file with transparency.
    QtAnimation,
    Hap,
    HapAlpha,
    HapQ,
}

impl VideoCodec {
    pub fn label(self) -> &'static str {
        match self {
            VideoCodec::H264 => "H.264",
            VideoCodec::Hevc => "HEVC",
            VideoCodec::ProRes422Proxy => "ProRes 422 Proxy",
            VideoCodec::ProRes422Lt => "ProRes 422 LT",
            VideoCodec::ProRes422 => "ProRes 422",
            VideoCodec::ProRes422Hq => "ProRes 422 HQ",
            VideoCodec::ProRes4444 => "ProRes 4444",
            VideoCodec::ProRes4444Xq => "ProRes 4444 XQ",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::QtAnimation => "Animation",
            VideoCodec::Hap => "HAP",
            VideoCodec::HapAlpha => "HAP Alpha",
            VideoCodec::HapQ => "HAP Q",
        }
    }

    /// `prores_ks`'s own number for the profile, None for the other codecs.
    fn prores_profile(self) -> Option<i64> {
        match self {
            VideoCodec::ProRes422Proxy => Some(0),
            VideoCodec::ProRes422Lt => Some(1),
            VideoCodec::ProRes422 => Some(2),
            VideoCodec::ProRes422Hq => Some(3),
            VideoCodec::ProRes4444 => Some(4),
            VideoCodec::ProRes4444Xq => Some(5),
            _ => None,
        }
    }

    pub fn is_prores(self) -> bool {
        self.prores_profile().is_some()
    }

    pub fn has_alpha(self) -> bool {
        matches!(
            self,
            VideoCodec::ProRes4444
                | VideoCodec::ProRes4444Xq
                | VideoCodec::Vp9
                | VideoCodec::QtAnimation
                | VideoCodec::HapAlpha
        )
    }

    /// The kinds written lossless or near it, with no bitrate to choose:
    /// ProRes, HAP and Animation.
    pub fn intra(self) -> bool {
        self.is_prores() || self.any_size() || self == VideoCodec::QtAnimation
    }

    /// The container's extension. ProRes lives in a `.mov`; the mp4 muxer
    /// refuses it.
    pub fn extension(self) -> &'static str {
        match self {
            VideoCodec::Vp9 => "webm",
            c if c.intra() => "mov",
            _ => "mp4",
        }
    }
}

/// What a container is stamped with so the file states its own colour
/// (docs/06 §7.4). Three numbers, all from ISO/IEC 23091-2 (the same registry
/// H.264's VUI, HEVC's VUI and the mp4 `colr`/`nclx` box all draw on): which
/// primaries the code values mix, which transfer function encodes the light,
/// and which matrix takes RGB to the YCbCr the codec actually stores.
///
/// In plain terms: a video file is just numbers, and without this the player
/// has to guess what they mean. Guessing wrong is how a delivered file comes
/// back looking washed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColourTags {
    /// sRGB: Rec.709 primaries, the IEC 61966-2-1 curve. The default, and what
    /// an untagged file is universally taken to be.
    #[default]
    Srgb,
    /// Rec.709 primaries, linear light — no transfer function at all.
    Linear,
    /// Rec.709 primaries, transfer and matrix. What the default video states.
    Bt709,
    /// Rec.2020 (non-constant luminance) throughout.
    Bt2020,
    /// Display P3: SMPTE ST 432-1 primaries, the sRGB curve, a Rec.709 matrix.
    DisplayP3,
    /// Say nothing. Only reached where the space has no registered code.
    Unspecified,
}

#[cfg(not(target_arch = "wasm32"))]
impl ColourTags {
    /// `(colour_primaries, transfer_characteristics, matrix_coefficients)` as
    /// the ISO/IEC 23091-2 code points FFmpeg's `AVCOL_*` enumerations mirror.
    ///
    /// Typed by the bindings' own aliases rather than by `i32`: rsmpeg generates
    /// these enumerations as signed on some platforms and unsigned on others,
    /// and the context fields they are written to follow the constants. Naming
    /// the alias is what makes the same source compile against either.
    fn av(
        self,
    ) -> (
        ffi::AVColorPrimaries,
        ffi::AVColorTransferCharacteristic,
        ffi::AVColorSpace,
    ) {
        match self {
            ColourTags::Srgb => (
                ffi::AVCOL_PRI_BT709,
                ffi::AVCOL_TRC_IEC61966_2_1,
                ffi::AVCOL_SPC_BT709,
            ),
            ColourTags::Linear => (
                ffi::AVCOL_PRI_BT709,
                ffi::AVCOL_TRC_LINEAR,
                ffi::AVCOL_SPC_BT709,
            ),
            ColourTags::Bt709 => (
                ffi::AVCOL_PRI_BT709,
                ffi::AVCOL_TRC_BT709,
                ffi::AVCOL_SPC_BT709,
            ),
            ColourTags::Bt2020 => (
                ffi::AVCOL_PRI_BT2020,
                ffi::AVCOL_TRC_BT2020_10,
                ffi::AVCOL_SPC_BT2020_NCL,
            ),
            ColourTags::DisplayP3 => (
                ffi::AVCOL_PRI_SMPTE432,
                ffi::AVCOL_TRC_IEC61966_2_1,
                ffi::AVCOL_SPC_BT709,
            ),
            ColourTags::Unspecified => (
                ffi::AVCOL_PRI_UNSPECIFIED,
                ffi::AVCOL_TRC_UNSPECIFIED,
                ffi::AVCOL_SPC_UNSPECIFIED,
            ),
        }
    }
}

/// Stamp one encoder context with a colour statement. Shared by the video and
/// the still-sequence paths so a `.mp4` and a `.png` of the same export cannot
/// disagree about what they contain.
///
/// The range is always **limited** (`AVCOL_RANGE_MPEG`): that is what a
/// YCbCr delivery codec writes, and saying so beats leaving it unset.
#[cfg(not(target_arch = "wasm32"))]
fn set_colour_tags(ctx: &mut AVCodecContext, tags: ColourTags) {
    let (pri, trc, spc) = tags.av();
    // SAFETY: `as_mut_ptr` yields the context this wrapper exclusively owns (no
    // FFmpeg call is running concurrently), and all four are plain enum fields
    // that `avcodec_open2` reads later — the same route
    // [`set_rate_and_profile`] takes for the fields rsmpeg has no setter for.
    #[allow(unsafe_code)]
    unsafe {
        let raw = ctx.as_mut_ptr();
        (*raw).color_primaries = pri;
        (*raw).color_trc = trc;
        (*raw).colorspace = spc;
        (*raw).color_range = ffi::AVCOL_RANGE_MPEG;
    }
}

/// The same statement on one frame. ProRes writes each frame's header from the
/// frame, not the context, and leaves it unknown otherwise.
#[cfg(not(target_arch = "wasm32"))]
fn stamp_colour(frame: &mut AVFrame, tags: ColourTags) {
    let (pri, trc, spc) = tags.av();
    // SAFETY: the frame is ours alone and these are plain enum fields.
    #[allow(unsafe_code)]
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).color_primaries = pri;
        (*raw).color_trc = trc;
        (*raw).colorspace = spc;
        (*raw).color_range = ffi::AVCOL_RANGE_MPEG;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VideoSettings {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub fps_num: i32,
    pub fps_den: i32,
    /// Average target bitrate in bits/second; None = encoder default quality.
    pub bit_rate: Option<i64>,
    /// VBR peak in bits/second (docs/06 §7.5 preset table's "peak").
    pub max_rate: Option<i64>,
    /// Constant bitrate: the stream holds `bit_rate` throughout, rather than
    /// spending more where the picture is busy up to `max_rate`.
    pub cbr: bool,
    pub colour: ColourTags,
    /// How wide each channel of the frames [`Encoder::write_rgba`] is handed:
    /// eight bits, or sixteen (little-endian) to fill a ten-bit ProRes.
    pub depth: BitDepth,
}

/// How many bits each colour channel carries in the written file
/// (docs/06-RENDER-PIPELINE.md §7.4). Only the still formats and ProRes take more
/// than eight today — see the capability table in `lumit_render::export`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, Hash,
)]
pub enum BitDepth {
    #[default]
    Eight,
    Sixteen,
    /// Half floats — OpenEXR's own default, and what nearly every EXR in a
    /// pipeline actually holds. Scene-linear, so values above white survive.
    Half,
    /// Full floats. The range of [`Self::Half`] with the precision a depth pass
    /// needs, at twice the file size.
    Float,
}

impl BitDepth {
    pub fn bytes_per_channel(self) -> usize {
        match self {
            BitDepth::Eight => 1,
            BitDepth::Sixteen | BitDepth::Half => 2,
            BitDepth::Float => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            BitDepth::Eight => "8-bit",
            BitDepth::Sixteen => "16-bit",
            BitDepth::Half => "16-bit float",
            BitDepth::Float => "32-bit float",
        }
    }

    /// Whether this depth carries scene-linear floats rather than codes that
    /// count to a maximum.
    ///
    /// The one question the export's pack stage asks: a float depth is written
    /// from the linear composite with no display transform and no clamp, an
    /// integer one from the display-encoded readback as it always was.
    #[must_use]
    pub fn is_float(self) -> bool {
        matches!(self, BitDepth::Half | BitDepth::Float)
    }
}

#[derive(Debug, Clone)]
pub struct AudioSettings {
    /// Sample rate in Hz (delivery presets use 48 000, docs/06 §7.5).
    pub rate: u32,
    /// Bitrate in bits/second (delivery presets use 320 000). Ignored by
    /// codecs that have no such thing — PCM is what it is.
    pub bit_rate: i64,
    pub codec: AudioCodec,
    /// How many channels the stream carries: 1 (mono) or 2 (stereo). Every
    /// buffer handed to [`Encoder::write_audio`] is interleaved at this
    /// width, so a mono stream is one plain run of samples.
    pub channels: u16,
}

/// Container metadata as an **ordered** key/value set (docs/06 §7.6): title,
/// author, copyright, comment, creation time — the classic set, plus whatever
/// else a later page wants to write.
///
/// In plain terms: these are the fields a player or a file browser shows about
/// a file. Ordered rather than a hash map for two reasons — the dialog page
/// shows the rows in a fixed order, and an export must be deterministic
/// (docs/06 §7.3): a map's iteration order is not, and it would land in the
/// file's bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Metadata(Vec<(String, String)>);

impl Metadata {
    /// FFmpeg's own key for each of the classic fields, in the order the
    /// Metadata page lists them. `artist` is FFmpeg's spelling of "author" —
    /// using our own word here would write a field nothing reads.
    pub const TITLE: &'static str = "title";
    pub const AUTHOR: &'static str = "artist";
    pub const COPYRIGHT: &'static str = "copyright";
    pub const COMMENT: &'static str = "comment";
    pub const CREATION_TIME: &'static str = "creation_time";

    pub const STANDARD_KEYS: [&'static str; 5] = [
        Self::TITLE,
        Self::AUTHOR,
        Self::COPYRIGHT,
        Self::COMMENT,
        Self::CREATION_TIME,
    ];

    pub fn new() -> Self {
        Self::default()
    }

    /// Set `key`. An existing key keeps its position (so editing a field does
    /// not reshuffle the page); a new one is appended. An empty value removes
    /// the key rather than writing a blank field — an empty title in a file is
    /// worse than no title.
    pub fn set(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            self.remove(key);
            return;
        }
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value.to_owned(),
            None => self.0.push((key.to_owned(), value.to_owned())),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|(k, _)| k != key);
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The encoder ladder for a codec, best first (docs/impl/media-io.md §7):
/// NVENC, AMD AMF, Intel Quick Sync, VAAPI for AMD and Intel on Linux,
/// then software. A rung missing from a platform's FFmpeg build fails
/// straight away and the next is tried.
pub fn encoder_candidates(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &[
            "h264_nvenc",
            "h264_amf",
            "h264_qsv",
            "h264_vaapi",
            "libx264",
        ],
        VideoCodec::Hevc => &[
            "hevc_nvenc",
            "hevc_amf",
            "hevc_qsv",
            "hevc_vaapi",
            "libx265",
        ],
        VideoCodec::Vp9 => &["libvpx-vp9"],
        VideoCodec::QtAnimation => &["qtrle"],
        c if c.any_size() => &["hap"],
        _ => &["prores_ks"],
    }
}

/// First candidate for which `works` returns true — the fallback rule
/// separated from FFmpeg so the "hardware exists but fails to open" cases
/// are plain unit tests.
pub fn pick_first_working<'a>(
    candidates: &[&'a str],
    mut works: impl FnMut(&'a str) -> bool,
) -> Option<&'a str> {
    candidates.iter().copied().find(|name| works(name))
}

/// The pixel format each encoder is fed. Quick Sync and VAAPI take NV12 only;
/// everything else on the H.264 and HEVC ladders accepts planar 4:2:0. ProRes
/// is ten-bit: 4:4:4 with alpha for the 4444 kinds, 4:2:2 for the rest.
#[cfg(not(target_arch = "wasm32"))]
pub fn pix_fmt_for(codec: VideoCodec, encoder: &str) -> i32 {
    match codec {
        VideoCodec::Vp9 => ffi::AV_PIX_FMT_YUVA420P,
        VideoCodec::QtAnimation => ffi::AV_PIX_FMT_ARGB,
        c if c.any_size() => ffi::AV_PIX_FMT_RGBA,
        c if c.has_alpha() => ffi::AV_PIX_FMT_YUVA444P10LE,
        c if c.is_prores() => ffi::AV_PIX_FMT_YUV422P10LE,
        _ if encoder.ends_with("_qsv") || encoder.ends_with("_vaapi") => ffi::AV_PIX_FMT_NV12,
        _ => ffi::AV_PIX_FMT_YUV420P,
    }
}

pub fn encoder_label(encoder: &str) -> &'static str {
    match encoder {
        "h264_nvenc" | "hevc_nvenc" => "NVENC",
        "h264_vulkan" | "hevc_vulkan" => "Vulkan Video",
        "h264_amf" | "hevc_amf" => "AMD AMF",
        "h264_qsv" | "hevc_qsv" => "Intel Quick Sync",
        "h264_vaapi" | "hevc_vaapi" => "VAAPI",
        "libx264" => "software x264",
        "libx265" => "software x265",
        "prores_ks" => "software ProRes",
        "libvpx-vp9" => "software VP9",
        "qtrle" => "software Animation",
        "hap" => "software HAP",
        _ => "software",
    }
}

/// A still-image sequence format the exporter can write. PNG and TIFF
/// both carry the full RGBA frame losslessly, which is what a compositor's
/// image export is for — a lossy sequence would be an mp4 with extra steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ImageFormat {
    Png,
    Tiff,
    /// OpenEXR — the one still format here that holds a *scene* rather than a
    /// picture of one (docs/06 §7.4a). Scene-linear floats, values above white
    /// kept, and the format a render is handed back to a compositor in.
    Exr,
}

impl ImageFormat {
    pub fn label(self) -> &'static str {
        match self {
            ImageFormat::Png => "PNG sequence",
            ImageFormat::Tiff => "TIFF sequence",
            ImageFormat::Exr => "OpenEXR sequence",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Tiff => "tiff",
            ImageFormat::Exr => "exr",
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn codec_id(self) -> ffi::AVCodecID {
        match self {
            ImageFormat::Png => ffi::AV_CODEC_ID_PNG,
            ImageFormat::Tiff => ffi::AV_CODEC_ID_TIFF,
            ImageFormat::Exr => ffi::AV_CODEC_ID_EXR,
        }
    }

    /// The pixel format each still codec is fed at a given depth. Both carry
    /// full RGBA either way; the sixteen-bit forms differ in byte order
    /// because the two file formats do — PNG is big-endian by specification,
    /// TIFF (as FFmpeg writes it) little. The pack stage always hands over
    /// little-endian samples and this says which of them needs swapping, so
    /// callers never have to know a format's endianness.
    /// OpenEXR is the exception: it is fed planar float regardless of which
    /// float depth was asked for, and the encoder's own `format` option decides
    /// whether the file stores half or full — so the pack stage hands over one
    /// shape and the file carries whichever was chosen.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn pix_fmt(self, depth: BitDepth) -> i32 {
        match (self, depth) {
            (ImageFormat::Exr, _) => ffi::AV_PIX_FMT_GBRAPF32LE,
            (_, BitDepth::Eight) => ffi::AV_PIX_FMT_RGBA,
            (ImageFormat::Png, _) => ffi::AV_PIX_FMT_RGBA64BE,
            (ImageFormat::Tiff, _) => ffi::AV_PIX_FMT_RGBA64LE,
        }
    }

    /// Whether [`Self::pix_fmt`] wants the pack stage's little-endian samples
    /// byte-swapped on the way in.
    #[cfg(not(target_arch = "wasm32"))]
    fn swaps_16(self, depth: BitDepth) -> bool {
        depth == BitDepth::Sixteen && self == ImageFormat::Png
    }

    /// The value for the EXR encoder's `format` option: 1 half, 2 float
    /// (`ffmpeg -h encoder=exr`). `None` for a format that has no such option.
    #[cfg(not(target_arch = "wasm32"))]
    fn exr_pixel_type(self, depth: BitDepth) -> Option<i64> {
        (self == ImageFormat::Exr).then_some(match depth {
            BitDepth::Float => 2,
            _ => 1,
        })
    }
}

/// The numbered-frame pattern for a sequence chosen as `name.ext`:
/// `name.%05d.ext` beside it, which FFmpeg's image2 muxer expands to
/// `name.00001.ext`, `name.00002.ext`, … Five digits covers half an hour at
/// 60 fps and printf simply widens beyond it, so nothing truncates.
pub fn sequence_pattern(path: &Path) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png");
    path.with_file_name(format!("{stem}.%05d.{ext}"))
}

/// The path of frame `n` (1-based) of the sequence chosen as `path` — what
/// [`sequence_pattern`] makes the muxer write, reproduced so a cancelled
/// export can remove exactly the files it made.
pub fn sequence_frame_path(path: &Path, n: usize) -> std::path::PathBuf {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("export");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("png");
    path.with_file_name(format!("{stem}.{n:05}.{ext}"))
}

/// The browser build has no FFmpeg, so nothing is ever written this way there.
#[cfg(target_arch = "wasm32")]
pub struct ImageSequenceEncoder(pub(crate) std::convert::Infallible);

/// Writes one image file per frame through FFmpeg's image2 muxer — the same
/// packet path the mp4 encoder uses, so there is no second way to be wrong
/// about timestamps or draining. No scaler and no audio: the frames are
/// already RGBA (both image codecs take it directly), and a folder of stills
/// has nowhere for sound to go.
#[cfg(not(target_arch = "wasm32"))]
pub struct ImageSequenceEncoder {
    alpha: Option<(ImageFormat, image_alpha::ImageAlpha)>,
    output: AVFormatContextOutput,
    video: AVCodecContext,
    width: i32,
    height: i32,
    pix_fmt: i32,
    /// Bytes one pixel occupies in the buffer `write_rgba` is handed.
    src_bytes_per_px: usize,
    swap16: bool,
    next_pts: i64,
    finished: bool,
}

#[cfg(not(target_arch = "wasm32"))]
mod images;

/// Keep FFmpeg's own log lines out of the command line's output. Lumit says
/// what went wrong in its own words.
///
/// SAFETY: setting the level is a plain store FFmpeg reads before each line.
#[cfg(not(target_arch = "wasm32"))]
#[allow(unsafe_code)]
pub fn quiet_ffmpeg_log() {
    unsafe { ffi::av_log_set_level(ffi::AV_LOG_QUIET as std::ffi::c_int) };
}

#[cfg(target_arch = "wasm32")]
pub fn quiet_ffmpeg_log() {}

#[cfg(not(target_arch = "wasm32"))]
struct AudioTrack {
    ctx: AVCodecContext,
    codec: AudioCodec,
    /// Output stream index (audio is 1 behind a video stream, 0 without one).
    stream_index: usize,
    rate: u32,
    /// 1 or 2 — the interleave width of every buffer this track handles.
    channels: usize,
    frame_size: usize,
    short_last_frame: bool,
    pending: Vec<f32>,
    /// Next frame's pts, counted in samples.
    next_pts: i64,
}

#[cfg(not(target_arch = "wasm32"))]
enum VideoInput {
    Cpu {
        source: AVFrame,
        sws: SwsContext,
        encode_pix_fmt: i32,
    },
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    Vulkan(vulkan::Conversion),
}

#[cfg(not(target_arch = "wasm32"))]
struct VideoTrack {
    ctx: AVCodecContext,
    encoder: &'static str,
    input: VideoInput,
    src_bytes_per_px: usize,
    width: i32,
    height: i32,
    next_pts: i64,
    colour: ColourTags,
}

/// The browser build has no FFmpeg, so nothing is ever written this way there.
#[cfg(target_arch = "wasm32")]
pub struct Encoder(pub(crate) std::convert::Infallible);

#[cfg(not(target_arch = "wasm32"))]
pub struct Encoder {
    output: AVFormatContextOutput,
    video: Option<VideoTrack>,
    audio: Option<AudioTrack>,
    /// The audio streams after the first, in a file opened to carry several
    /// ([`Self::open_with_sound`]). Empty for every export.
    more_audio: Vec<AudioTrack>,
    subtitles: Vec<subtitles::SubtitleStream>,
    indexed_last: Option<std::path::PathBuf>,
    finished: bool,
    closed: bool,
}

#[cfg(not(target_arch = "wasm32"))]
mod card;
#[cfg(not(target_arch = "wasm32"))]
mod writer;

#[cfg(not(target_arch = "wasm32"))]
fn write_video_frame(
    track: &mut VideoTrack,
    output: &mut AVFormatContextOutput,
    mut dst: AVFrame,
) -> Result<(), MediaError> {
    dst.set_pts(track.next_pts);
    stamp_colour(&mut dst, track.colour);
    track.ctx.send_frame(Some(&dst))?;
    track.next_pts += 1;
    drain_packets(&mut track.ctx, output, 0, false)
}

#[cfg(not(target_arch = "wasm32"))]
fn pick_encoder(video: &VideoSettings, global_header: bool) -> Option<Picked> {
    // The ladder: prove each rung with a test encode, then open the real
    // context; a rung that proves but won't re-open also falls through.
    let mut opened: Option<(AVCodecContext, Option<Vec<u8>>)> = None;
    let picked = pick_first_working(encoder_candidates(video.codec), |name| {
        let ready = test_encode(name, video)
            .and_then(|headers| Ok((build_video_ctx(name, video, global_header)?, headers)));
        match ready {
            Ok(ready) => {
                opened = Some(ready);
                true
            }
            Err(e) => {
                // So a support log says why a faster rung was passed over,
                // such as NVENC on a driver too old for it. Not eprintln,
                // which panics once the console has gone.
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr(), "encoder {name} skipped: {e}");
                false
            }
        }
    });
    opened
        .zip(picked)
        .map(|((ctx, headers), name)| (ctx, name, headers))
}

#[cfg(not(target_arch = "wasm32"))]
fn open_video(
    output: &mut AVFormatContextOutput,
    video: &VideoSettings,
    global_header: bool,
    ahead: Option<Ahead>,
) -> Result<VideoTrack, MediaError> {
    let ready = ahead.and_then(|ahead| ahead.take(video, global_header));
    let (ctx, encoder, headers) = ready
        .or_else(|| pick_encoder(video, global_header))
        .ok_or_else(|| {
            MediaError::Ffmpeg(format!(
                "no working {} encoder in this FFmpeg build",
                video.codec.label()
            ))
        })?;

    video_track(
        output,
        video,
        encoder,
        ctx,
        None,
        headers.filter(|_| global_header),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn video_track(
    output: &mut AVFormatContextOutput,
    video: &VideoSettings,
    encoder: &'static str,
    ctx: AVCodecContext,
    input: Option<VideoInput>,
    driver_headers: Option<Vec<u8>>,
) -> Result<VideoTrack, MediaError> {
    // Apple's players only open HEVC in mp4 or mov when it is tagged `hvc1`,
    // and the muxer writes `hev1` unless told, whichever rung encoded it.
    let apple_hevc = video.codec == VideoCodec::Hevc
        && matches!(output.oformat().name().to_bytes(), b"mp4" | b"mov");
    let side =
        |n: u32| i32::try_from(n).map_err(|_| MediaError::Ffmpeg("frame size overflows".into()));
    let (width, height) = (side(video.width)?, side(video.height)?);
    let coded = video.coded_size();
    let coded = (side(coded.0)?, side(coded.1)?);
    {
        let mut par = ctx.extract_codecpar();
        if let Some(headers) = driver_headers {
            crate::vaapi::set_headers(&mut par, &headers)?;
        }
        if apple_hevc {
            // SAFETY: `par` is a fresh copy this function owns, and the tag is
            // a plain field the muxer reads when the header is written.
            #[allow(unsafe_code)]
            unsafe {
                (*par.as_mut_ptr()).codec_tag = u32::from_le_bytes(*b"hvc1");
            }
        }
        // SAFETY: as above, two plain fields of a copy this function owns.
        #[allow(unsafe_code)]
        unsafe {
            (*par.as_mut_ptr()).width = width;
            (*par.as_mut_ptr()).height = height;
        }
        let mut stream = output.new_stream();
        stream.set_codecpar(par);
        stream.set_time_base(ctx.time_base);
        stream.set_avg_frame_rate(ctx.framerate);
    }

    let encode_pix_fmt = pix_fmt_for(video.codec, encoder);
    let (src_pix_fmt, src_bytes_per_px) = match video.depth {
        BitDepth::Eight => (ffi::AV_PIX_FMT_RGBA, 4),
        BitDepth::Sixteen => (ffi::AV_PIX_FMT_RGBA64LE, 8),
        BitDepth::Half | BitDepth::Float => {
            return Err(MediaError::Ffmpeg(
                "video is written from eight or sixteen bits, not floats".into(),
            ))
        }
    };
    let input = match input {
        Some(ready) => ready,
        None => {
            let mut sws = sliced_scaler(coded.0, coded.1, src_pix_fmt, encode_pix_fmt)?;
            crate::probe::use_yuv_matrix(&mut sws, video.colour.av().2, height, false);

            let mut source = AVFrame::new();
            source.set_width(coded.0);
            source.set_height(coded.1);
            source.set_format(src_pix_fmt);
            source.alloc_buffer()?;
            VideoInput::Cpu {
                source,
                sws,
                encode_pix_fmt,
            }
        }
    };
    Ok(VideoTrack {
        ctx,
        encoder,
        input,
        src_bytes_per_px,
        width,
        height,
        next_pts: 0,
        colour: video.colour,
    })
}

/// The RGBA (eight- or sixteen-bit) to encoder format scaler, run in slices
/// across the machine's cores. On one core it took longer at 4K than the
/// encoder did. Each slice works its rows out of the whole picture, so the
/// bytes are the same.
#[cfg(not(target_arch = "wasm32"))]
fn sliced_scaler(width: i32, height: i32, from: i32, to: i32) -> Result<SwsContext, MediaError> {
    let failed = || MediaError::Ffmpeg("swscale for encode".into());
    // SAFETY: the context is owned by the wrapper as soon as it exists, so it
    // is freed on every path. Its public fields are written before
    // `sws_init_context` reads them, which is what `sws_getContext` does for
    // a single-threaded one.
    #[allow(unsafe_code)]
    unsafe {
        let raw = std::ptr::NonNull::new(ffi::sws_alloc_context()).ok_or_else(failed)?;
        let mut sws = SwsContext::from_raw(raw);
        let c = sws.as_mut_ptr();
        (*c).src_w = width;
        (*c).src_h = height;
        (*c).src_format = from;
        (*c).dst_w = width;
        (*c).dst_h = height;
        (*c).dst_format = to;
        (*c).flags = ffi::SWS_BILINEAR as _;
        (*c).threads = 0;
        if ffi::sws_init_context(c, std::ptr::null_mut(), std::ptr::null_mut()) < 0 {
            return Err(failed());
        }
        Ok(sws)
    }
}

/// Write the container's metadata dictionary (docs/06 §7.6), in the order the
/// [`Metadata`] set holds — an export is deterministic (docs/06 §7.3) and
/// these bytes land in the file.
#[cfg(not(target_arch = "wasm32"))]
fn set_container_metadata(output: &mut AVFormatContextOutput, metadata: &Metadata) {
    if metadata.is_empty() {
        return;
    }
    let mut dict: *mut ffi::AVDictionary = std::ptr::null_mut();
    for (key, value) in metadata.iter() {
        let (Ok(k), Ok(v)) = (CString::new(key), CString::new(value)) else {
            // A key or value with an interior NUL cannot be a C string. Skip
            // it rather than failing the export over one metadata field.
            continue;
        };
        // SAFETY: `dict` starts null and is only ever handed to
        // `av_dict_set`, which allocates on first use and reallocates after;
        // both pointers are valid, NUL-terminated C strings alive for the
        // call, and FFmpeg copies them (flags 0 = copy key and value).
        #[allow(unsafe_code)]
        unsafe {
            ffi::av_dict_set(&mut dict, k.as_ptr(), v.as_ptr(), 0);
        }
    }
    // Ownership passes to the format context, which frees it in
    // `avformat_free_context`.
    //
    // SAFETY: `as_mut_ptr` yields the context this wrapper exclusively owns
    // (no FFmpeg call is running concurrently), `metadata` is a plain pointer
    // field `avformat_write_header` reads later, and it was null — a freshly
    // created output context carries no metadata — so nothing is leaked by
    // overwriting it.
    #[allow(unsafe_code)]
    unsafe {
        (*output.as_mut_ptr()).metadata = dict;
    }
}

/// Configure and open one video encoder context. Shared by the test encode
/// and the real open so a rung is only picked with the exact options it will
/// run with.
#[cfg(not(target_arch = "wasm32"))]
mod context;
#[cfg(not(target_arch = "wasm32"))]
use context::*;
#[cfg(not(target_arch = "wasm32"))]
mod front;
#[cfg(not(target_arch = "wasm32"))]
pub mod prefix;

/// Move every ready packet from `ctx` into the container, interleaved with
/// the other stream and rescaled from the encoder's timebase to the
/// stream's (docs/impl/media-io.md pins the timebase discipline: rescale at
/// the mux boundary, never guess).
#[cfg(not(target_arch = "wasm32"))]
fn drain_packets(
    ctx: &mut AVCodecContext,
    output: &mut AVFormatContextOutput,
    stream_index: usize,
    at_eof: bool,
) -> Result<(), MediaError> {
    drain_tagged(ctx, output, stream_index, at_eof, None)
}

#[cfg(not(target_arch = "wasm32"))]
fn drain_tagged(
    ctx: &mut AVCodecContext,
    output: &mut AVFormatContextOutput,
    stream_index: usize,
    at_eof: bool,
    alpha: Option<(ImageFormat, image_alpha::ImageAlpha)>,
) -> Result<(), MediaError> {
    loop {
        match ctx.receive_packet() {
            Ok(mut packet) => {
                if let Some((format, mode)) = alpha {
                    packet = image_alpha::tagged(&packet, format, mode)?;
                }
                packet.set_stream_index(
                    i32::try_from(stream_index)
                        .map_err(|_| MediaError::Ffmpeg("stream index overflows".into()))?,
                );
                let stream_tb = output
                    .streams()
                    .get(stream_index)
                    .map(|s| s.time_base)
                    .ok_or_else(|| MediaError::Ffmpeg("output stream missing".into()))?;
                // A picture lasts one tick of its encoder's clock, and most
                // encoders leave that unsaid. Without it the file ends where
                // its last frame starts: it reads a frame short and so a
                // little fast, and an MP4 marks that frame as past the end,
                // to be decoded and thrown away.
                if packet.duration == 0 && ctx.codec_type == ffi::AVMEDIA_TYPE_VIDEO {
                    packet.set_duration(1);
                }
                packet.rescale_ts(ctx.time_base, stream_tb);
                output
                    .interleaved_write_frame(&mut packet)
                    .map_err(at("writing to the file"))?;
            }
            Err(rsmpeg::error::RsmpegError::EncoderDrainError) if !at_eof => return Ok(()),
            Err(rsmpeg::error::RsmpegError::EncoderDrainError)
            | Err(rsmpeg::error::RsmpegError::EncoderFlushedError) => return Ok(()),
            Err(e) => return Err(e.into()),
        }
    }
}

/// Name the step an FFmpeg call failed at. The code alone reads the same for a
/// bad file name, a refused header and a failed write.
#[cfg(not(target_arch = "wasm32"))]
fn at(step: &'static str) -> impl Fn(rsmpeg::error::RsmpegError) -> MediaError {
    move |e| MediaError::Ffmpeg(format!("{step}: {e}"))
}

/// Append `key = value` to an FFmpeg options dictionary (creating it on
/// first use). Keys/values with interior NULs are silently skipped — they
/// cannot come from our static tables.
#[cfg(not(target_arch = "wasm32"))]
fn dict_set(dict: Option<AVDictionary>, key: &str, value: &str) -> Option<AVDictionary> {
    let (Ok(k), Ok(v)) = (CString::new(key), CString::new(value)) else {
        return dict;
    };
    Some(match dict {
        Some(d) => d.set(&k, &v, 0),
        None => AVDictionary::new(&k, &v, 0),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

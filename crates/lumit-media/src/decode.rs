//! Exact-frame video decoding (docs/impl/media-io.md §3-§4).
//!
//! In plain terms: to show frame N, we jump to the nearest keyframe at or
//! before N (from the frame index), then decode forward, discarding frames
//! until the exact timestamp matches. "Close enough" comparisons are the
//! classic off-by-one-frame scrubbing bug — we compare pts exactly against
//! the index, which came from the same container.
//!
//! Decoding itself takes the fastest path the machine offers (§4's v1
//! baseline): the bitstream is decoded by the graphics card's fixed-function
//! video hardware when the codec and profile support it, and
//! the finished picture transferred back to ordinary memory, where the same
//! conversion the software path uses turns it into RGBA. No hardware, an
//! unsupported codec or a frame that won't come back falls back to software
//! decoding with all cores, never an error.

#[cfg(not(target_arch = "wasm32"))]
use crate::index::FrameIndex;
#[cfg(not(target_arch = "wasm32"))]
use crate::sequence::MediaSource;
#[cfg(not(target_arch = "wasm32"))]
use crate::MediaError;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avcodec::{AVCodec, AVCodecContext};
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avformat::AVFormatContextInput;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avutil::AVFrame;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::swscale::SwsContext;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::UnsafeDerefMut;

#[cfg(not(target_arch = "wasm32"))]
mod fields;
#[cfg(not(target_arch = "wasm32"))]
mod hw;
#[cfg(any(windows, target_os = "linux"))]
pub mod vulkan;
#[cfg(not(target_arch = "wasm32"))]
use fields::{field_planes, weave_planes};
#[cfg(not(target_arch = "wasm32"))]
mod scaler;
#[cfg(not(target_arch = "wasm32"))]
mod thumbnail;
#[cfg(not(target_arch = "wasm32"))]
pub use thumbnail::ThumbnailDecoder;

/// How wide a decoded frame's samples are, and what they already mean.
///
/// **In plain terms.** Most footage arrives as one byte a channel with the
/// sRGB curve baked in, and the graphics card undoes that curve on upload. A
/// few formats do not: an OpenEXR frame is float and already scene-linear, and
/// rounding it into bytes throws away both the range above white and the
/// precision a depth pass is made of. This says which of the two a frame is,
/// so the buffer beside it can stay one `Vec<u8>` either way — the bytes are
/// the same bytes, there are just four times as many of them per pixel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// Four bytes a pixel, sRGB-encoded, straight alpha. Every eight-bit
    /// source, which is nearly all of them.
    Srgb8,
    /// Sixteen bytes a pixel: four 32-bit floats, already scene-linear, so
    /// nothing decodes them on the way in. Values above 1.0 are ordinary here.
    ///
    /// Full float rather than half because a Z channel is the thing this
    /// carries: half runs out of integer precision around 2048, which is an
    /// ordinary distance in a depth pass, and a depth pass that quantises is
    /// worse than useless for the effects that read it.
    LinearF32,
}

impl PixelFormat {
    #[must_use]
    pub fn bytes_per_px(self) -> usize {
        match self {
            PixelFormat::Srgb8 => 4,
            PixelFormat::LinearF32 => 16,
        }
    }
}

/// A decoded frame as straight (non-premultiplied) RGBA.
/// Linearisation happens on the GPU per docs/06-RENDER-PIPELINE.md; this CPU
/// struct is the hand-off format for upload.
///
/// `rgba` is channel order, not sample width: [`Self::format`] says how wide
/// each of the four channels is, and a float frame carries four times the bytes.
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub format: PixelFormat,
}

/// A decoded frame as single-channel luma, at the file's own raster size.
///
/// The tracker reads nothing but brightness, and asking for RGBA to
/// throw two thirds of it away costs a full colour conversion and four times the
/// bytes on every frame of a clip. Every pixel format ffmpeg decodes has a
/// gray8 conversion, and for the planar YUV that video actually arrives in it is
/// a plane copy.
pub struct LumaFrame {
    pub width: u32,
    pub height: u32,
    /// Row-major, `width · height` long, 0..1.
    pub luma: Vec<f32>,
}

/// The browser build reads the frames the page decodes (`crate::web`).
#[cfg(target_arch = "wasm32")]
pub struct VideoDecoder(pub(crate) crate::web::frames::Video);

#[cfg(not(target_arch = "wasm32"))]
pub struct VideoDecoder {
    input: AVFormatContextInput,
    decoder: AVCodecContext,
    stream_index: i32,
    /// MP4 carries one HEVC picture per timed sample. Its decoder can omit
    /// non-reference pictures with a known PTS before the requested frame.
    skip_nonref_preroll: bool,
    index: FrameIndex,
    next_sequential: Option<usize>,
    /// The picture handed out last, with its pts. A conformed variable frame
    /// rate index names the same picture for several frames running, and the
    /// decoder has already moved past it by the second ask.
    last: Option<(i64, AVFrame)>,
    /// How many times this decoder has had to seek. Exposed by [`Self::seeks`]
    /// because seeking is the difference between realtime playback and a
    /// slideshow, and "did that need a seek?" is a far steadier thing to assert
    /// than "was that fast?".
    seeks: usize,
    /// Whether the last frame handed out came from the graphics card's video
    /// unit (docs/impl/media-io.md §4). Diagnostic. The pixels and the pts
    /// logic are identical either way.
    hardware: bool,
    /// The Vulkan reader hands the selected hardware surface to its caller.
    /// Other readers materialise the host frame their conversion paths expect.
    keep_surface: bool,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    _media_device: Option<vulkan::renderer_device::MediaDevice>,
    /// What this reads, for the software decoder that checks a device.
    src: MediaSource,
    /// The last frames copied back from the graphics card, filled again once
    /// nothing else holds them.
    spare: Vec<AVFrame>,
    /// The original's size, for a stand-in made smaller than the file it
    /// stands in for. Its frames are handed back at that size, as the probe
    /// says they are.
    own: Option<(u32, u32)>,
    /// Quarter turns clockwise every frame is handed back at, for a phone clip
    /// stored on its side ([`crate::probe::quarter_turns`]), and the stored
    /// picture's size before the turn.
    turns: u8,
    stored: (u32, u32),
    /// The numbered run this reads, with the source's own path its unreadable
    /// files are noted under. `None` for a plain file.
    run: Option<(crate::sequence::Run, std::path::PathBuf)>,
    scalers: scaler::Scalers,
}

/// How far either way a file of a run that won't read looks for one that does.
#[cfg(not(target_arch = "wasm32"))]
const FILL_REACH: usize = 30;

/// Build and open a codec context for `codec`/`par`, with a hardware device
/// attached when `device` names one and it suits the stream. A context that
/// fails to open is unusable, which is why the caller retries with a fresh
/// one in software rather than reusing this one.
#[cfg(not(target_arch = "wasm32"))]
fn open_codec_ctx(
    codec: &AVCodec,
    par: &rsmpeg::avcodec::AVCodecParameters,
    device: Option<hw::HwKind<'_>>,
) -> Result<AVCodecContext, MediaError> {
    let mut ctx = AVCodecContext::new(codec);
    ctx.apply_codecpar(par)?;
    // Library-default libav is SINGLE-threaded (unlike the ffmpeg CLI), so this
    // asks for threads: 0 for one a core, fewer where a frame is big enough
    // that a picture in flight per thread costs more than the speed is worth.
    // SAFETY: plain field write on the owned, not-yet-opened context — the
    // same pattern rsmpeg's own setters use.
    #[allow(unsafe_code)]
    unsafe {
        ctx.deref_mut().thread_count = thread_cap(par.width, par.height);
    }
    if let Some(kind) = device {
        hw::attach(codec, par, &mut ctx, kind)?;
        // Frame threading opens more pictures beyond the requested timestamp
        // before libavcodec returns it. The video engine schedules references
        // itself. Keep CPU frame threading for software and compute codecs.
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if matches!(kind, hw::HwKind::Vulkan(_))
            && matches!(par.codec_id, ffi::AV_CODEC_ID_HEVC | ffi::AV_CODEC_ID_H264)
        {
            #[allow(unsafe_code)]
            unsafe {
                ctx.deref_mut().thread_count = 1;
            }
        }
    }
    ctx.open(None)?;
    Ok(ctx)
}

/// How many decode threads a frame this size may have, or 0 to leave it to
/// libav (a thread a core, up to its own ceiling of sixteen).
///
/// Frame threading keeps a picture in flight per thread, and the hardware
/// decoder's surface pool grows by one frame per thread with it. At 8K a frame
/// is fifty megabytes, so sixteen threads cost about a gigabyte before the
/// first picture comes back, and the graphics card is no quicker for them.
/// Measured at 8K: sixty frames in 397 ms on sixteen threads, 391 ms on five,
/// and a gigabyte of working set against six hundred megabytes. Bounding the
/// pictures in flight at 256 MB leaves 1080p and 4K exactly as they were and
/// gives 8K five threads.
#[cfg(not(target_arch = "wasm32"))]
fn thread_cap(width: i32, height: i32) -> i32 {
    const BUDGET: i64 = 256 * 1024 * 1024;
    // NV12: the shape a hardware surface and an ordinary eight-bit software
    // frame both arrive in, twelve bits a pixel.
    let per_frame = i64::from(width.max(1)) * i64::from(height.max(1)) * 3 / 2;
    let cap = BUDGET / per_frame.max(1);
    // Sixteen is libav's own ceiling for automatic threading, so any cap at or
    // above it is already what asking for 0 gets.
    if cap >= 16 {
        0
    } else {
        i32::try_from(cap.max(1)).unwrap_or(1)
    }
}

/// Whether a decoder may use the graphics card's video unit. An application
/// setting, so the engine holds the live choice with no store behind it.
static HARDWARE_DECODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Allow or refuse hardware decode for every decoder opened from here on. One
/// already open carries on the way it started.
pub fn set_hardware_decode(allow: bool) {
    HARDWARE_DECODE.store(allow, std::sync::atomic::Ordering::Relaxed);
}

/// Current user preference for newly opened hardware video streams.
pub fn hardware_decode_enabled() -> bool {
    HARDWARE_DECODE.load(std::sync::atomic::Ordering::Relaxed)
}

static HARDWARE_REPORT: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// Send hardware decode's diagnostic lines to `sink`. The bridge sets it, so
/// they reach the file a bug report is asked for.
pub fn report_hardware_to(sink: fn(&str)) {
    let _ = HARDWARE_REPORT.set(sink);
}

#[cfg(not(target_arch = "wasm32"))]
impl VideoDecoder {
    pub fn open(src: impl Into<MediaSource>, index: FrameIndex) -> Result<Self, MediaError> {
        Self::open_with(src, index, hardware_decode_enabled())
    }

    /// As [`Self::open`], with hardware decode refusable. What the hw/sw
    /// agreement test pins its ground truth with.
    pub fn open_with(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        allow_hardware: bool,
    ) -> Result<Self, MediaError> {
        Self::open_platform_reader(src, index, allow_hardware, None).map(|(reader, _)| reader)
    }

    fn open_platform_reader(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        allow_hardware: bool,
        width: Option<u32>,
    ) -> Result<(Self, bool), MediaError> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        {
            let device = allow_hardware
                .then(vulkan::renderer_device::MediaDevice::for_cpu_reader)
                .flatten();
            let reference = device.as_ref().map(|d| d.reference());
            let kind = reference.as_ref().map(hw::HwKind::VulkanReadback);
            let (mut reader, reduced) = Self::open_reader(src, index, kind, width)?;
            reader._media_device = device;
            Ok((reader, reduced))
        }
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        Self::open_reader(
            src,
            index,
            allow_hardware.then_some(hw::HwKind::Platform),
            width,
        )
    }

    fn open_on(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        device: Option<hw::HwKind<'_>>,
    ) -> Result<Self, MediaError> {
        Self::open_reader(src, index, device, None).map(|(reader, _)| reader)
    }

    fn open_reader(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        device: Option<hw::HwKind<'_>>,
        thumbnail_width: Option<u32>,
    ) -> Result<(Self, bool), MediaError> {
        let src = src.into();
        // The source says how its frames are read, whoever built the index.
        let mut index = index;
        index.interpret = src.interpret;
        let mut input = crate::probe::open_input(&src)?;
        let (stream_index, time_base, par) = input
            .streams()
            .iter()
            .find(|s| s.codecpar().codec_type == ffi::AVMEDIA_TYPE_VIDEO)
            .map(|s| (s.index, s.time_base, s.codecpar().clone()))
            .ok_or(MediaError::NoStreams)?;
        let coded = (
            u32::try_from(par.width).unwrap_or(0),
            u32::try_from(par.height).unwrap_or(0),
        );
        for stream in input.streams_mut() {
            if stream.index != stream_index {
                #[allow(clippy::unnecessary_cast)]
                stream.set_discard(ffi::AVDISCARD_ALL as i32);
            }
        }
        let own = crate::probe::stand_in_size(input.metadata(), coded);
        let turns = crate::probe::quarter_turns(&par);
        let run = src.run().map(|(run, _)| (run, src.path.clone()));
        let small = thumbnail_width
            .filter(|_| {
                matches!(device, Some(hw::HwKind::Platform))
                    && src.interpret.is_plain()
                    && own.is_none()
                    && run.is_none()
            })
            .and_then(|width| thumbnail::reduced_decoder(&par, time_base, width));
        let reduced = small.is_some();
        let skip_nonref_preroll = !reduced
            && par.codec_id == ffi::AV_CODEC_ID_HEVC
            && matches!(
                par.field_order,
                ffi::AV_FIELD_UNKNOWN | ffi::AV_FIELD_PROGRESSIVE
            )
            && input
                .iformat()
                .name()
                .to_bytes()
                .split(|&b| b == b',')
                .any(|name| name == b"mov");
        let keep_surface = matches!(device, Some(hw::HwKind::Vulkan(_)));
        let decoder = match small {
            Some(decoder) => decoder,
            None => {
                let codec = AVCodec::find_decoder(par.codec_id)
                    .ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
                let alternate = match device {
                    Some(hw::HwKind::Vulkan(_) | hw::HwKind::VulkanReadback(_)) => {
                        hw::vulkan_decoder(&codec)
                    }
                    _ => None,
                };
                let preferred = alternate.as_ref().unwrap_or(&codec);
                match open_codec_ctx(preferred, &par, device) {
                    Err(_) if !keep_surface && device.is_some() => {
                        open_codec_ctx(&codec, &par, None)?
                    }
                    result => result?,
                }
            }
        };
        Ok((
            Self {
                input,
                decoder,
                stream_index,
                skip_nonref_preroll,
                index,
                next_sequential: Some(0),
                last: None,
                seeks: 0,
                hardware: false,
                keep_surface,
                #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                _media_device: None,
                own,
                turns,
                stored: own.unwrap_or(coded),
                run,
                src,
                spare: Vec::new(),
                scalers: Default::default(),
            },
            reduced,
        ))
    }

    pub fn frame_count(&self) -> usize {
        self.index.frame_count()
    }

    pub fn seeks(&self) -> usize {
        self.seeks
    }

    /// Release scratch pixel buffers while this decoder sits idle.
    pub fn let_go_of_rgba(&mut self) {
        self.scalers.let_go_of_rgba();
    }

    pub fn is_hardware(&self) -> bool {
        self.hardware
    }

    /// Decode exactly frame `n`, optionally scaled to `target_width`
    /// (aspect-preserving) — true raster downsampling for preview resolution.
    ///
    /// `n` counts the source's frames as it is interpreted
    /// (`crate::interpret`): a field, a film frame with its pulldown removed,
    /// or a later play-through are each a frame here.
    pub fn frame_rgba(
        &mut self,
        n: usize,
        target_width: Option<u32>,
    ) -> Result<DecodedFrame, MediaError> {
        if self.turns.is_multiple_of(2) {
            return Ok(turn(self.frame_stored(n, target_width)?, self.turns));
        }
        // On its side the picture's width is the stored height, so the
        // stored picture is scaled to give the height asked for.
        let (w, h) = self.stored;
        let width = target_width.map(|t| {
            u32::try_from((u64::from(t) * u64::from(w)).div_ceil(u64::from(h.max(1)))).unwrap_or(t)
        });
        Ok(turn(self.frame_stored(n, width)?, self.turns))
    }

    /// [`Self::frame_rgba`] as the file stores it, before any turn.
    fn frame_stored(
        &mut self,
        n: usize,
        target_width: Option<u32>,
    ) -> Result<DecodedFrame, MediaError> {
        use crate::interpret::{fill_field, finish, spread_field, weave, Pick};
        let it = self.index.interpret;
        if it.is_plain() {
            let frame = self.frame_exact(n)?;
            return self.convert(&frame, target_width, None);
        }
        let frame = match it.pick(n, self.index.entries.len()) {
            Pick::Whole(raw) => {
                let frame = self.frame_exact(raw)?;
                self.convert(&frame, target_width, it.pixel_aspect)?
            }
            // Fields are rows, so they are pulled apart at the file's own
            // size and only then scaled. The field's rows are lifted out of
            // the planes first and converted as a picture of their own:
            // most interlaced video stores colour at half height, a row of it
            // to each field in turn, and converting the woven frame whole
            // would give each field half of the other's colour.
            Pick::Field { frame, second } => {
                let parity = it.parity(second);
                let woven = self.frame_exact(frame)?;
                let (_, full) = scaled_size(woven.width, woven.height, None, None);
                let mut whole = match field_planes(&woven, parity) {
                    Some(half) => {
                        let field = convert_sized(&half, half.width, half.height)?;
                        spread_field(field, u32::try_from(full).unwrap_or(0), parity)
                    }
                    None => convert_rgba(&woven, None, None)?,
                };
                fill_field(&mut whole, parity, it.preserve_edges);
                fit(whole, target_width, it.pixel_aspect)
            }
            Pick::Weave { first, second } => {
                // The earlier of the two first, so the decoder only runs forward.
                let (a, b) = (first.min(second), first.max(second));
                let early = self.frame_exact(a)?;
                let late = self.frame_exact(b)?;
                let (first, second) = if first <= second {
                    (&early, &late)
                } else {
                    (&late, &early)
                };
                let parity = it.parity(false);
                // Woven in the planes, for the same reason, and then it is a
                // whole frame like any other.
                match weave_planes(first, second, parity) {
                    Some(woven) => self.convert(&woven, target_width, it.pixel_aspect)?,
                    None => {
                        let first = convert_rgba(first, None, None)?;
                        let second = convert_rgba(second, None, None)?;
                        fit(weave(&first, second, parity), target_width, it.pixel_aspect)
                    }
                }
            }
        };
        Ok(finish(frame, &it))
    }

    /// Decode exactly frame `n` as luma at the file's own raster size — the
    /// tracker's tap (docs/impl/tracking.md §1: source raster pixels, no
    /// comp scaling).
    ///
    /// Deliberately unscaled: the tracker measures sub-pixel motion in *source*
    /// pixels, and a preview-tier downsample would silently change what a
    /// solved focal length means.
    pub fn frame_luma(&mut self, n: usize) -> Result<LumaFrame, MediaError> {
        use crate::interpret::Pick;
        let it = self.index.interpret;
        // A smaller stand-in is measured at its original's size, so a track
        // made on it is in the original's pixels. A turned picture is
        // measured the way it is shown.
        if self.own.is_some() || self.turns != 0 {
            return Ok(luma_of(&self.frame_rgba(n, None)?));
        }
        if it.is_plain() {
            let frame = self.frame_exact(n)?;
            return convert_luma(&frame);
        }
        // A reading that only renumbers the file's frames, or changes what
        // their alpha or their numbers mean, has the same brightness in the
        // same place: the file's own frame is the answer, at its own size.
        if let (Pick::Whole(raw), None) = (it.pick(n, self.index.entries.len()), it.pixel_aspect) {
            let frame = self.frame_exact(raw)?;
            return convert_luma(&frame);
        }
        let frame = self.frame_rgba(n, None)?;
        Ok(luma_of(&frame))
    }

    fn convert(
        &mut self,
        frame: &AVFrame,
        target_width: Option<u32>,
        pixel_aspect: Option<(u32, u32)>,
    ) -> Result<DecodedFrame, MediaError> {
        let size = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        let (src_w, src_h) = self
            .own
            .map_or((frame.width, frame.height), |(w, h)| (size(w), size(h)));
        let (dst_w, dst_h) = scaled_size(src_w, src_h, target_width, pixel_aspect);
        self.scalers.rgba(frame, dst_w, dst_h)
    }

    /// [`Self::decode_exact`], except that a file of a numbered run that won't
    /// read, as a dropped frame of a game capture often is, draws the nearest
    /// earlier frame that does, or at the start of the run the next one.
    fn frame_exact(&mut self, n: usize) -> Result<AVFrame, MediaError> {
        let failed = match self.decode_exact(n) {
            Ok(frame) => {
                self.note_frame(n, false);
                return Ok(frame);
            }
            Err(e) => e,
        };
        let count = self.index.frame_count();
        if self.run.is_none() || n >= count {
            return Err(failed);
        }
        let earlier = (n.saturating_sub(FILL_REACH)..n).rev();
        let later = n + 1..count.min(n + 1 + FILL_REACH);
        for k in earlier.chain(later) {
            // Each try seeks first, so the frame drawn is the same however
            // the playhead got here.
            self.next_sequential = None;
            if let Ok(frame) = self.decode_exact(k) {
                self.note_frame(n, true);
                return Ok(frame);
            }
        }
        Err(failed)
    }

    fn note_frame(&self, n: usize, unreadable: bool) {
        if let Some((run, source)) = &self.run {
            crate::sequence::note_frame(source, || run.file_at(n), unreadable);
        }
    }

    /// [`Self::decode_exact_once`], tried once more in software when it fails
    /// on the graphics card. A file that is itself broken fails the same way
    /// in software, and that error is the one returned.
    fn decode_exact(&mut self, n: usize) -> Result<AVFrame, MediaError> {
        match self.decode_exact_once(n) {
            Err(e) if !self.keep_surface && !self.decoder.hw_device_ctx.is_null() => {
                self.again_in_software(n, e)
            }
            done => done,
        }
    }

    /// Decode exactly frame `n` and hand back the picture both taps convert
    /// from, hardware frames transferred to system memory and brought to the
    /// samples software gives ([`hw::to_software_layout`]).
    fn decode_exact_once(&mut self, n: usize) -> Result<AVFrame, MediaError> {
        self.decode_exact_until(n, || false)
    }

    fn decode_exact_until(
        &mut self,
        n: usize,
        interrupted: impl Fn() -> bool,
    ) -> Result<AVFrame, MediaError> {
        if interrupted() {
            return Err(MediaError::Interrupted);
        }
        let want_pts = self
            .index
            .pts_of_frame(n)
            .ok_or_else(|| MediaError::Ffmpeg(format!("frame {n} out of range")))?;

        // The same picture as last time, which the decoder cannot give twice.
        // The decoder itself has not moved, so where it reads on from is left
        // as it was.
        if let Some((pts, frame)) = &self.last {
            if *pts == want_pts {
                return Ok(frame.clone());
            }
        }

        // **Seek only when it actually saves work.** The decoder is already
        // positioned somewhere; a seek costs a backwards jump *and* a
        // `flush_buffers`, after which the frames between the keyframe and `n`
        // have to be decoded anyway. So it only pays when the keyframe is ahead
        // of where we already are — otherwise decoding forward from here is
        // strictly less work.
        //
        // **Why this matters far more than it looks.** Playing forward while
        // dropping frames — which is exactly what adaptive playback does the
        // moment it falls behind — asks for n, then n+2, then n+3, and the old
        // condition (`next_sequential != Some(n)`) called every one of those a
        // seek. Measured on 1080p60: 4.4 ms a frame decoding sequentially
        // (227 fps), 92 ms a frame when every request seeks (11 fps) — twenty
        // times slower. So the first dropped frame made decoding twenty times
        // more expensive, which dropped more frames, which seeked further. The
        // whole collapse followed from one frame arriving late.
        // A contiguous scan already knows exactly where to read. Even looking
        // up the preceding keyframe walks part of the GOP for every picture.
        let seek_key = if self.next_sequential == Some(n) {
            None
        } else {
            let key = self.index.nearest_keyframe_at_or_before(n);
            (!self.next_sequential.is_some_and(|m| key <= m && m <= n)).then_some(key)
        };
        if let Some(key) = seek_key {
            let key_pts = self
                .index
                .pts_of_frame(key)
                .ok_or_else(|| MediaError::Ffmpeg("index inconsistent".into()))?;
            self.input
                .seek(self.stream_index, key_pts, ffi::AVSEEK_FLAG_BACKWARD as i32)?;
            self.decoder.flush_buffers();
            self.next_sequential = Some(key);
            self.seeks += 1;
        }

        loop {
            let frame = self.next_decoded_frame(want_pts, &interrupted)?;
            let pts = if frame.pts != ffi::AV_NOPTS_VALUE {
                frame.pts
            } else {
                frame.best_effort_timestamp
            };
            if pts == want_pts {
                self.next_sequential = Some(n + 1);
                let frame = self.handed_out(n, frame)?;
                self.last = Some((want_pts, frame.clone()));
                return Ok(frame);
            }
            if pts > want_pts {
                return Err(MediaError::Ffmpeg(format!(
                    "seek overshot: wanted pts {want_pts}, got {pts}"
                )));
            }
        }
    }

    fn next_decoded_frame(
        &mut self,
        want_pts: i64,
        interrupted: &impl Fn() -> bool,
    ) -> Result<AVFrame, MediaError> {
        loop {
            match self.decoder.receive_frame() {
                Ok(frame) => return Ok(frame),
                Err(rsmpeg::error::RsmpegError::DecoderDrainError)
                | Err(rsmpeg::error::RsmpegError::DecoderFlushedError) => {}
                Err(e) => return Err(e.into()),
            }
            loop {
                if interrupted() {
                    // Preroll may already have skipped non-reference pictures.
                    // Re-establish the position for the next exact request.
                    self.next_sequential = None;
                    return Err(MediaError::Interrupted);
                }
                match self.input.read_packet()? {
                    Some(packet) => {
                        if packet.stream_index == self.stream_index {
                            if self.skip_nonref_preroll {
                                // send_packet captures skip_frame for this packet, including
                                // with frame threads. Compare presentation timestamps: a future
                                // reference can arrive before the B-picture the caller wants.
                                let skip =
                                    packet.pts != ffi::AV_NOPTS_VALUE && packet.pts < want_pts;
                                // SAFETY: this thread owns the codec context. Only the discard
                                // policy for the next packet is changed.
                                #[allow(unsafe_code)]
                                unsafe {
                                    self.decoder.deref_mut().skip_frame = if skip {
                                        ffi::AVDISCARD_NONREF
                                    } else {
                                        ffi::AVDISCARD_DEFAULT
                                    };
                                }
                            }
                            self.decoder.send_packet(Some(&packet))?;
                            break;
                        }
                    }
                    None => {
                        self.decoder.send_packet(None)?;
                        break;
                    }
                }
            }
        }
    }
}

/// The luma tap: the same swscale call the RGBA path makes, asking for gray8 at
/// the source's own size, then a byte-to-0..1 map.
///
/// One conversion for every pixel format rather than a fast path for planar YUV
/// and a fallback for the rest: for yuv420p — which is what the software and the
/// repacked hardware path both produce — swscale's gray8 output *is* the Y
/// plane, so the branch would buy nothing but a second thing to keep correct.
#[cfg(not(target_arch = "wasm32"))]
fn convert_luma(frame: &AVFrame) -> Result<LumaFrame, MediaError> {
    let (w, h) = (frame.width, frame.height);
    let mut sws = SwsContext::get_context(
        w,
        h,
        frame.format,
        w,
        h,
        ffi::AV_PIX_FMT_GRAY8,
        ffi::SWS_POINT,
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("gray8 context creation failed".into()))?;
    let mut out = AVFrame::new();
    out.set_width(w);
    out.set_height(h);
    out.set_format(ffi::AV_PIX_FMT_GRAY8);
    out.alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    sws.scale_frame(frame, 0, h, &mut out)?;

    let stride = usize::try_from(out.linesize[0]).unwrap_or(0);
    let width = u32::try_from(w).unwrap_or(0);
    let height = u32::try_from(h).unwrap_or(0);
    let row_bytes = width as usize;
    let buf_len = stride
        .checked_mul(height as usize)
        .ok_or_else(|| MediaError::Ffmpeg("luma frame buffer size overflow".into()))?;
    let data = unsafe_data_slice(&out, buf_len)?;
    let tight = copy_tight_rows(data, stride, row_bytes, height as usize)?;
    Ok(LumaFrame {
        width,
        height,
        luma: tight.iter().map(|v| f32::from(*v) / 255.0).collect(),
    })
}

/// Whether this pixel format carries float samples — an OpenEXR frame, and
/// anything else ffmpeg hands back as float.
///
/// Read off libav's own descriptor rather than matched against a list of
/// format constants, so a float format nobody here has heard of is still
/// recognised as one.
#[cfg(not(target_arch = "wasm32"))]
fn is_float(format: i32) -> bool {
    crate::probe::pix_fmt_flag(format, ffi::AV_PIX_FMT_FLAG_FLOAT)
}

/// A float frame packed as scene-linear 32-bit floats, keeping the range and
/// the precision the eight-bit path would have rounded away
/// (docs/impl/media-io.md §5a).
///
/// swscale has no packed float RGBA output — neither `rgbaf32le` nor
/// `rgbaf16le` is among its destinations — so the scale lands in planar
/// `gbrapf32le` and the interleave happens here. That is the same shape as the
/// encoder's own pack stage, and on the common case (an EXR with alpha)
/// swscale has no conversion to do at all, since that planar format is already
/// the decoder's own output: the samples are copied, never converted.
#[cfg(not(target_arch = "wasm32"))]
fn convert_linear_f32(frame: &AVFrame, dst_w: i32, dst_h: i32) -> Result<DecodedFrame, MediaError> {
    let src_w = frame.width;
    let src_h = frame.height;

    let mut sws = SwsContext::get_context(
        src_w,
        src_h,
        frame.format,
        dst_w,
        dst_h,
        ffi::AV_PIX_FMT_GBRAPF32LE,
        ffi::SWS_BILINEAR,
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("float swscale context creation failed".into()))?;

    let mut out = AVFrame::new();
    out.set_width(dst_w);
    out.set_height(dst_h);
    out.set_format(ffi::AV_PIX_FMT_GBRAPF32LE);
    out.alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    sws.scale_frame(frame, 0, src_h, &mut out)?;

    let width = u32::try_from(dst_w).unwrap_or(0);
    let height = u32::try_from(dst_h).unwrap_or(0);
    let height_usize = height as usize;
    let row_f32 = (width as usize).saturating_mul(4);
    // Planar GBRAP: one plane each, in that order, four bytes a sample.
    let mut planes: [Vec<u8>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (i, plane) in planes.iter_mut().enumerate() {
        let stride = usize::try_from(out.linesize[i]).unwrap_or(0);
        let buf_len = stride
            .checked_mul(height_usize)
            .ok_or_else(|| MediaError::Ffmpeg("float frame buffer size overflow".into()))?;
        let data = unsafe_plane_slice(&out, i, buf_len)?;
        *plane = copy_tight_rows(data, stride, row_f32, height_usize)?;
    }

    // G, B, R, A planes out; R, G, B, A floats in. The alpha plane is always
    // present in this format — swscale fills it opaque when the source had
    // none — so a frame with no alpha reads as fully opaque rather than as a
    // hole. Both sides are 32-bit floats, so each sample is four bytes moved,
    // not a number converted.
    let px = (width as usize).saturating_mul(height_usize);
    let mut rgba = Vec::with_capacity(px.saturating_mul(16));
    for n in 0..px {
        let at = n.saturating_mul(4);
        for plane in [&planes[2], &planes[0], &planes[1], &planes[3]] {
            rgba.extend_from_slice(plane.get(at..at + 4).unwrap_or(&[0; 4]));
        }
    }
    Ok(DecodedFrame {
        width,
        height,
        rgba,
        format: PixelFormat::LinearF32,
    })
}

/// The size a frame is converted to: `target_width` wide if that is narrower
/// than the picture, and as tall as keeps its shape. `pixel_aspect` widens (or
/// narrows) the picture first, so its pixels come out square.
pub(crate) fn scaled_size(
    src_w: i32,
    src_h: i32,
    target_width: Option<u32>,
    pixel_aspect: Option<(u32, u32)>,
) -> (i32, i32) {
    let it = crate::interpret::Interpretation {
        pixel_aspect,
        ..Default::default()
    };
    let wide = u32::try_from(src_w)
        .ok()
        .and_then(|w| i32::try_from(it.width(w)).ok())
        .unwrap_or(src_w);
    let dst_w = target_width
        .map(|w| i32::try_from(w).unwrap_or(wide))
        .unwrap_or(wide)
        .clamp(2, wide.max(2));
    // Even rows only when narrowed: at full width an odd picture keeps its last row.
    let rows = (i64::from(src_h) * i64::from(dst_w) / i64::from(wide.max(1))) as i32;
    let even = rows.max(2) & !1;
    (dst_w, if dst_w == wide { rows } else { even })
}

/// [`scaled_size`]'s answer for a frame already in hand: one whose fields
/// were pulled apart at full size and is only now made the size asked for.
pub(crate) fn fit(
    frame: DecodedFrame,
    target_width: Option<u32>,
    pixel_aspect: Option<(u32, u32)>,
) -> DecodedFrame {
    if target_width.is_none() && pixel_aspect.is_none() {
        return frame;
    }
    let (w, h) = (
        i32::try_from(frame.width).unwrap_or(i32::MAX),
        i32::try_from(frame.height).unwrap_or(i32::MAX),
    );
    let (dst_w, dst_h) = scaled_size(w, h, target_width, pixel_aspect);
    crate::interpret::resize(
        frame,
        u32::try_from(dst_w).unwrap_or(0),
        u32::try_from(dst_h).unwrap_or(0),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn turn(frame: DecodedFrame, turns: u8) -> DecodedFrame {
    let turns = turns % 4;
    if turns == 0 {
        return frame;
    }
    let (w, h) = (frame.width as usize, frame.height as usize);
    let px = frame.format.bytes_per_px();
    let (out_w, out_h) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; frame.rgba.len()];
    for (i, from) in frame.rgba.chunks_exact(px).take(w * h).enumerate() {
        let (x, y) = (i % w.max(1), i / w.max(1));
        let (to_x, to_y) = match turns {
            1 => (h - 1 - y, x),
            2 => (w - 1 - x, h - 1 - y),
            _ => (y, w - 1 - x),
        };
        let at = (to_y * out_w + to_x) * px;
        if let Some(to) = out.get_mut(at..at + px) {
            to.copy_from_slice(from);
        }
    }
    DecodedFrame {
        width: u32::try_from(out_w).unwrap_or(0),
        height: u32::try_from(out_h).unwrap_or(0),
        rgba: out,
        format: frame.format,
    }
}

/// A colour frame's brightness, 0 to 1, by the Rec. 709 weights.
pub(crate) fn luma_of(frame: &DecodedFrame) -> LumaFrame {
    let size = frame.format.bytes_per_px();
    let channel = |px: &[u8], c: usize| match frame.format {
        PixelFormat::Srgb8 => px.get(c).map_or(0.0, |v| f32::from(*v) / 255.0),
        PixelFormat::LinearF32 => px
            .get(c * 4..c * 4 + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok())
            .map_or(0.0, f32::from_le_bytes),
    };
    LumaFrame {
        width: frame.width,
        height: frame.height,
        luma: frame
            .rgba
            .chunks_exact(size)
            .map(|px| 0.2126 * channel(px, 0) + 0.7152 * channel(px, 1) + 0.0722 * channel(px, 2))
            .collect(),
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn convert_rgba(
    frame: &AVFrame,
    target_width: Option<u32>,
    pixel_aspect: Option<(u32, u32)>,
) -> Result<DecodedFrame, MediaError> {
    let (dst_w, dst_h) = scaled_size(frame.width, frame.height, target_width, pixel_aspect);
    convert_sized(frame, dst_w, dst_h)
}

#[cfg(not(target_arch = "wasm32"))]
fn convert_sized(frame: &AVFrame, dst_w: i32, dst_h: i32) -> Result<DecodedFrame, MediaError> {
    scaler::Scalers::default().rgba(frame, dst_w, dst_h)
}

/// Read the frame's first data plane as a byte slice. Kept in one place so
/// the raw-pointer handling is auditable (rsmpeg exposes planes as pointers).
#[cfg(not(target_arch = "wasm32"))]
fn unsafe_data_slice(frame: &AVFrame, len: usize) -> Result<&[u8], MediaError> {
    unsafe_plane_slice(frame, 0, len)
}

#[cfg(not(target_arch = "wasm32"))]
fn unsafe_plane_slice(frame: &AVFrame, plane: usize, len: usize) -> Result<&[u8], MediaError> {
    let Some(ptr) = frame.data.get(plane).copied().filter(|p| !p.is_null()) else {
        return Err(MediaError::Ffmpeg("decoded frame has no data plane".into()));
    };
    // SAFETY: `frame` (`out` in the two convert functions) was just filled by
    // `alloc_buffer` + `sws.scale_frame`, which allocate and write exactly
    // `linesize[plane] * height` bytes for each plane the destination format
    // has (a decoded frame, read by `scaler::yuv_to_rgba`, holds at least as
    // much); `len` is computed by the caller from those same fields, and the
    // null check above rules out both a plane index this format does not have
    // and the one case rsmpeg cannot statically guarantee.
    #[allow(unsafe_code)]
    unsafe {
        Ok(std::slice::from_raw_parts(ptr, len))
    }
}

/// Copy tight rows out of a stride-padded buffer into a packed `Vec`. A
/// well-behaved swscale output always satisfies `stride >= row_bytes` and
/// `data.len() >= stride * height`, but we never trust that with a bare
/// slice index (docs/14-ENGINEERING-RULES.md §4: no panics) — an
/// inconsistency here becomes a typed error instead of an out-of-bounds
/// read.
#[cfg(not(target_arch = "wasm32"))]
fn copy_tight_rows(
    data: &[u8],
    stride: usize,
    row_bytes: usize,
    height: usize,
) -> Result<Vec<u8>, MediaError> {
    if stride < row_bytes {
        return Err(MediaError::Ffmpeg(
            "scaled output stride smaller than one row".into(),
        ));
    }
    if data.len() < stride.saturating_mul(height) {
        return Err(MediaError::Ffmpeg("scaled output buffer too small".into()));
    }
    let mut out = Vec::with_capacity(row_bytes.saturating_mul(height));
    for row in 0..height {
        let start = row * stride;
        out.extend_from_slice(&data[start..start + row_bytes]);
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::index::build_frame_index;
    use crate::index::tests_support::{exr_fixture, fixture, EXR_FIXTURE_VALUE};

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
            interpret::Fields, interpret::Interpretation, interpret::Pulldown,
            sequence::MediaSource,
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
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture(dir.path()) else {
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
    fn hevc_seek_preroll_preserves_reordered_pictures() {
        let Some(bin) = crate::index::tests_support::ffmpeg_bin() else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("b-frames.mp4");
        let encoded = std::process::Command::new(bin)
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x96:r=24"])
            .args(["-frames:v", "96", "-c:v", "libx265", "-x265-params"])
            .arg("keyint=24:min-keyint=24:scenecut=0:bframes=4:b-adapt=0:open-gop=0:pools=1:log-level=error")
            .arg(&path)
            .output()
            .unwrap();
        if !encoded.status.success()
            && String::from_utf8_lossy(&encoded.stderr).contains("Unknown encoder")
        {
            return;
        }
        assert!(
            encoded.status.success(),
            "{}",
            String::from_utf8_lossy(&encoded.stderr)
        );
        let index = build_frame_index(&path).unwrap();
        let mut reference = VideoDecoder::open_with(&path, index.clone(), false).unwrap();
        reference.skip_nonref_preroll = false;
        let expected: Vec<_> = (0..96)
            .map(|n| frame_hash(&reference.frame_rgba(n, None).unwrap()))
            .collect();
        let mut reader = VideoDecoder::open_with(&path, index, false).unwrap();
        assert!(reader.skip_nonref_preroll);
        let packets = std::cell::Cell::new(0);
        assert!(matches!(
            reader.decode_exact_until(89, || {
                packets.set(packets.get() + 1);
                packets.get() == 5
            }),
            Err(MediaError::Interrupted)
        ));
        for n in [7, 89, 90] {
            assert_eq!(
                frame_hash(&reader.frame_rgba(n, None).unwrap()),
                expected[n]
            );
        }
        for n in (0..96).rev().chain((0..96).step_by(5)).chain(0..96) {
            assert_eq!(
                frame_hash(&reader.frame_rgba(n, None).unwrap()),
                expected[n],
                "frame {n}"
            );
        }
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
    fn a_big_frame_asks_for_fewer_decode_threads() {
        assert_eq!(thread_cap(1920, 1080), 0, "1080p keeps a thread a core");
        assert_eq!(thread_cap(3840, 2160), 0, "4K keeps a thread a core");
        assert_eq!(thread_cap(7680, 4320), 5, "8K gets five");
        assert_eq!(thread_cap(15360, 8640), 1, "16K gets one");
        assert_eq!(thread_cap(0, 0), 0);
        assert_eq!(thread_cap(-1, -1), 0);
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
}

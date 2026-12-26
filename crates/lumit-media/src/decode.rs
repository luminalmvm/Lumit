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
use crate::undated::Count;
#[cfg(not(target_arch = "wasm32"))]
use crate::MediaError;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVPacket};
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avformat::AVFormatContextInput;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::avutil::AVFrame;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::ffi;
#[cfg(not(target_arch = "wasm32"))]
use rsmpeg::UnsafeDerefMut;

#[cfg(not(target_arch = "wasm32"))]
mod damaged;
#[cfg(not(target_arch = "wasm32"))]
mod fields;
#[cfg(not(target_arch = "wasm32"))]
mod hw;
#[cfg(not(target_arch = "wasm32"))]
pub mod planes;
#[cfg(any(windows, target_os = "linux"))]
pub mod vulkan;
#[cfg(not(target_arch = "wasm32"))]
use fields::{field_planes, weave_planes};
pub mod depth;
#[cfg(not(target_arch = "wasm32"))]
mod float;
#[cfg(not(target_arch = "wasm32"))]
mod scaler;
#[cfg(not(target_arch = "wasm32"))]
pub mod thumbnail;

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
    Srgb16,
}

impl PixelFormat {
    #[must_use]
    pub fn bytes_per_px(self) -> usize {
        match self {
            PixelFormat::Srgb8 => 4,
            PixelFormat::LinearF32 => 16,
            PixelFormat::Srgb16 => 8,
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
    device: Option<std::sync::Arc<hw::Shared>>,
    stream_index: i32,
    passes_over: bool,
    index: FrameIndex,
    next_sequential: Option<usize>,
    damage: damaged::Damage,
    undated: bool,
    seek_lead: i64,
    resume_threads_at: Option<usize>,
    /// The picture handed out last, with its pts. A conformed variable frame
    /// rate index names the same picture for several frames running, and the
    /// decoder has already moved past it by the second ask.
    last: Option<(i64, AVFrame)>,
    reference_packet: Option<AVPacket>,
    /// How many times this decoder has had to seek. Exposed by [`Self::seeks`]
    /// because seeking is the difference between realtime playback and a
    /// slideshow, and "did that need a seek?" is a far steadier thing to assert
    /// than "was that fast?".
    seeks: usize,
    /// Whether the last frame handed out came from the graphics card's video
    /// unit (docs/impl/media-io.md §4). Diagnostic. The pixels and the pts
    /// logic are identical either way.
    hardware: bool,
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

#[cfg(not(target_arch = "wasm32"))]
fn open_codec_ctx(
    codec: &AVCodec,
    par: &rsmpeg::avcodec::AVCodecParameters,
    device: Option<hw::HwKind<'_>>,
    single_frame: bool,
) -> Result<(AVCodecContext, Option<std::sync::Arc<hw::Shared>>), MediaError> {
    let mut ctx = AVCodecContext::new(codec);
    ctx.apply_codecpar(par)?;
    let inline_video = cfg!(all(
        feature = "desktop-vulkan",
        any(windows, target_os = "linux")
    )) && matches!(
        device,
        Some(hw::HwKind::Vulkan(_) | hw::HwKind::Readback(Some(_)))
    ) && matches!(par.codec_id, ffi::AV_CODEC_ID_HEVC | ffi::AV_CODEC_ID_H264);
    let several =
        !single_frame && !inline_video && crate::undated::threads_keep_its_colour(par.codec_id);
    let shared = match device {
        Some(kind) => hw::attach(codec, par, &mut ctx, kind)?,
        None => None,
    };
    // A platform decoder keeps its own pictures in flight, so threads only add to them.
    let platform = shared.is_some();
    // Frame threading reads beyond the requested timestamp before libavcodec
    // returns it. The video engine schedules references itself, and a
    // single-frame reference check has no use for that lead.
    // SAFETY: this context is owned, not yet opened, and only its thread
    // count is written.
    #[allow(unsafe_code)]
    unsafe {
        ctx.deref_mut().thread_count = if several && !platform {
            thread_cap(par.width, par.height)
        } else {
            1
        };
    }
    if ctx.hw_device_ctx.is_null() && par.codec_id == ffi::AV_CODEC_ID_HEVC {
        crate::alpha::ask_for_it(&mut ctx);
    }
    ctx.open(None)
        .inspect_err(|_| hw::retire(shared.as_deref()))?;
    Ok((ctx, shared))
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
    let budget = hw::frames_in_flight();
    // NV12: the shape a hardware surface and an ordinary eight-bit software
    // frame both arrive in, twelve bits a pixel.
    let per_frame = i64::from(width.max(1)) * i64::from(height.max(1)) * 3 / 2;
    let cap = budget / per_frame.max(1);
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
        if let Some(device) = allow_hardware
            .then(vulkan::renderer_device::MediaDevice::for_cpu_reader)
            .flatten()
        {
            let reference = device.reference();
            let kind = Some(hw::HwKind::Readback(Some(&reference)));
            let (mut reader, reduced) = Self::open_reader(src, index, kind, width, false)?;
            reader._media_device = Some(device);
            return Ok((reader, reduced));
        }
        Self::open_reader(
            src,
            index,
            allow_hardware.then_some(hw::HwKind::Readback(None)),
            width,
            false,
        )
    }

    #[cfg(any(windows, target_os = "linux", test))]
    fn open_on(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        device: Option<hw::HwKind<'_>>,
    ) -> Result<Self, MediaError> {
        Self::open_reader(src, index, device, None, false).map(|(reader, _)| reader)
    }

    fn open_reader(
        src: impl Into<MediaSource>,
        index: FrameIndex,
        device: Option<hw::HwKind<'_>>,
        thumbnail_width: Option<u32>,
        single_frame: bool,
    ) -> Result<(Self, bool), MediaError> {
        let src = src.into();
        // The source says how its frames are read, whoever built the index.
        let mut index = index;
        index.interpret = src.interpret;
        let mut input = crate::known::open(&src)?;
        let (stream_index, time_base, par, codec, alpha) = crate::undated::picture(&input)
            .and_then(|at| input.streams().get(at))
            .map(|s| {
                let alpha = crate::alpha::beside_the_picture(&src, s);
                (
                    s.index,
                    s.time_base,
                    s.codecpar().clone(),
                    crate::alpha::decoder(s),
                    alpha,
                )
            })
            .ok_or(MediaError::NoStreams)?;
        let keep_surface = matches!(device, Some(hw::HwKind::Vulkan(_)));
        if alpha && keep_surface {
            return Err(MediaError::Ffmpeg(
                "the card reads no alpha kept beside the picture".into(),
            ));
        }
        let device = device.filter(|_| !alpha);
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
        let turns = crate::exif::quarter_turns(&src, &par);
        let run = src.run().map(|(run, _)| (run, src.path.clone()));
        let small = thumbnail_width
            .filter(|_| {
                matches!(device, Some(hw::HwKind::Readback(None)))
                    && src.interpret.is_plain()
                    && own.is_none()
                    && run.is_none()
            })
            .and_then(|width| thumbnail::reduced_decoder(&par, time_base, width));
        let reduced = small.is_some();
        let (decoder, shared) = match small {
            Some(decoder) => (decoder, None),
            None => {
                let codec =
                    codec.ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
                let alternate = match device {
                    Some(hw::HwKind::Vulkan(_) | hw::HwKind::Readback(Some(_))) => {
                        hw::vulkan_decoder(&codec)
                    }
                    _ => None,
                };
                let preferred = alternate.as_ref().unwrap_or(&codec);
                match open_codec_ctx(preferred, &par, device, single_frame) {
                    Err(_) if !keep_surface && device.is_some() => {
                        let platform = matches!(device, Some(hw::HwKind::Readback(Some(_))))
                            .then_some(hw::HwKind::Readback(None));
                        open_codec_ctx(&codec, &par, platform, single_frame)
                            .or_else(|_| open_codec_ctx(&codec, &par, None, single_frame))?
                    }
                    result => result?,
                }
            }
        };
        let undated = crate::undated::is_undated(&input, par.codec_id);
        let seek_lead = crate::undated::seek_lead(&input, &par, index.median_delta);
        Ok((
            Self {
                resume_threads_at: None,
                damage: Default::default(),
                undated,
                seek_lead,
                input,
                decoder,
                device: shared,
                stream_index,
                passes_over: !reduced
                    && !undated
                    && matches!(par.codec_id, ffi::AV_CODEC_ID_H264 | ffi::AV_CODEC_ID_HEVC),
                index,
                next_sequential: Some(0),
                last: None,
                reference_packet: None,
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
        use crate::interpret::{finish, Pick};
        let it = self.index.interpret;
        // A smaller stand-in is measured at its original's size, so a track
        // made on it is in the original's pixels. A turned picture is
        // measured the way it is shown.
        if self.own.is_some() || self.turns != 0 {
            return Ok(luma_of(&self.frame_rgba(n, None)?));
        }
        let brightness = |frame: &AVFrame| {
            if scaler::is_float(frame.format) {
                let read = finish(convert_rgba(frame, None, None)?, &it);
                return Ok(luma_of(&read));
            }
            scaler::convert_luma(frame)
        };
        if it.is_plain() {
            let frame = self.frame_exact(n)?;
            return brightness(&frame);
        }
        // A reading that only renumbers the file's frames, or changes what
        // their alpha or their numbers mean, has the same brightness in the
        // same place: the file's own frame is the answer, at its own size.
        if let (Pick::Whole(raw), None) = (it.pick(n, self.index.entries.len()), it.pixel_aspect) {
            let frame = self.frame_exact(raw)?;
            return brightness(&frame);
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
        match &self.run {
            Some((run, source)) => {
                crate::sequence::note_frame(source, || run.file_at(n), unreadable);
            }
            None => self.note_lost(n),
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
    fn walk_to(
        &mut self,
        n: usize,
        interrupted: &impl Fn() -> bool,
    ) -> Result<Option<AVFrame>, MediaError> {
        let want_pts = self
            .index
            .pts_of_frame(n)
            .ok_or_else(|| MediaError::Ffmpeg(format!("frame {n} out of range")))?;

        // The same picture as last time, which the decoder cannot give twice.
        // The decoder itself has not moved, so where it reads on from is left
        // as it was.
        if let Some((pts, frame)) = &self.last {
            if *pts == want_pts {
                return Ok(Some(frame.clone()));
            }
        }

        #[cfg(windows)]
        self.detach_if_moved()?;
        let key = self.sound_keyframe(n);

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
        let need_seek = match self.next_sequential {
            Some(m) if m == n => false,
            Some(m) if m <= n && key <= m => false,
            _ => true,
        };
        let mut restart = false;
        if self.run.is_some() && self.decoder.codec_id == ffi::AV_CODEC_ID_PNG {
            if need_seek {
                if self.decoder.thread_count > 1 {
                    self.reopen(None, true)?;
                }
                self.resume_threads_at = n.checked_add(8);
            } else if self.resume_threads_at == Some(n) {
                self.resume_threads_at = None;
                self.reopen(None, false)?;
                restart = true;
            }
        }
        if need_seek || restart {
            let key_pts = self
                .index
                .pts_of_frame(key)
                .ok_or_else(|| MediaError::Ffmpeg("index inconsistent".into()))?;
            let target = (key_pts - self.seek_lead).max(key_pts.min(0));
            if !self.seek_to(key, target)? {
                return Ok(None);
            }
            self.decoder.flush_buffers();
            self.reference_packet = None;
            self.next_sequential = Some(key);
            self.seeks += 1;
            self.damage.sought();
        }

        let mut may_be_leftover = need_seek || restart;
        let mut walk = damaged::Walk::new(may_be_leftover);
        let from = self.next_sequential.filter(|_| self.undated);
        let mut arriving = Count::new(&self.index, from, may_be_leftover);
        loop {
            let frame = match self.next_decoded_frame(want_pts, interrupted) {
                Ok(frame) => frame,
                Err(MediaError::Interrupted) => return Err(MediaError::Interrupted),
                Err(_) if self.stop_passing_over() => return Ok(None),
                Err(e) => return self.past_damage(n, key, walk, Err(e)),
            };
            let leftover = std::mem::take(&mut may_be_leftover);
            let counted = arriving.next(&self.index);
            let pts = if frame.pts != ffi::AV_NOPTS_VALUE {
                frame.pts
            } else {
                counted.unwrap_or(frame.best_effort_timestamp)
            };
            if self.missed_keyframe(key, &mut walk, pts) {
                return Ok(None);
            }
            if pts == want_pts {
                self.next_sequential = Some(n + 1);
                let frame = self.handed_out(n, frame)?;
                self.last = Some((want_pts, frame.clone()));
                self.damage.stood_in = false;
                return Ok(Some(frame));
            }
            if pts > want_pts {
                if leftover {
                    walk.dropped = Some((pts, frame));
                    continue;
                }
                if self.stop_passing_over() {
                    return Ok(None);
                }
                return self.past_damage(n, key, walk, Ok((pts, frame)));
            }
            if self.decoder.hw_device_ctx.is_null() {
                walk.before = Some(frame);
            }
        }
    }

    fn stop_passing_over(&mut self) -> bool {
        let was = std::mem::take(&mut self.passes_over);
        if was {
            self.next_sequential = None;
        }
        was
    }

    /// Don't decode a picture nobody will see that no other is built from.
    fn pass_over(&mut self, pts: i64, want_pts: i64) {
        let unseen = pts != ffi::AV_NOPTS_VALUE && pts < want_pts;
        // SAFETY: a plain field write. libav hands it to its threads with each packet.
        #[allow(unsafe_code)]
        unsafe {
            self.decoder.deref_mut().skip_frame = if unseen && self.passes_over {
                ffi::AVDISCARD_NONREF
            } else {
                ffi::AVDISCARD_DEFAULT
            };
        }
    }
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
    if turns == 0 {
        return frame;
    }
    let mirrored = turns >= crate::probe::MIRRORED;
    let turns = turns % 4;
    let (w, h) = (frame.width as usize, frame.height as usize);
    let px = frame.format.bytes_per_px();
    let (out_w, out_h) = if turns % 2 == 1 { (h, w) } else { (w, h) };
    let mut out = vec![0u8; frame.rgba.len()];
    for (i, from) in frame.rgba.chunks_exact(px).take(w * h).enumerate() {
        let (x, y) = (i % w.max(1), i / w.max(1));
        let x = if mirrored { w - 1 - x } else { x };
        let (to_x, to_y) = match turns {
            0 => (x, y),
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
            .map_or(0.0, |b| depth::encoded(f32::from_le_bytes(b))),
        PixelFormat::Srgb16 => px
            .get(c * 2..c * 2 + 2)
            .and_then(|b| <[u8; 2]>::try_from(b).ok())
            .map_or(0.0, |b| f32::from(u16::from_le_bytes(b)) / 65535.0),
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
mod tests;

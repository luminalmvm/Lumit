//! Hardware decode: the device a decoder is given, the frames it hands back
//! brought to the layout software decoding gives, and the step back to
//! software when either goes wrong. Runs on the decode thread that owns the
//! decoder.

use super::scaler::Scalers;
use super::{open_codec_ctx, VideoDecoder};
use crate::MediaError;
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters};
use rsmpeg::avutil::{AVFrame, AVHWDeviceContext};
use rsmpeg::ffi;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone)]
pub(super) enum HwKind {
    /// The platform's own: D3D11VA on Windows, CUDA or VA-API on Linux, VideoToolbox on macOS.
    Platform,
    #[cfg(windows)]
    Private(Option<u32>),
    #[cfg(windows)]
    Adapter(fn() -> Option<u32>),
    #[cfg(lumit_ffmpeg_vulkan)]
    Video(Arc<lumit_gpu::video::VideoDevice>, fn() -> Option<u32>),
    /// CUDA on its own, so the shared path can be tried on a Windows machine.
    #[cfg(test)]
    Cuda,
}

/// Give `ctx` a hardware device when one suits this stream. libav's own
/// format negotiation then picks the hardware path, and falls back to
/// software by itself when the device cannot take the stream. Nothing
/// suitable leaves the context for software; never an error.
pub(super) fn attach(
    codec: &AVCodec,
    par: &AVCodecParameters,
    ctx: &mut AVCodecContext,
    kind: HwKind,
) -> Option<Arc<Shared>> {
    let av1 = (par.codec_id == ffi::AV_CODEC_ID_AV1 && cfg!(not(target_os = "macos")))
        .then(|| AVCodec::find_decoder_by_name(c"av1"))
        .flatten();
    let fits = |device| suits(av1.as_deref().unwrap_or(codec), par, device);
    let device = match kind {
        HwKind::Platform => platform_device(fits),
        #[cfg(windows)]
        HwKind::Private(adapter) => d3d11_device(adapter),
        #[cfg(windows)]
        HwKind::Adapter(adapter) => windows_device(fits, Some(adapter)),
        #[cfg(lumit_ffmpeg_vulkan)]
        HwKind::Video(device, adapter) => {
            let video = fits(ffi::AV_HWDEVICE_TYPE_VULKAN)
                .then(|| super::video::context(device, par))
                .flatten();
            video.or_else(|| windows_device(fits, Some(adapter)))
        }
        #[cfg(test)]
        HwKind::Cuda => {
            let cuda = ffi::AV_HWDEVICE_TYPE_CUDA;
            fits(cuda).then_some(())?;
            Some(Shared::new(
                AVHWDeviceContext::create(cuda, None, None, 0).ok()?,
                cuda,
            ))
        }
    }?;
    let native = match &av1 {
        Some(av1) => {
            let mut native = AVCodecContext::new(av1);
            native.apply_codecpar(par).ok()?;
            Some(native)
        }
        None => None,
    };
    #[allow(unsafe_code)]
    unsafe {
        use rsmpeg::UnsafeDerefMut;
        let reference = ffi::av_buffer_ref(device.ctx.as_ptr());
        if reference.is_null() {
            return None;
        }
        if let Some(native) = native {
            *ctx = native;
        }
        let raw = ctx.deref_mut();
        raw.hw_device_ctx = reference;
        #[cfg(lumit_ffmpeg_vulkan)]
        if device.video.is_some() {
            raw.get_format = Some(super::video::pick);
            raw.thread_type = 0;
        }
    }
    Some(device)
}

const POOL_SURFACES: u64 = 20;

thread_local! {
    static IN_FLIGHT: std::cell::Cell<i64> = const { std::cell::Cell::new(256 << 20) };
}

pub(super) fn frames_in_flight() -> i64 {
    IN_FLIGHT.get()
}

impl VideoDecoder {
    pub fn open_lean(
        src: impl Into<crate::sequence::MediaSource>,
        index: crate::index::FrameIndex,
        in_flight: i64,
    ) -> Result<Self, MediaError> {
        let usual = IN_FLIGHT.replace(in_flight);
        let opened = Self::open_with(src, index, false);
        IN_FLIGHT.set(usual);
        opened
    }

    fn frame_bytes(&self) -> u64 {
        let side = |v: i32| u64::try_from(v).unwrap_or(0);
        let depth = if self.decoder.bits_per_raw_sample > 8 {
            2
        } else {
            1
        };
        side(self.decoder.width) * side(self.decoder.height) * 3 / 2 * depth
    }

    #[must_use]
    pub fn card_bytes(&self) -> u64 {
        if self.decoder.hw_device_ctx.is_null() {
            return 0;
        }
        POOL_SURFACES * self.frame_bytes()
    }

    #[must_use]
    pub fn host_bytes(&self) -> u64 {
        if !self.decoder.hw_device_ctx.is_null() {
            return 0;
        }
        let held = self.decoder.refs.max(1) + self.decoder.thread_count.max(1) + 2;
        u64::try_from(held).unwrap_or(0) * self.frame_bytes()
    }
}

#[cfg(windows)]
fn platform_device(fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    windows_device(fits, None)
}

#[cfg(windows)]
fn windows_device(
    fits: impl Fn(ffi::AVHWDeviceType) -> bool,
    resolve: Option<fn() -> Option<u32>>,
) -> Option<Arc<Shared>> {
    use std::sync::{atomic::Ordering, Weak};
    thread_local! {
        static DEVICE: std::cell::RefCell<Weak<Shared>> = const { std::cell::RefCell::new(Weak::new()) };
    }
    let kind = ffi::AV_HWDEVICE_TYPE_D3D11VA;
    if !fits(kind) {
        return None;
    }
    let adapter = match resolve {
        Some(find) => Some(find()?),
        None => None,
    };
    if let Some(device) = DEVICE
        .with_borrow(Weak::upgrade)
        .filter(|d| d.adapter == adapter && !d.retired.load(Ordering::Acquire))
    {
        return Some(device);
    }
    let mut device = d3d11_device(adapter)?;
    Arc::get_mut(&mut device)?.owner = Some(std::thread::current().id());
    DEVICE.set(Arc::downgrade(&device));
    Some(device)
}

#[cfg(windows)]
fn d3d11_device(adapter: Option<u32>) -> Option<Arc<Shared>> {
    let kind = ffi::AV_HWDEVICE_TYPE_D3D11VA;
    let name = adapter
        .map(|id| std::ffi::CString::new(id.to_string()))
        .transpose()
        .ok()?;
    let ctx = AVHWDeviceContext::create(kind, name.as_deref(), None, 0).ok()?;
    let mut device = Shared::new(ctx, kind);
    Arc::get_mut(&mut device)?.adapter = adapter;
    Some(device)
}

pub(super) fn retire(_device: Option<&Shared>) {
    #[cfg(windows)]
    if let Some(device) = _device {
        device
            .retired
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

/// One device every decoder shares, found the first time one asks.
#[cfg(target_os = "linux")]
fn platform_device(fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    // Found outside the cell, so no lock is held while a driver loads. Two
    // decoders opening at once may each look once.
    let found = match SHARED.get() {
        Some(found) => found,
        None => {
            let _ = SHARED.set(find_device());
            SHARED.get()?
        }
    };
    let device = found.as_ref()?;
    // A new reference for the decoder, which frees it when it closes.
    fits(device.kind).then(|| Arc::clone(device))
}

#[cfg(target_os = "macos")]
fn platform_device(fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    let kind = ffi::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    fits(kind).then_some(())?;
    let ctx = AVHWDeviceContext::create(kind, None, None, 0).ok()?;
    Some(Shared::new(ctx, kind))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_device(_fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    None
}

/// The device found, or `None` for none, kept for the rest of the run.
#[cfg(target_os = "linux")]
static SHARED: std::sync::OnceLock<Option<Arc<Shared>>> = std::sync::OnceLock::new();

pub(super) struct Shared {
    ctx: rsmpeg::avutil::AVBufferRef,
    #[cfg(lumit_ffmpeg_vulkan)]
    pub(super) video: Option<Arc<lumit_gpu::video::VideoDevice>>,
    kind: ffi::AVHWDeviceType,
    #[cfg(windows)]
    retired: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    owner: Option<std::thread::ThreadId>,
    #[cfg(windows)]
    adapter: Option<u32>,
}

#[cfg(any(windows, target_os = "linux", target_os = "macos", test))]
impl Shared {
    fn new(ctx: AVHWDeviceContext, kind: ffi::AVHWDeviceType) -> Arc<Self> {
        Self::from_buffer(ctx.into_inner(), kind)
    }

    pub(super) fn from_buffer(
        ctx: rsmpeg::avutil::AVBufferRef,
        kind: ffi::AVHWDeviceType,
    ) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            #[cfg(lumit_ffmpeg_vulkan)]
            video: None,
            kind,
            #[cfg(windows)]
            retired: std::sync::atomic::AtomicBool::new(false),
            #[cfg(windows)]
            owner: None,
            #[cfg(windows)]
            adapter: None,
        })
    }
}

// SAFETY: the device is only reached through `&`, and the one call made
// through it is `av_buffer_ref`, whose count is atomic. libav serializes
// access to the D3D11 device context and supports shared CUDA and VA-API.
#[allow(unsafe_code)]
unsafe impl Sync for Shared {}

/// CUDA, or else VA-API on the first render node that opens. Asked only once
/// hardware decode is on, so with it off no driver is touched. Each library
/// is opened by hand first: FFmpeg's Linux build reaches libva and libdrm
/// through stubs that end the process when one is missing, and the video
/// half of the NVIDIA driver is often a package of its own.
#[cfg(target_os = "linux")]
fn find_device() -> Option<Arc<Shared>> {
    let mut why = Vec::new();
    let cuda = ffi::AV_HWDEVICE_TYPE_CUDA;
    say("hardware decode: trying cuda");
    match crate::vaapi::loads(&["libcuda.so.1", "libnvcuvid.so.1"]) {
        Ok(()) => match AVHWDeviceContext::create(cuda, None, None, 0) {
            Ok(device) => {
                say("hardware decode: cuda");
                return Some(Shared::new(device, cuda));
            }
            Err(e) => why.push(format!("cuda: {e}")),
        },
        Err(e) => why.push(e),
    }
    let vaapi = ffi::AV_HWDEVICE_TYPE_VAAPI;
    say("hardware decode: trying vaapi");
    match crate::vaapi::libva_loads() {
        Ok(()) => {
            // Only the render node, so FFmpeg never falls back to libva's X11 half.
            let drm = rsmpeg::avutil::AVDictionary::new(c"connection_type", c"drm", 0);
            let found = (128..192).find_map(|n| {
                let node = format!("/dev/dri/renderD{n}");
                if !std::path::Path::new(&node).exists() {
                    return None;
                }
                let path = std::ffi::CString::new(node.clone()).ok()?;
                let device = AVHWDeviceContext::create(vaapi, Some(&path), Some(&drm), 0).ok()?;
                Some((Shared::new(device, vaapi), node))
            });
            if let Some((shared, node)) = found {
                say(&format!("hardware decode: vaapi ({node})"));
                return Some(shared);
            }
            why.push("vaapi: no render node opened".into());
        }
        Err(e) => why.push(e.to_string()),
    }
    say(&format!("hardware decode: none ({})", why.join("; ")));
    None
}

fn say(line: &str) {
    if let Some(sink) = super::HARDWARE_REPORT.get() {
        sink(line);
    }
}

/// [`say`], once for each line. Capped, since an error can name a frame.
fn say_once(line: String) {
    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let new = {
        let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
        let new = said.len() < 32 && !said.contains(&line);
        if new {
            said.push(line.clone());
        }
        new
    };
    if new {
        say(&line);
    }
}

fn kind_name((device, codec, format): Kind) -> String {
    let device = rsmpeg::avutil::hwdevice_get_type_name(device).map(|n| n.to_string_lossy());
    let codec = AVCodec::find_decoder(codec).map(|c| c.name().to_string_lossy().into_owned());
    let format = rsmpeg::avutil::get_pix_fmt_name(format).map(|n| n.to_string_lossy());
    format!(
        "{} {} {}",
        device.unwrap_or_default(),
        codec.unwrap_or_default(),
        format.unwrap_or_default()
    )
}

/// Whether a device of this type is offered the stream: a layout it can hand
/// back exactly as software would, a codec it decodes, and no check this run
/// that found it wrong for this kind of stream.
fn suits(codec: &AVCodec, par: &AVCodecParameters, device: ffi::AVHWDeviceType) -> bool {
    // The enum is an `i32` where C enums are signed and a `u32` where they
    // are not, so the cast is needed on some targets and flagged on the rest.
    #[allow(clippy::unnecessary_cast)]
    let by_device = ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32;
    allowed(device, par.format)
        && verdict((device, par.codec_id, par.format)) != Some(false)
        && (0..)
            .map_while(|i| codec.hw_config(i))
            .any(|c| c.device_type == device && c.methods & by_device != 0)
}

/// The software layouts a device may decode. Only CUDA takes 4:2:2, as the others hand it
/// back packed. VideoToolbox takes only ten-bit, as eight-bit measured slower than software.
fn allowed(device: ffi::AVHWDeviceType, format: ffi::AVPixelFormat) -> bool {
    use ffi::{
        AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUV420P10LE, AV_PIX_FMT_YUV422P, AV_PIX_FMT_YUV422P10LE,
        AV_PIX_FMT_YUVJ420P, AV_PIX_FMT_YUVJ422P,
    };
    if device == ffi::AV_HWDEVICE_TYPE_VIDEOTOOLBOX {
        return format == AV_PIX_FMT_YUV420P10LE;
    }
    let four_two_two = [
        AV_PIX_FMT_YUV422P,
        AV_PIX_FMT_YUVJ422P,
        AV_PIX_FMT_YUV422P10LE,
    ];
    [
        AV_PIX_FMT_YUV420P,
        AV_PIX_FMT_YUVJ420P,
        AV_PIX_FMT_YUV420P10LE,
    ]
    .contains(&format)
        || (device == ffi::AV_HWDEVICE_TYPE_CUDA && four_two_two.contains(&format))
}

type Kind = (ffi::AVHWDeviceType, ffi::AVCodecID, ffi::AVPixelFormat);

/// What the check against software found for each kind of stream, for the
/// rest of the run. A handful of entries: one a device, codec and layout.
static VERDICTS: Mutex<Vec<(Kind, bool)>> = Mutex::new(Vec::new());

fn verdict(kind: Kind) -> Option<bool> {
    let list = VERDICTS.lock().unwrap_or_else(PoisonError::into_inner);
    list.iter().find(|(k, _)| *k == kind).map(|(_, good)| *good)
}

fn judge(kind: Kind, good: bool) {
    let mut list = VERDICTS.lock().unwrap_or_else(PoisonError::into_inner);
    match list.iter_mut().find(|(k, _)| *k == kind) {
        Some(entry) => entry.1 = good,
        None => list.push((kind, good)),
    }
}

fn unchecked(device: ffi::AVHWDeviceType, codec: ffi::AVCodecID) -> bool {
    device == ffi::AV_HWDEVICE_TYPE_D3D11VA && codec != ffi::AV_CODEC_ID_AV1
}

fn surface_format(frame: &AVFrame) -> Option<ffi::AVPixelFormat> {
    // SAFETY: a hardware frame's frames context is an AVBufferRef whose data
    // is the AVHWFramesContext libav made with it. Both live as long as the
    // frame, which is borrowed here, and only the format is read.
    #[allow(unsafe_code)]
    unsafe {
        frame
            .hw_frames_ctx
            .as_ref()?
            .data
            .cast::<ffi::AVHWFramesContext>()
            .as_ref()
            .map(|c| c.sw_format)
    }
}

impl VideoDecoder {
    /// A decoded frame as it is handed out. One the graphics card decoded is
    /// copied back and repacked into the layout software decoding gives, and
    /// the first of its kind is checked against software.
    pub(super) fn handed_out(&mut self, n: usize, frame: AVFrame) -> Result<AVFrame, MediaError> {
        self.hardware = !frame.hw_frames_ctx.is_null();
        if !self.hardware {
            retire(self.device.as_deref());
            return Ok(frame);
        }
        #[cfg(lumit_ffmpeg_vulkan)]
        if frame.format == ffi::AV_PIX_FMT_VULKAN {
            return Ok(frame);
        }
        self.download(n, frame)
    }

    pub(super) fn download(&mut self, n: usize, frame: AVFrame) -> Result<AVFrame, MediaError> {
        // A copy nobody holds any more is filled again: a fresh 4K frame's
        // allocation and first touch were half the transfer's time.
        let format = surface_format(&frame);
        let free = self.spare.iter().position(|f| {
            (f.width, f.height, Some(f.format)) == (frame.width, frame.height, format)
                && f.is_writable().unwrap_or(false)
        });
        let mut sw = free.map_or_else(AVFrame::new, |i| self.spare.swap_remove(i));
        sw.hwframe_transfer_data(&frame)
            .map_err(|e| MediaError::Ffmpeg(format!("hw frame transfer: {e}")))?;
        // The transfer copies the planes only. What the file says about its
        // colour, which the RGBA tap reads, comes from the decoded frame.
        // SAFETY: both frames are valid and ours. The reused frame's side
        // data and metadata are freed first, so they never pile up, and the
        // copy takes plain fields and side data, never the planes.
        #[allow(unsafe_code)]
        unsafe {
            let to = sw.as_mut_ptr();
            ffi::av_frame_side_data_free(&mut (*to).side_data, &mut (*to).nb_side_data);
            ffi::av_dict_free(&mut (*to).metadata);
            ffi::av_frame_copy_props(to, frame.as_ptr());
        }
        let frame = to_software_layout(&sw, self.decoder.sw_pix_fmt, &mut self.scalers)?;
        // Two kept: the last frame handed out is still held by `last`.
        self.spare.push(sw);
        if self.spare.len() > 2 {
            self.spare.remove(0);
        }
        self.check_once(n, &frame)?;
        Ok(frame)
    }

    /// The first frame of each kind a device other than D3D11VA hands out, and
    /// the first of AV1 on any, is decoded again in software and compared, at
    /// a keyframe so the check costs one frame. A device that disagrees is not
    /// offered that kind of stream again this run, and a decoder already open
    /// on it steps back to software on its next frame.
    fn check_once(&self, n: usize, frame: &AVFrame) -> Result<(), MediaError> {
        let Some(device) = self.device.as_ref().map(|d| d.kind) else {
            return Ok(());
        };
        let kind = (device, self.decoder.codec_id, self.decoder.sw_pix_fmt);
        if unchecked(device, kind.1) {
            return Ok(());
        }
        #[cfg(lumit_ffmpeg_vulkan)]
        let verify = device == ffi::AV_HWDEVICE_TYPE_VULKAN && !self.video_verified;
        #[cfg(not(lumit_ffmpeg_vulkan))]
        let verify = false;
        match verdict(kind) {
            Some(true) if !verify => return Ok(()),
            Some(false) => {
                return Err(MediaError::Ffmpeg(
                    "hardware frame differs from software".into(),
                ))
            }
            Some(true) | None => {}
        }
        if self.index.nearest_keyframe_at_or_before(n) != n {
            return Ok(());
        }
        // Software that cannot read the frame either leaves nothing to judge.
        let theirs = match Self::open_with(self.src.clone(), self.index.clone(), false)
            .and_then(|mut software| software.decode_exact(n))
        {
            Ok(frame) => frame,
            Err(e) if verify => return Err(e),
            Err(_) => return Ok(()),
        };
        // A ten-bit frame kept semi-planar is compared in software's layout.
        let planar = (frame.format != theirs.format)
            .then(|| Scalers::default().repack(frame, theirs.format).ok())
            .flatten();
        let agrees = same_samples(planar.as_ref().unwrap_or(frame), &theirs);
        judge(kind, agrees);
        let said = if agrees {
            "agrees"
        } else {
            "disagrees, using software"
        };
        say(&format!("hardware decode: {} {said}", kind_name(kind)));
        if agrees {
            Ok(())
        } else {
            Err(MediaError::Ffmpeg(
                "hardware frame differs from software".into(),
            ))
        }
    }

    /// Frame `n` again in software, after `err` on the graphics card. The
    /// decoder stays in software from here on, and a kind of stream that
    /// failed on the card but reads in software is not offered to it again.
    pub(super) fn again_in_software(
        &mut self,
        n: usize,
        err: MediaError,
    ) -> Result<AVFrame, MediaError> {
        // A frame the index does not have is not the card's doing.
        if self.index.pts_of_frame(n).is_none() {
            return Err(err);
        }
        let device = self.device.as_ref().map(|d| d.kind);
        let kind = (self.decoder.codec_id, self.decoder.sw_pix_fmt);
        retire(self.device.as_deref());
        self.reopen(None, false)?;
        say_once(format!("hardware decode: dropped to software: {err}"));
        let frame = self.decode_exact_once(n)?;
        let read = !self.damage.stood_in;
        if let Some(device) = device.filter(|d| read && !unchecked(*d, kind.0)) {
            let kind = (device, kind.0, kind.1);
            if verdict(kind) != Some(false) {
                judge(kind, false);
            }
        }
        Ok(frame)
    }

    #[cfg(windows)]
    pub(super) fn detach_if_moved(&mut self) -> Result<(), MediaError> {
        let here = std::thread::current().id();
        let Some(device) = self
            .device
            .as_ref()
            .filter(|d| d.owner.is_some_and(|owner| owner != here))
        else {
            return Ok(());
        };
        if Arc::strong_count(device) == 1 {
            retire(Some(device));
            return Ok(());
        }
        let adapter = device.adapter;
        self.reopen(Some(HwKind::Private(adapter)), false)
    }

    pub(super) fn reopen(
        &mut self,
        kind: Option<HwKind>,
        single_frame: bool,
    ) -> Result<(), MediaError> {
        let (par, codec) = self
            .input
            .streams()
            .iter()
            .find(|s| s.index == self.stream_index)
            .map(|s| (s.codecpar().clone(), crate::alpha::decoder(s)))
            .ok_or(MediaError::NoStreams)?;
        let codec = codec.ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
        (self.decoder, self.device) = open_codec_ctx(&codec, &par, kind, single_frame)?;
        self.next_sequential = None;
        self.last = None;
        self.spare.clear();
        self.hardware = false;
        Ok(())
    }
}

/// A frame copied back from the graphics card, holding exactly the samples
/// software decoding gives for this stream, `sw_pix_fmt`, so the shared RGBA
/// conversion treats both paths alike. Eight-bit frames are repacked into
/// software's planar layout: swscale's NV12 and yuv420p conversions
/// interpolate chroma differently (measured: 9% of bytes off, up to 161, on a
/// test pattern's edges). Ten-bit P010 and P210 are kept as they are: their
/// RGBA at every size, their luma and their fields measured byte for byte the
/// same as the planar layout's, and the repack cost more than the transfer.
/// Anything else is refused: a 4:2:0 surface for a 4:2:2 stream, eight bits
/// for ten, sixteen, or a packed layout.
pub(super) fn to_software_layout(
    sw: &AVFrame,
    sw_pix_fmt: ffi::AVPixelFormat,
    scalers: &mut Scalers,
) -> Result<AVFrame, MediaError> {
    // The J layouts are the same samples, labelled full range.
    let plain = match sw_pix_fmt {
        ffi::AV_PIX_FMT_YUVJ420P => ffi::AV_PIX_FMT_YUV420P,
        ffi::AV_PIX_FMT_YUVJ422P => ffi::AV_PIX_FMT_YUV422P,
        other => other,
    };
    let planar = match sw.format {
        ffi::AV_PIX_FMT_NV12 => ffi::AV_PIX_FMT_YUV420P,
        ffi::AV_PIX_FMT_NV16 => ffi::AV_PIX_FMT_YUV422P,
        ffi::AV_PIX_FMT_P010LE => ffi::AV_PIX_FMT_YUV420P10LE,
        ffi::AV_PIX_FMT_P210LE => ffi::AV_PIX_FMT_YUV422P10LE,
        other => other,
    };
    if planar != plain {
        let name = |f| rsmpeg::avutil::get_pix_fmt_name(f).map(|n| n.to_string_lossy());
        return Err(MediaError::Ffmpeg(format!(
            "hardware frame is {:?}, software gives {:?}",
            name(sw.format),
            name(sw_pix_fmt)
        )));
    }
    let mut out = match sw.format {
        ffi::AV_PIX_FMT_P010LE | ffi::AV_PIX_FMT_P210LE => return Ok(sw.clone()),
        f if f == plain => sw.clone(),
        _ => scalers.repack(sw, plain)?,
    };
    out.set_format(sw_pix_fmt);
    Ok(out)
}

/// Whether two frames hold the same samples, give or take one: the slack a
/// driver's rounding is allowed.
fn same_samples(a: &AVFrame, b: &AVFrame) -> bool {
    if (a.format, a.width, a.height) != (b.format, b.width, b.height) {
        return false;
    }
    let (Some(x), Some(y)) = (flat(a), flat(b)) else {
        return false;
    };
    let ten_bit = [ffi::AV_PIX_FMT_YUV420P10LE, ffi::AV_PIX_FMT_YUV422P10LE].contains(&a.format);
    if ten_bit {
        let sample = |s: &[u8]| <[u8; 2]>::try_from(s).map_or(0, u16::from_le_bytes);
        x.chunks_exact(2)
            .zip(y.chunks_exact(2))
            .all(|(p, q)| sample(p).abs_diff(sample(q)) <= 1)
    } else {
        x.iter().zip(&y).all(|(p, q)| p.abs_diff(*q) <= 1)
    }
}

fn flat(frame: &AVFrame) -> Option<Vec<u8>> {
    let mut out = vec![0; frame.image_get_buffer_size(1).ok()?];
    frame.image_copy_to_buffer(&mut out, 1).ok()?;
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::index::build_frame_index;
    use crate::index::tests_support::fixture_as;

    /// Hardware decode is an implementation detail, never a look: the frames
    /// a device hands back must match the software decoder's. H.264 decoding
    /// is bit-exact by spec, so the two only differ if the transfer or the
    /// repack is wrong; a byte of slack per channel forgives a driver's
    /// chroma rounding without letting a real defect through. Tried on the
    /// platform's device and on CUDA, in 4:2:0 at both depths and ten-bit 4:2:2.
    /// Skips where there is no hardware or no ffmpeg CLI, where the
    /// fallback is the software path.
    fn on_card(
        ctx: &lumit_gpu::GpuContext,
        yuv: &super::super::planes::YuvFrame,
        expected: &[u8],
    ) -> bool {
        let [grey, ky, oy, rv, gu, gv, bu] = yuv.matrix;
        let size = wgpu::Extent3d {
            width: yuv.width,
            height: yuv.height,
            depth_or_array_layers: 1,
        };
        let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if yuv.wide {
                wgpu::TextureFormat::Rgba16Float
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let planes = lumit_gpu::yuv::YuvPlanes {
            width: yuv.width,
            height: yuv.height,
            across: yuv.across,
            down: yuv.down,
            wide: yuv.wide,
            planes: [&yuv.planes[0], &yuv.planes[1], &yuv.planes[2]],
            matrix: lumit_gpu::yuv::YuvMatrix {
                grey,
                ky,
                oy,
                rv,
                gu,
                gv,
                bu,
            },
        };
        let engine = lumit_gpu::yuv::YuvEngine::new(ctx);
        let view = target.create_view(&Default::default());
        #[cfg(lumit_ffmpeg_vulkan)]
        if let Some(video) = &yuv.video {
            assert!(engine.convert_video(ctx, &planes, &view, video));
        } else {
            engine.convert(ctx, &planes, &view);
        }
        #[cfg(not(lumit_ffmpeg_vulkan))]
        engine.convert(ctx, &planes, &view);
        if yuv.wide {
            let actual = lumit_gpu::ColourEngine::new(ctx)
                .readback_linear_f32(ctx, &target)
                .unwrap();
            let expected = super::super::depth::linear_f32_of(expected);
            actual.len() * 4 == expected.len()
                && actual
                    .iter()
                    .enumerate()
                    .all(|(i, v)| (v - lumit_core::pixels::f32_at(&expected, i)).abs() <= 0.0005)
        } else {
            lumit_gpu::readback::read8(ctx, &target, wgpu::Origin3d::ZERO, size).unwrap()
                == expected
        }
    }

    #[cfg(lumit_ffmpeg_vulkan)]
    #[test]
    fn vulkan_planes_keep_the_pixels_across_repeated_frames_and_seeks() {
        let Some(bin) = crate::index::tests_support::ffmpeg_bin() else {
            return;
        };
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let Some(device) = ctx.video_device() else {
            eprintln!("skipping: Vulkan Video unavailable");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        for format in ["yuv420p", "yuv420p10le"] {
            let file = dir.path().join(format!("{format}.mp4"));
            let status = std::process::Command::new(bin)
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=duration=1:size=320x240:rate=12",
                    "-pix_fmt",
                    format,
                    "-c:v",
                    "libx265",
                    "-x265-params",
                    "pools=1:log-level=error:keyint=6:bframes=2",
                ])
                .arg(&file)
                .status()
                .unwrap();
            if !status.success() {
                eprintln!("skipping {format}: no HEVC encoder for the fixture");
                continue;
            }
            let index = build_frame_index(&file).unwrap();
            let mut hw =
                VideoDecoder::open_on_video(&file, index.clone(), || None, Arc::clone(&device))
                    .unwrap();
            let mut sw = VideoDecoder::open_with(&file, index, false).unwrap();
            for n in [0, 1, 1, 9, 2] {
                let planes = hw.frame_yuv(n, None).unwrap();
                if n == 0 && !hw.is_hardware() {
                    eprintln!("skipping {format}: no Vulkan decoder for this format");
                    break;
                }
                let planes = planes.unwrap();
                assert!(planes.video.is_some(), "{format} frame {n}");
                let pixels = sw.frame_rgba(n, None).unwrap();
                assert!(on_card(&ctx, &planes, &pixels.rgba), "{format} frame {n}");
            }
        }
    }

    #[test]
    fn jumping_back_from_the_second_last_frame_drops_the_leftover_one() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture_as(dir.path(), "yuv420p10le") else {
            eprintln!("skipping: no ffmpeg CLI with an HEVC encoder");
            return;
        };
        let index = build_frame_index(&file).unwrap();
        let mut one_thread = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
        one_thread.reopen(None, true).unwrap();
        let mut fresh = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
        let expected = fresh.frame_rgba(1, None).unwrap();
        one_thread
            .frame_rgba(index.frame_count() - 2, None)
            .unwrap();
        let back = one_thread.frame_rgba(1, None).unwrap();
        assert!(back.rgba == expected.rgba);
    }

    #[test]
    fn hardware_and_software_decode_agree_on_the_pixels() {
        for pix_fmt in ["yuv420p", "yuv422p10le", "yuv420p10le"] {
            let dir = tempfile::tempdir().unwrap();
            let Some(file) = fixture_as(dir.path(), pix_fmt) else {
                eprintln!("skipping: no ffmpeg CLI available");
                return;
            };
            let index = build_frame_index(&file).unwrap();
            for kind in [HwKind::Platform, HwKind::Cuda] {
                let mut hw =
                    VideoDecoder::open_on(&file, index.clone(), Some(kind.clone())).unwrap();
                let mut sw = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
                hw.frame_rgba(0, None).unwrap();
                if !hw.is_hardware() {
                    eprintln!("skipping {pix_fmt}: no hardware decoder for it here");
                    continue;
                }
                #[cfg(windows)]
                if matches!(kind, HwKind::Platform) {
                    let mut peer = VideoDecoder::open_on(&file, index.clone(), Some(kind)).unwrap();
                    assert!(Arc::ptr_eq(
                        hw.device.as_ref().unwrap(),
                        peer.device.as_ref().unwrap()
                    ));
                    let first = std::thread::spawn(move || {
                        let frame = peer.frame_rgba(7, None).unwrap();
                        assert!(peer.is_hardware());
                        assert!(peer.device.as_ref().unwrap().owner.is_none());
                        frame
                    });
                    let other = hw.frame_rgba(7, None).unwrap();
                    assert!(first.join().unwrap().rgba == other.rgba);
                }
                for n in [0usize, 7, 63, 119] {
                    let a = hw.frame_rgba(n, None).unwrap();
                    let b = sw.frame_rgba(n, None).unwrap();
                    assert!(
                        hw.is_hardware(),
                        "{pix_fmt} frame {n} fell back to software"
                    );
                    assert!(!sw.is_hardware());
                    assert_eq!((a.width, a.height), (b.width, b.height));
                    if let (Some(yuv), Some(ctx)) = (
                        hw.frame_yuv(n, None).unwrap(),
                        lumit_gpu::test_support::lease(),
                    ) {
                        assert!(on_card(&ctx, &yuv, &a.rgba), "{pix_fmt} frame {n}");
                    }
                    let a = a.narrowed();
                    let b = b.narrowed();
                    let worst = a
                        .rgba
                        .iter()
                        .zip(&b.rgba)
                        .map(|(x, y)| x.abs_diff(*y))
                        .max()
                        .unwrap_or(0);
                    assert!(
                        worst <= 1,
                        "{pix_fmt} frame {n}: hw and sw differ by {worst}"
                    );
                }
            }
        }
    }
}

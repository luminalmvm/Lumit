//! Hardware decode: the device a decoder is given, the frames it hands back
//! brought to the layout software decoding gives, and the step back to
//! software when either goes wrong. Runs on the decode thread that owns the
//! decoder.

use super::scaler::Scalers;
use super::{open_codec_ctx, VideoDecoder};
use crate::MediaError;
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVCodecRef, AVPacket};
use rsmpeg::avutil::{AVFrame, AVHWDeviceContext};
use rsmpeg::ffi;
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

#[derive(Clone, Copy)]
pub(super) enum HwKind<'a> {
    #[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
    Vulkan(&'a AVHWDeviceContext),
    /// The renderer's own device, or the platform's: D3D11VA on Windows, CUDA or VA-API on
    /// Linux, VideoToolbox on macOS.
    Readback(Option<&'a AVHWDeviceContext>),
    #[cfg(windows)]
    Private,
    /// CUDA on its own, so the shared path can be tried on a Windows machine.
    #[cfg(test)]
    Cuda,
}

const ON_VIDEO_HARDWARE: [ffi::AVCodecID; 4] = [
    ffi::AV_CODEC_ID_H264,
    ffi::AV_CODEC_ID_HEVC,
    ffi::AV_CODEC_ID_AV1,
    ffi::AV_CODEC_ID_VP9,
];

fn offers_vulkan(codec: &AVCodec) -> bool {
    if !ON_VIDEO_HARDWARE.contains(&codec.id) {
        return false;
    }
    #[allow(clippy::unnecessary_cast)]
    let device_ctx = ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32;
    (0..).map_while(|i| codec.hw_config(i)).any(|config| {
        config.device_type == ffi::AV_HWDEVICE_TYPE_VULKAN
            && config.pix_fmt == ffi::AV_PIX_FMT_VULKAN
            && config.methods & device_ctx != 0
    })
}

/// FFmpeg can register several decoders for a stream. For example, its
/// preferred AV1 software decoder and its Vulkan-capable decoder are distinct.
pub(super) fn vulkan_decoder(default: &AVCodec) -> Option<AVCodecRef<'static>> {
    if offers_vulkan(default) {
        return None;
    }
    static ALTERNATES: OnceLock<HashMap<ffi::AVCodecID, CString>> = OnceLock::new();
    let names = ALTERNATES.get_or_init(|| {
        let mut names = HashMap::new();
        for codec in AVCodec::iterate() {
            // SAFETY: iterate yields static codecs registered with libavcodec.
            #[allow(unsafe_code)]
            let decoder = unsafe { ffi::av_codec_is_decoder(codec.as_ptr()) } != 0;
            if decoder && offers_vulkan(&codec) {
                names
                    .entry(codec.id)
                    .or_insert_with(|| codec.name().to_owned());
            }
        }
        names
    });
    AVCodec::find_decoder_by_name(names.get(&default.id)?)
}

/// Give `ctx` a hardware device when one suits this stream. libav's own
/// format negotiation then picks the hardware path, and falls back to
/// software by itself when the device cannot take the stream. Nothing
/// suitable leaves the context for software; never an error.
pub(super) fn attach(
    codec: &AVCodec,
    par: &AVCodecParameters,
    ctx: &mut AVCodecContext,
    kind: HwKind<'_>,
) -> Result<Option<Arc<Shared>>, MediaError> {
    let own = match kind {
        HwKind::Readback(None) => true,
        #[cfg(windows)]
        HwKind::Private => true,
        _ => false,
    };
    let native = (own && par.codec_id == ffi::AV_CODEC_ID_AV1 && cfg!(not(target_os = "macos")))
        .then(|| AVCodec::find_decoder_by_name(c"av1"))
        .flatten();
    let fits = |device| suits(native.as_deref().unwrap_or(codec), par, device);
    let device = match kind {
        HwKind::Readback(None) => {
            let shared = platform_device(fits);
            return Ok(shared.and_then(|device| share(native.as_deref(), par, ctx, device)));
        }
        #[cfg(windows)]
        HwKind::Private => {
            return Ok(d3d11_device().and_then(|device| share(native.as_deref(), par, ctx, device)));
        }
        HwKind::Readback(Some(_)) if !fits(ffi::AV_HWDEVICE_TYPE_VULKAN) => {
            return Err(MediaError::Ffmpeg(
                "Vulkan decode unavailable for this stream".into(),
            ));
        }
        HwKind::Vulkan(device) | HwKind::Readback(Some(device)) => {
            if !offers_vulkan(codec) {
                return Err(MediaError::Ffmpeg(
                    "codec has no Vulkan Video decoder".into(),
                ));
            }
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            if !super::vulkan::renderer_device::has_switched_on(device, par.codec_id) {
                return Err(MediaError::Ffmpeg(
                    "the card's decoder for this format is switched off".into(),
                ));
            }
            // SAFETY: this is our unopened context. FFmpeg owns the terminated
            // format list for the duration of each invocation.
            #[allow(unsafe_code)]
            unsafe {
                use rsmpeg::UnsafeDerefMut;
                ctx.deref_mut().get_format = Some(vulkan_format);
            }
            Some(device.clone())
        }
        #[cfg(test)]
        HwKind::Cuda => {
            let cuda = ffi::AV_HWDEVICE_TYPE_CUDA;
            fits(cuda)
                .then(|| AVHWDeviceContext::create(cuda, None, None, 0).ok())
                .flatten()
        }
    };
    if let Some(device) = device {
        ctx.set_hw_device_ctx(device);
    }
    Ok(None)
}

fn share(
    native: Option<&AVCodec>,
    par: &AVCodecParameters,
    ctx: &mut AVCodecContext,
    device: Arc<Shared>,
) -> Option<Arc<Shared>> {
    if let Some(native) = native {
        let mut own = AVCodecContext::new(native);
        own.apply_codecpar(par).ok()?;
        *ctx = own;
    }
    ctx.set_hw_device_ctx(device.ctx.clone());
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

#[allow(unsafe_code)]
unsafe extern "C" fn vulkan_format(
    _: *mut ffi::AVCodecContext,
    mut offered: *const ffi::AVPixelFormat,
) -> ffi::AVPixelFormat {
    while !offered.is_null() && unsafe { *offered } != ffi::AV_PIX_FMT_NONE {
        if unsafe { *offered } == ffi::AV_PIX_FMT_VULKAN {
            return ffi::AV_PIX_FMT_VULKAN;
        }
        offered = unsafe { offered.add(1) };
    }
    ffi::AV_PIX_FMT_NONE
}

#[cfg(windows)]
fn platform_device(fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    use std::sync::{atomic::Ordering, Weak};
    thread_local! {
        static DEVICE: std::cell::RefCell<Weak<Shared>> = const { std::cell::RefCell::new(Weak::new()) };
    }
    if !fits(ffi::AV_HWDEVICE_TYPE_D3D11VA) {
        return None;
    }
    if let Some(device) = DEVICE
        .with_borrow(Weak::upgrade)
        .filter(|d| !d.retired.load(Ordering::Acquire))
    {
        return Some(device);
    }
    let mut device = d3d11_device()?;
    Arc::get_mut(&mut device)?.owner = Some(std::thread::current().id());
    DEVICE.set(Arc::downgrade(&device));
    Some(device)
}

#[cfg(windows)]
fn d3d11_device() -> Option<Arc<Shared>> {
    let ctx = AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_D3D11VA, None, None, 0).ok()?;
    Some(Shared::new(ctx))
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
    let (device, kind) = found.as_ref()?;
    fits(*kind).then(|| Arc::clone(device))
}

#[cfg(target_os = "macos")]
fn platform_device(fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    let kind = ffi::AV_HWDEVICE_TYPE_VIDEOTOOLBOX;
    fits(kind).then_some(())?;
    let ctx = AVHWDeviceContext::create(kind, None, None, 0).ok()?;
    Some(Shared::new(ctx))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn platform_device(_fits: impl Fn(ffi::AVHWDeviceType) -> bool) -> Option<Arc<Shared>> {
    None
}

/// The device found, or `None` for none, kept for the rest of the run.
#[cfg(target_os = "linux")]
static SHARED: std::sync::OnceLock<Option<(Arc<Shared>, ffi::AVHWDeviceType)>> =
    std::sync::OnceLock::new();

pub(super) struct Shared {
    ctx: AVHWDeviceContext,
    #[cfg(windows)]
    retired: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    owner: Option<std::thread::ThreadId>,
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
impl Shared {
    fn new(ctx: AVHWDeviceContext) -> Arc<Self> {
        Arc::new(Self {
            ctx,
            #[cfg(windows)]
            retired: std::sync::atomic::AtomicBool::new(false),
            #[cfg(windows)]
            owner: None,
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
fn find_device() -> Option<(Arc<Shared>, ffi::AVHWDeviceType)> {
    let mut why = Vec::new();
    let cuda = ffi::AV_HWDEVICE_TYPE_CUDA;
    say("hardware decode: trying cuda");
    match crate::vaapi::loads(&["libcuda.so.1", "libnvcuvid.so.1"]) {
        Ok(()) => match AVHWDeviceContext::create(cuda, None, None, 0) {
            Ok(device) => {
                say("hardware decode: cuda");
                return Some((Shared::new(device), cuda));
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
                Some((Shared::new(device), node))
            });
            if let Some((shared, node)) = found {
                say(&format!("hardware decode: vaapi ({node})"));
                return Some((shared, vaapi));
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

fn kind_name((device, _, format): Kind, codec: &CStr) -> String {
    let device = rsmpeg::avutil::hwdevice_get_type_name(device).map(|n| n.to_string_lossy());
    let format = rsmpeg::avutil::get_pix_fmt_name(format).map(|n| n.to_string_lossy());
    format!(
        "{} {} {}",
        device.unwrap_or_default(),
        codec.to_string_lossy(),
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
    (device == ffi::AV_HWDEVICE_TYPE_VULKAN || allowed(device, par.format))
        && verdict((device, par.codec_id, par.format)) != Some(false)
        && (0..)
            .map_while(|i| codec.hw_config(i))
            .any(|c| c.device_type == device && c.methods & by_device != 0)
}

/// The software layouts a device may decode. Only CUDA takes 4:2:2 here:
/// VA-API hands 4:2:2 back packed, which the repack refuses.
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

fn device_type(ctx: &AVCodecContext) -> Option<ffi::AVHWDeviceType> {
    let device = ctx.hw_device_ctx;
    if device.is_null() {
        return None;
    }
    // SAFETY: a device the context holds is an AVBufferRef whose data is the
    // AVHWDeviceContext libav made with it. Both live as long as the context,
    // which is borrowed here, and only the type is read.
    #[allow(unsafe_code)]
    unsafe {
        (*device)
            .data
            .cast::<ffi::AVHWDeviceContext>()
            .as_ref()
            .map(|d| d.type_)
    }
}

impl VideoDecoder {
    /// A decoded frame as it is handed out. One the graphics card decoded is
    /// copied back and repacked into the layout software decoding gives, and
    /// the first of its kind is checked against software.
    pub(super) fn handed_out(&mut self, n: usize, frame: AVFrame) -> Result<AVFrame, MediaError> {
        self.hardware = !frame.hw_frames_ctx.is_null();
        if self.keep_surface {
            return if self.hardware
                && frame.format == ffi::AV_PIX_FMT_VULKAN
                && !frame.data[0].is_null()
            {
                Ok(frame)
            } else {
                Err(MediaError::Ffmpeg(
                    "Vulkan decoder returned no GPU image".into(),
                ))
            };
        }
        if !self.hardware {
            if device_type(&self.decoder) == Some(ffi::AV_HWDEVICE_TYPE_VULKAN) {
                return Err(MediaError::Ffmpeg(
                    "Vulkan decoder returned no GPU image".into(),
                ));
            }
            retire(self.device.as_deref());
            return Ok(frame);
        }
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

    pub(super) fn retain_reference_packet(&mut self, packet: AVPacket) {
        if self.keep_surface
            || packet.flags & ffi::AV_PKT_FLAG_KEY as i32 == 0
            || packet.pts == ffi::AV_NOPTS_VALUE
        {
            return;
        }
        let Some(device) = device_type(&self.decoder) else {
            return;
        };
        let kind = (device, self.decoder.codec_id, self.decoder.sw_pix_fmt);
        if verdict(kind).is_none() && !unchecked(device, kind.1) {
            self.reference_packet = Some(packet);
        }
    }

    fn decode_reference_packet(&self, n: usize, packet: &AVPacket) -> Option<AVFrame> {
        if self.index.pts_of_frame(n)? != packet.pts {
            return None;
        }
        let stream = self
            .input
            .streams()
            .iter()
            .find(|stream| stream.index == self.stream_index)?;
        let par = stream.codecpar();
        let codec = AVCodec::find_decoder(par.codec_id)?;
        let (mut decoder, _) = open_codec_ctx(&codec, &par, None, true).ok()?;
        decoder.send_packet(Some(packet)).ok()?;
        let frame = match decoder.receive_frame() {
            Ok(frame) => frame,
            Err(rsmpeg::error::RsmpegError::DecoderDrainError) => {
                decoder.send_packet(None).ok()?;
                decoder.receive_frame().ok()?
            }
            Err(_) => return None,
        };
        let pts = if frame.pts != ffi::AV_NOPTS_VALUE {
            frame.pts
        } else {
            frame.best_effort_timestamp
        };
        (pts == packet.pts).then_some(frame)
    }

    /// The first frame a device other than D3D11VA produces for each stream
    /// layout, and the first of AV1 on any, is decoded again in software and
    /// compared, at a keyframe so the check costs one frame. A device that disagrees is not offered that kind of
    /// stream again this run, and a decoder already open on it steps back to
    /// software on its next frame.
    fn check_once(&mut self, n: usize, frame: &AVFrame) -> Result<(), MediaError> {
        let Some(device) = device_type(&self.decoder) else {
            return Ok(());
        };
        let kind = (device, self.decoder.codec_id, self.decoder.sw_pix_fmt);
        if unchecked(device, kind.1) {
            return Ok(());
        }
        match verdict(kind) {
            Some(true) => {
                self.reference_packet = None;
                return Ok(());
            }
            Some(false) => {
                return Err(MediaError::Ffmpeg(
                    "hardware frame differs from software".into(),
                ))
            }
            None => {}
        }
        if !self
            .index
            .entries
            .get(n)
            .is_some_and(|entry| entry.keyframe)
        {
            return Ok(());
        }
        // Software that cannot read the frame either leaves nothing to judge.
        let packet = self.reference_packet.take();
        let agrees = packet
            .as_ref()
            .and_then(|packet| self.decode_reference_packet(n, packet))
            .filter(|theirs| same_samples(frame, theirs))
            .map(|_| true)
            .or_else(|| {
                let (mut software, _) =
                    Self::open_reader(self.src.clone(), self.index.clone(), None, None, true)
                        .ok()?;
                let theirs = software.decode_exact(n).ok()?;
                Some(same_samples(frame, &theirs))
            });
        let Some(agrees) = agrees else {
            return Ok(());
        };
        judge(kind, agrees);
        let said = if agrees {
            "agrees"
        } else {
            "disagrees, using software"
        };
        say(&format!(
            "hardware decode: {} {said}",
            kind_name(kind, self.decoder.codec().name())
        ));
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
        let device = device_type(&self.decoder);
        let kind = (self.decoder.codec_id, self.decoder.sw_pix_fmt);
        retire(self.device.as_deref());
        let other = (device == Some(ffi::AV_HWDEVICE_TYPE_VULKAN)
            && self.reopen(Some(HwKind::Readback(None)), false).is_ok()
            && !self.decoder.hw_device_ctx.is_null())
        .then(|| self.decode_exact_once(n).ok())
        .flatten()
        .filter(|_| self.hardware);
        let frame = match other {
            Some(frame) => {
                say_once(format!(
                    "hardware decode: left the renderer's device: {err}"
                ));
                frame
            }
            None => {
                retire(self.device.as_deref());
                self.reopen(None, false)?;
                say_once(format!("hardware decode: dropped to software: {err}"));
                self.decode_exact_once(n)?
            }
        };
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
        self.reopen(Some(HwKind::Private), false)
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
        self.reference_packet = None;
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
/// Other lossless layouts (such as packed RGB10 from the DPX decoder) are
/// repacked into the stream's layout before comparison or colour conversion.
pub(super) fn to_software_layout(
    sw: &AVFrame,
    sw_pix_fmt: ffi::AVPixelFormat,
    scalers: &mut Scalers,
) -> Result<AVFrame, MediaError> {
    // The J layouts are the same samples, labelled full range.
    let plain = match sw_pix_fmt {
        ffi::AV_PIX_FMT_YUVJ420P => ffi::AV_PIX_FMT_YUV420P,
        ffi::AV_PIX_FMT_YUVJ422P => ffi::AV_PIX_FMT_YUV422P,
        ffi::AV_PIX_FMT_YUVJ444P => ffi::AV_PIX_FMT_YUV444P,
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
        // SAFETY: libavutil accepts pixel-format IDs and returns a loss mask
        // for the conversion. Require equivalence in both directions,
        // including alpha, so the GPU cannot silently change bit depth or chroma.
        #[allow(unsafe_code)]
        let equivalent = unsafe {
            ffi::av_get_pix_fmt_loss(plain, sw.format, 1) == 0
                && ffi::av_get_pix_fmt_loss(sw.format, plain, 1) == 0
        };
        if equivalent {
            let mut out = scalers.repack(sw, plain)?;
            out.set_format(sw_pix_fmt);
            return Ok(out);
        }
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
    let planar = (a.format != b.format)
        .then(|| Scalers::default().repack(a, b.format).ok())
        .flatten();
    let a = planar.as_ref().unwrap_or(a);
    if (a.format, a.width, a.height) != (b.format, b.width, b.height) {
        return false;
    }
    let (Some(x), Some(y)) = (flat(a), flat(b)) else {
        return false;
    };
    // Compare 10/12/16-bit planar samples as words. A rounding difference
    // between 0x00ff and 0x0100 is one sample unit.
    #[allow(unsafe_code)]
    let desc = unsafe { ffi::av_pix_fmt_desc_get(a.format).as_ref() };
    if let Some(desc) = desc.filter(|d| {
        d.nb_components > 0
            && d.comp[..usize::from(d.nb_components)]
                .iter()
                .all(|c| c.step == 2 && (9..=16).contains(&c.depth))
    }) {
        let big_endian = desc.flags & ffi::AV_PIX_FMT_FLAG_BE as u64 != 0;
        let sample = |s: &[u8]| {
            if big_endian {
                u16::from_be_bytes([s[0], s[1]])
            } else {
                u16::from_le_bytes([s[0], s[1]])
            }
        };
        x.chunks_exact(2)
            .zip(y.chunks_exact(2))
            .all(|(p, q)| sample(p).abs_diff(sample(q)) <= 1)
    } else {
        x.iter().zip(&y).all(|(p, q)| p.abs_diff(*q) <= 1)
    }
}

pub(super) fn flat(frame: &AVFrame) -> Option<Vec<u8>> {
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

    #[test]
    fn jumping_back_from_the_second_last_frame_drops_the_leftover_one() {
        let dir = tempfile::tempdir().unwrap();
        let Some(file) = fixture_as(dir.path(), "yuv420p10le") else {
            eprintln!("skipping: no ffmpeg CLI with an HEVC encoder");
            return;
        };
        let index = build_frame_index(&file).unwrap();
        let (mut one_thread, _) =
            VideoDecoder::open_reader(&file, index.clone(), None, None, true).unwrap();
        let mut fresh = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
        let expected = fresh.frame_rgba(1, None).unwrap();
        one_thread
            .frame_rgba(index.frame_count() - 2, None)
            .unwrap();
        let back = one_thread.frame_rgba(1, None).unwrap();
        assert!(back.rgba == expected.rgba);
    }

    /// Hardware decode is an implementation detail, never a look: the frames
    /// a device hands back must match the software decoder's. H.264 decoding
    /// is bit-exact by spec, so the two only differ if the transfer or the
    /// repack is wrong; a byte of slack per channel forgives a driver's
    /// chroma rounding without letting a real defect through. Tried on the
    /// platform's device and on CUDA, in 4:2:0 at both depths and ten-bit 4:2:2.
    /// Skips where there is no hardware or no ffmpeg CLI, where the
    /// fallback is the software path.
    #[test]
    fn hardware_and_software_decode_agree_on_the_pixels() {
        for pix_fmt in ["yuv420p", "yuv422p10le", "yuv420p10le"] {
            let dir = tempfile::tempdir().unwrap();
            let Some(file) = fixture_as(dir.path(), pix_fmt) else {
                eprintln!("skipping: no ffmpeg CLI available");
                return;
            };
            let index = build_frame_index(&file).unwrap();
            for kind in [HwKind::Readback(None), HwKind::Cuda] {
                let mut hw = VideoDecoder::open_on(&file, index.clone(), Some(kind)).unwrap();
                let mut sw = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
                hw.frame_rgba(0, None).unwrap();
                if !hw.is_hardware() {
                    eprintln!("skipping {pix_fmt}: no hardware decoder for it here");
                    continue;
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

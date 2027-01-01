//! Hardware decode: the device a decoder is given, the frames it hands back
//! brought to the layout software decoding gives, and the step back to
//! software when either goes wrong. Runs on the decode thread that owns the
//! decoder.

use super::scaler::Scalers;
use super::{backend::Decoder, checked::refused, thread_cap, VideoDecoder};
use crate::MediaError;
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters, AVCodecRef};
use rsmpeg::avutil::{AVFrame, AVHWDeviceContext};
use rsmpeg::{ffi, UnsafeDerefMut};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

pub(super) struct Vulkan {
    pub(super) context: AVHWDeviceContext,
    pub(super) operations: u32,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub(super) device: Option<super::vulkan::renderer_device::MediaDevice>,
}

impl Vulkan {
    fn supports(&self, codec: ffi::AVCodecID) -> bool {
        let bit = match codec {
            ffi::AV_CODEC_ID_H264 => 1,
            ffi::AV_CODEC_ID_HEVC => 2,
            ffi::AV_CODEC_ID_AV1 => 4,
            ffi::AV_CODEC_ID_VP9 => 8,
            _ => return false,
        };
        self.operations & bit != 0
    }

    fn renderer() -> Option<Self> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        return super::vulkan::renderer_device::MediaDevice::for_cpu_reader().map(|d| d.decoder());
        #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
        None
    }
}

const ON_VIDEO_HARDWARE: [ffi::AVCodecID; 4] = [
    ffi::AV_CODEC_ID_H264,
    ffi::AV_CODEC_ID_HEVC,
    ffi::AV_CODEC_ID_AV1,
    ffi::AV_CODEC_ID_VP9,
];

const LEAST_SIDE: i32 = 64;
const MOST_INTERLACED_BLOCKS: i32 = 8192;

fn past_interlaced_h264(par: &AVCodecParameters) -> bool {
    let fields = matches!(
        par.field_order,
        ffi::AV_FIELD_TT | ffi::AV_FIELD_BB | ffi::AV_FIELD_TB | ffi::AV_FIELD_BT
    );
    let blocks = (par.width / 16).saturating_mul(par.height / 16);
    par.codec_id == ffi::AV_CODEC_ID_H264 && fields && blocks > MOST_INTERLACED_BLOCKS
}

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

type Opened = (AVCodecContext, Option<Arc<Shared>>, Decoder);

pub(super) fn open(
    codec: &AVCodec,
    par: &AVCodecParameters,
    mode: Decoder,
    after: Decoder,
    surface: Option<Vulkan>,
    single_frame: bool,
) -> Result<Opened, MediaError> {
    let software_only = past_interlaced_h264(par);
    if let Some(device) = surface {
        if software_only || refused(Decoder::Vulkan, par.codec_id, par.format) {
            return Err(MediaError::Ffmpeg(
                "hardware frame differs from software".into(),
            ));
        }
        return open_vulkan(codec, par, device);
    }
    for backend in mode.candidates(after) {
        let on_card = backend != Decoder::Software;
        if (software_only && on_card) || refused(backend, par.codec_id, par.format) {
            continue;
        }
        let result = match backend {
            Decoder::Software => return open_context(codec, par, backend, None, single_frame),
            Decoder::Vulkan => {
                if !ON_VIDEO_HARDWARE.contains(&par.codec_id) {
                    continue;
                }
                let Some(device) = Vulkan::renderer() else {
                    continue;
                };
                if !device.supports(par.codec_id) {
                    continue;
                }
                open_vulkan(codec, par, device)
            }
            _ => {
                let Some(kind) = backend.device_type() else {
                    continue;
                };
                let native = native(par);
                let codec = native.as_deref().unwrap_or(codec);
                if !suits(codec, par, kind) {
                    continue;
                }
                let Some(device) = platform_device(backend) else {
                    continue;
                };
                open_context(codec, par, backend, Some(device), single_frame)
            }
        };
        match result {
            Ok(opened) => return Ok(opened),
            Err(err) => say_once(format!(
                "hardware decode: {backend:?} failed to open: {err}"
            )),
        }
    }
    Err(MediaError::Ffmpeg("no decoder for codec".into()))
}

fn native(par: &AVCodecParameters) -> Option<AVCodecRef<'static>> {
    (par.codec_id == ffi::AV_CODEC_ID_AV1 && !cfg!(target_os = "macos"))
        .then(|| AVCodec::find_decoder_by_name(c"av1"))
        .flatten()
}

fn open_vulkan(
    codec: &AVCodec,
    par: &AVCodecParameters,
    device: Vulkan,
) -> Result<Opened, MediaError> {
    if !device.supports(par.codec_id) {
        return Err(MediaError::Ffmpeg(
            "Vulkan decode unavailable for this stream".into(),
        ));
    }
    if par.width.min(par.height) < LEAST_SIDE {
        return Err(MediaError::Ffmpeg(
            "the picture is too small for Vulkan decode".into(),
        ));
    }
    let alternate = vulkan_decoder(codec);
    let codec = alternate.as_deref().unwrap_or(codec);
    if !offers_vulkan(codec) {
        return Err(MediaError::Ffmpeg(
            "codec has no Vulkan Video decoder".into(),
        ));
    }
    let shared = Arc::new(Shared {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        _renderer: device.device,
        ..Shared::of(device.context)
    });
    open_context(codec, par, Decoder::Vulkan, Some(shared), false)
}

pub(super) fn open_context(
    codec: &AVCodec,
    par: &AVCodecParameters,
    backend: Decoder,
    shared: Option<Arc<Shared>>,
    single_frame: bool,
) -> Result<Opened, MediaError> {
    let mut ctx = AVCodecContext::new(codec);
    ctx.apply_codecpar(par)?;
    if let Some(device) = &shared {
        ctx.set_hw_device_ctx(device.ctx.clone());
    } else if par.codec_id == ffi::AV_CODEC_ID_HEVC {
        crate::alpha::ask_for_it(&mut ctx);
    }
    let several = !single_frame
        && crate::undated::threads_keep_its_colour(par.codec_id)
        && match backend {
            Decoder::Nvdec | Decoder::Software => true,
            Decoder::Vulkan => {
                !matches!(par.codec_id, ffi::AV_CODEC_ID_HEVC | ffi::AV_CODEC_ID_H264)
            }
            _ => false,
        };
    // SAFETY: this context is owned, not yet opened, and only its format callback
    // and thread count are written.
    #[allow(unsafe_code)]
    unsafe {
        let params = ctx.deref_mut();
        if backend == Decoder::Vulkan {
            params.get_format = Some(vulkan_format);
        }
        params.thread_count = if several {
            thread_cap(backend, par.width, par.height)
        } else {
            1
        };
    }
    ctx.open(None)?;
    Ok((ctx, shared, backend))
}

impl Decoder {
    fn device_type(self) -> Option<ffi::AVHWDeviceType> {
        match self {
            Self::Vulkan => Some(ffi::AV_HWDEVICE_TYPE_VULKAN),
            Self::Nvdec => Some(ffi::AV_HWDEVICE_TYPE_CUDA),
            Self::Direct3d11 => Some(ffi::AV_HWDEVICE_TYPE_D3D11VA),
            Self::Vaapi => Some(ffi::AV_HWDEVICE_TYPE_VAAPI),
            Self::VideoToolbox => Some(ffi::AV_HWDEVICE_TYPE_VIDEOTOOLBOX),
            _ => None,
        }
    }

    fn format(self) -> Option<ffi::AVPixelFormat> {
        match self {
            Self::Vulkan => Some(ffi::AV_PIX_FMT_VULKAN),
            Self::Nvdec => Some(ffi::AV_PIX_FMT_CUDA),
            Self::Direct3d11 => Some(ffi::AV_PIX_FMT_D3D11),
            Self::Vaapi => Some(ffi::AV_PIX_FMT_VAAPI),
            Self::VideoToolbox => Some(ffi::AV_PIX_FMT_VIDEOTOOLBOX),
            _ => None,
        }
    }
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
fn d3d11_shared() -> Option<Arc<Shared>> {
    use std::sync::{atomic::Ordering, Weak};
    thread_local! {
        static DEVICE: std::cell::RefCell<Weak<Shared>> = const { std::cell::RefCell::new(Weak::new()) };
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

fn platform_device(backend: Decoder) -> Option<Arc<Shared>> {
    match backend {
        #[cfg(windows)]
        Decoder::Direct3d11 => d3d11_shared(),
        #[cfg(any(windows, target_os = "linux"))]
        Decoder::Nvdec => {
            static CUDA: OnceLock<Option<Arc<Shared>>> = OnceLock::new();
            if CUDA.get().is_none() {
                let _ = CUDA.set(cuda_device());
            }
            CUDA.get()?.clone()
        }
        #[cfg(target_os = "linux")]
        Decoder::Vaapi => {
            static VAAPI: OnceLock<Option<Arc<Shared>>> = OnceLock::new();
            if VAAPI.get().is_none() {
                let _ = VAAPI.set(vaapi_device());
            }
            VAAPI.get()?.clone()
        }
        #[cfg(target_os = "macos")]
        Decoder::VideoToolbox => {
            AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_VIDEOTOOLBOX, None, None, 0)
                .ok()
                .map(Shared::new)
        }
        _ => None,
    }
}

pub(super) struct Shared {
    ctx: AVHWDeviceContext,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    _renderer: Option<super::vulkan::renderer_device::MediaDevice>,
    #[cfg(windows)]
    retired: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    owner: Option<std::thread::ThreadId>,
}

impl Shared {
    fn of(ctx: AVHWDeviceContext) -> Self {
        Self {
            ctx,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            _renderer: None,
            #[cfg(windows)]
            retired: std::sync::atomic::AtomicBool::new(false),
            #[cfg(windows)]
            owner: None,
        }
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    fn new(ctx: AVHWDeviceContext) -> Arc<Self> {
        Arc::new(Self::of(ctx))
    }

    fn retire(&self) {
        #[cfg(windows)]
        self.retired
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

// SAFETY: the device is only reached through `&`, and the one call made
// through it is `av_buffer_ref`, whose count is atomic. libav serializes
// access to the D3D11 device context and supports shared CUDA and VA-API.
#[allow(unsafe_code)]
unsafe impl Sync for Shared {}

#[cfg(any(windows, target_os = "linux"))]
fn cuda_device() -> Option<Arc<Shared>> {
    #[cfg(target_os = "linux")]
    crate::vaapi::loads(&["libcuda.so.1", "libnvcuvid.so.1"]).ok()?;
    let ctx = AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_CUDA, None, None, 0).ok()?;
    Some(Shared::new(ctx))
}

#[cfg(target_os = "linux")]
fn vaapi_device() -> Option<Arc<Shared>> {
    crate::vaapi::libva_loads().ok()?;
    let drm = rsmpeg::avutil::AVDictionary::new(c"connection_type", c"drm", 0);
    (128..192).find_map(|n| {
        let path = CString::new(format!("/dev/dri/renderD{n}")).ok()?;
        let device =
            AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_VAAPI, Some(&path), Some(&drm), 0)
                .ok()?;
        Some(Shared::new(device))
    })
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

fn suits(codec: &AVCodec, par: &AVCodecParameters, device: ffi::AVHWDeviceType) -> bool {
    // The enum is an `i32` where C enums are signed and a `u32` where they
    // are not, so the cast is needed on some targets and flagged on the rest.
    #[allow(clippy::unnecessary_cast)]
    let by_device = ffi::AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32;
    allowed(device, par.format)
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
    pub(super) fn handed_out(&mut self, n: usize, frame: AVFrame) -> Result<AVFrame, MediaError> {
        self.hardware = !frame.hw_frames_ctx.is_null();
        if self.decoder.hw_device_ctx.is_null() {
            return Ok(frame);
        }
        if !self.hardware
            || Some(frame.format) != self.backend.format()
            || (self.keep_surface && frame.data[0].is_null())
        {
            return Err(MediaError::Ffmpeg(format!(
                "{:?} did not return a hardware frame",
                self.backend
            )));
        }
        if self.keep_surface {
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

    pub(super) fn fallback(&mut self, err: &MediaError) -> Result<(), MediaError> {
        let failed = self.backend;
        if let Some(device) = &self.device {
            device.retire();
        }
        self.reopen(self.mode, failed, false)?;
        say_once(format!(
            "hardware decode: {failed:?} to {:?}: {err}",
            self.backend
        ));
        Ok(())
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
            device.retire();
            return Ok(());
        }
        let Some(device) = d3d11_device() else {
            return self.reopen(self.mode, Decoder::Direct3d11, false);
        };
        let (par, codec) = self.stream()?;
        let native = native(&par);
        let codec = native.as_deref().unwrap_or(&codec);
        let backend = Decoder::Direct3d11;
        self.adopt(open_context(codec, &par, backend, Some(device), false)?);
        Ok(())
    }

    pub(super) fn reopen(
        &mut self,
        mode: Decoder,
        after: Decoder,
        single_frame: bool,
    ) -> Result<(), MediaError> {
        let (par, codec) = self.stream()?;
        self.adopt(open(&codec, &par, mode, after, None, single_frame)?);
        Ok(())
    }

    pub(super) fn stream(&self) -> Result<(AVCodecParameters, AVCodecRef<'static>), MediaError> {
        let (par, codec) = self
            .input
            .streams()
            .iter()
            .find(|s| s.index == self.stream_index)
            .map(|s| (s.codecpar().clone(), crate::alpha::decoder(s)))
            .ok_or(MediaError::NoStreams)?;
        let codec = codec.ok_or_else(|| MediaError::Ffmpeg("no decoder for codec".into()))?;
        Ok((par, codec))
    }

    fn adopt(&mut self, opened: Opened) {
        (self.decoder, self.device, self.backend) = opened;
        self.next_sequential = None;
        self.last = None;
        self.damage.sought();
        self.spare.clear();
        self.hardware = false;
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

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_format_switched_off_on_the_card_is_not_opened_there() {
        let without = |operations| Vulkan {
            context: AVHWDeviceContext::alloc(ffi::AV_HWDEVICE_TYPE_VULKAN),
            operations,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            device: None,
        };
        let without_h264 = without(2 | 8);
        assert!(!without_h264.supports(ffi::AV_CODEC_ID_H264));
        assert!(!without_h264.supports(ffi::AV_CODEC_ID_AV1));
        assert!(without_h264.supports(ffi::AV_CODEC_ID_HEVC));
        assert!(without_h264.supports(ffi::AV_CODEC_ID_VP9));
        assert!(!without(u32::MAX).supports(ffi::AV_CODEC_ID_PRORES));
    }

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
            VideoDecoder::open_reader(&file, index.clone(), Decoder::Software, None, None, true)
                .unwrap();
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
            for kind in Decoder::Automatic
                .candidates(Decoder::Automatic)
                .filter(|d| !matches!(d, Decoder::Software | Decoder::Vulkan))
            {
                let (mut hw, _) =
                    VideoDecoder::open_reader(&file, index.clone(), kind, None, None, false)
                        .unwrap();
                let mut sw = VideoDecoder::open_with(&file, index.clone(), false).unwrap();
                hw.frame_rgba(0, None).unwrap();
                if !hw.is_hardware() {
                    eprintln!("skipping {pix_fmt}: no {kind:?} decoder for it here");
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

#![allow(unsafe_code)]

use super::hw::Shared;
use super::planes::YuvFrame;
use super::scaler::Matrix;
use super::VideoDecoder;
use crate::MediaError;
use lumit_gpu::video::{DeviceDesc, PlaneSource, VideoDevice};
use rsmpeg::avutil::{AVBufferRef, AVFrame};
use rsmpeg::ffi;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, PoisonError, Weak};

unsafe extern "C" {
    fn lumit_video_setup(ctx: *mut ffi::AVHWDeviceContext, device: *const DeviceDesc) -> i32;
    fn lumit_video_snapshot(frame: *const ffi::AVFrame, out: *mut PlaneSource) -> i32;
    fn lumit_video_publish(frame: *const ffi::AVFrame, before: *const PlaneSource) -> i32;
}

static DEVICES: Mutex<Vec<(u64, Weak<Shared>)>> = Mutex::new(Vec::new());

struct Owner {
    _device: Arc<VideoDevice>,
    id: u64,
}

impl Drop for Owner {
    fn drop(&mut self) {
        DEVICES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(key, _)| *key != self.id);
    }
}

unsafe extern "C" fn release(ctx: *mut ffi::AVHWDeviceContext) {
    let _ = std::panic::catch_unwind(|| {
        // SAFETY: FFmpeg calls free once with the owned reference installed by context.
        unsafe {
            if let Some(owner) = ctx
                .as_ref()
                .and_then(|c| NonNull::new(c.user_opaque.cast::<Owner>()))
            {
                drop(Box::from_raw(owner.as_ptr()));
            }
        }
    });
}

pub(super) fn context(
    device: Arc<VideoDevice>,
    par: &rsmpeg::avcodec::AVCodecParameters,
) -> Option<Arc<Shared>> {
    let codec = match par.codec_id {
        ffi::AV_CODEC_ID_HEVC => VideoDevice::HEVC,
        ffi::AV_CODEC_ID_H264 if par.format == ffi::AV_PIX_FMT_YUV420P => VideoDevice::H264,
        ffi::AV_CODEC_ID_AV1 if par.profile == ffi::AV_PROFILE_AV1_MAIN as i32 => VideoDevice::AV1,
        _ => return None,
    };
    let desc = device.description();
    if desc.video_caps & codec == 0 {
        return None;
    }
    {
        let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, weak)) = devices.iter().find(|(key, _)| *key == desc.device) {
            return weak.upgrade();
        }
        devices.push((desc.device, Weak::new()));
    }
    let owner = Box::new(Owner {
        _device: Arc::clone(&device),
        id: desc.device,
    });
    let kind = ffi::AV_HWDEVICE_TYPE_VULKAN;
    // SAFETY: We own the new FFmpeg context. Its free callback keeps every borrowed device handle alive.
    let buffer = unsafe {
        let ptr = NonNull::new(ffi::av_hwdevice_ctx_alloc(kind))?;
        let mut buffer = AVBufferRef::from_raw(ptr);
        let hw = buffer.data.cast::<ffi::AVHWDeviceContext>().as_mut()?;
        if lumit_video_setup(hw, &desc) != 1 {
            return None;
        }
        hw.user_opaque = Box::into_raw(owner).cast();
        hw.free = Some(release);
        if ffi::av_hwdevice_ctx_init(buffer.as_mut_ptr()) < 0 {
            return None;
        }
        buffer
    };
    let mut shared = Shared::from_buffer(buffer, kind);
    Arc::get_mut(&mut shared)?.video = Some(device);
    {
        let mut devices = DEVICES.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, slot) = devices.iter_mut().find(|(key, _)| *key == desc.device)?;
        *slot = Arc::downgrade(&shared);
    }
    Some(shared)
}

pub(super) unsafe extern "C" fn pick(
    _codec: *mut ffi::AVCodecContext,
    mut formats: *const ffi::AVPixelFormat,
) -> ffi::AVPixelFormat {
    // SAFETY: FFmpeg supplies a list terminated by AV_PIX_FMT_NONE for the duration of this call.
    std::panic::catch_unwind(move || unsafe {
        while let Some(&format) = formats.as_ref() {
            if format == ffi::AV_PIX_FMT_VULKAN || format == ffi::AV_PIX_FMT_NONE {
                return format;
            }
            formats = formats.add(1);
        }
        ffi::AV_PIX_FMT_NONE
    })
    .unwrap_or(ffi::AV_PIX_FMT_NONE)
}

impl VideoDecoder {
    pub(super) fn transfer_video(
        &mut self,
        frame: &AVFrame,
    ) -> Result<Option<YuvFrame>, MediaError> {
        let Some(device) = self.device.as_ref().and_then(|d| d.video.as_ref()) else {
            return Ok(None);
        };
        let mut source = PlaneSource::default();
        // SAFETY: The immutable frame stays live while the shim checks and locks its Vulkan metadata.
        if self.decoder.active_thread_type != 0
            || self.decoder.thread_count != 1
            || unsafe { lumit_video_snapshot(frame.as_ptr(), &mut source) } != 1
        {
            return Ok(None);
        }
        let wide = source.bytes_per_sample == 2;
        let format = self.decoder.sw_pix_fmt;
        let full = format == ffi::AV_PIX_FMT_YUVJ420P;
        if wide && format != ffi::AV_PIX_FMT_YUV420P10LE
            || !wide && !full && format != ffi::AV_PIX_FMT_YUV420P
        {
            return Ok(None);
        }
        // SAFETY: Single-threaded decode owns this picture. The worker retains a clone through retirement.
        let video = unsafe {
            let Some(copy) = NonNull::new(ffi::av_frame_clone(frame.as_ptr())) else {
                return Ok(None);
            };
            let keep = Box::new(AVFrame::from_raw(copy));
            let Some(video) = device.transfer(&source, keep) else {
                return Ok(None);
            };
            if lumit_video_publish(frame.as_ptr(), &source) != 1 {
                return Err(MediaError::Ffmpeg(
                    "Vulkan picture changed during transfer".into(),
                ));
            }
            video
        };
        let video = video.map_err(|_| MediaError::Ffmpeg("Vulkan video transfer failed".into()))?;
        let matrix = crate::probe::yuv_matrix(frame.colorspace, frame.height);
        let full = full || frame.color_range == ffi::AVCOL_RANGE_JPEG;
        let m = Matrix::new(matrix, full, wide);
        Ok(Some(YuvFrame {
            width: source.width,
            height: source.height,
            natural: (source.width, source.height),
            across: 1,
            down: 1,
            wide,
            planes: Default::default(),
            matrix: [m.grey, m.ky, m.oy, m.rv, m.gu, m.gv, m.bu],
            video: Some(video),
        }))
    }
}

//! Vulkan export input. The writer owns the filter graph. The renderer holds
//! an independent reference to its RGBA pool and publishes each image once.
#![allow(unsafe_code)]
use super::{AudioSettings, Encoder, Metadata, VideoCodec, VideoSettings};
use crate::decode::vulkan::renderer_device::MediaDevice;
use crate::MediaError;
use rsmpeg::avutil::{AVBufferRef, AVFrame};
use rsmpeg::ffi;
use std::ffi::{c_char, c_void, CStr};
use std::path::Path;
use std::ptr::NonNull;

extern "C" {
    fn lumit_vk_export_open(
        device: *mut ffi::AVBufferRef,
        w: i32,
        h: i32,
        num: i32,
        den: i32,
        hevc: bool,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn lumit_vk_export_free(graph: *mut c_void);
    fn lumit_vk_export_rgba_pool(graph: *mut c_void) -> *mut ffi::AVBufferRef;
    fn lumit_vk_export_yuv_pool(graph: *mut c_void) -> *mut ffi::AVBufferRef;
    fn lumit_vk_export_send(graph: *mut c_void, rgb: *mut ffi::AVFrame) -> i32;
    fn lumit_vk_export_receive(graph: *mut c_void, yuv: *mut ffi::AVFrame) -> i32;
    fn lumit_vk_export_image(
        frame: *mut ffi::AVFrame,
        device: *mut c_void,
        family: u32,
        image: *mut u64,
        semaphore: *mut u64,
        value: *mut u64,
        layout: *mut i32,
    ) -> i32;
    fn lumit_vk_export_written(frame: *mut ffi::AVFrame, value: u64);
}

fn reference(raw: *mut ffi::AVBufferRef) -> Result<AVBufferRef, MediaError> {
    // Both native accessors return a new owned reference.
    Ok(unsafe {
        AVBufferRef::from_raw(
            NonNull::new(raw).ok_or_else(|| {
                MediaError::Ffmpeg("Vulkan export buffer allocation failed".into())
            })?,
        )
    })
}

pub struct ExportPool(AVBufferRef);

impl ExportPool {
    pub fn allocate(&self) -> Result<AVFrame, MediaError> {
        let mut frame = AVFrame::new();
        // The pool owns its logical device. FFmpeg synchronizes allocations.
        let result =
            unsafe { ffi::av_hwframe_get_buffer(self.0.as_ptr() as *mut _, frame.as_mut_ptr(), 0) };
        if result < 0 {
            return Err(MediaError::Ffmpeg(format!(
                "Vulkan export image allocation: {result}"
            )));
        }
        Ok(frame)
    }
}

/// # Safety
/// Caller must own the frame, keep it alive until GPU work retires, and
/// submit the write on the named Vulkan device and graphics family.
pub unsafe fn destination(
    frame: &mut AVFrame,
    device: *mut c_void,
    family: u32,
) -> Result<(u64, u64, u64, i32), MediaError> {
    let (mut image, mut semaphore, mut ready, mut layout) = (0, 0, 0, 0);
    if unsafe {
        lumit_vk_export_image(
            frame.as_mut_ptr(),
            device,
            family,
            &mut image,
            &mut semaphore,
            &mut ready,
            &mut layout,
        )
    } < 0
    {
        return Err(MediaError::Ffmpeg(
            "export image is on a different device or queue".into(),
        ));
    }
    Ok((image, semaphore, ready, layout))
}

/// # Safety
/// The caller must have submitted the copy into this frame with the
/// given timeline signal, leaving its image in TRANSFER_DST_OPTIMAL.
pub unsafe fn written(frame: &mut AVFrame, ready: u64) {
    unsafe { lumit_vk_export_written(frame.as_mut_ptr(), ready) }
}

pub(super) struct Conversion {
    graph: NonNull<c_void>,
    sent: i64,
    received: i64,
}
// The graph moves to a single writer thread and all operations require &mut.
unsafe impl Send for Conversion {}
impl Drop for Conversion {
    fn drop(&mut self) {
        unsafe { lumit_vk_export_free(self.graph.as_ptr()) }
    }
}
impl Conversion {
    fn open(device: &MediaDevice, v: &VideoSettings) -> Result<Self, MediaError> {
        let mut error = [0; 256];
        let raw = unsafe {
            lumit_vk_export_open(
                device.reference().as_mut_ptr(),
                v.width as i32,
                v.height as i32,
                v.fps_num,
                v.fps_den,
                v.codec == VideoCodec::Hevc,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        NonNull::new(raw)
            .map(|graph| Self {
                graph,
                sent: 0,
                received: 0,
            })
            .ok_or_else(|| {
                MediaError::Ffmpeg(
                    unsafe { CStr::from_ptr(error.as_ptr()) }
                        .to_string_lossy()
                        .into_owned(),
                )
            })
    }
    pub(super) fn rgb(&self) -> Result<ExportPool, MediaError> {
        Ok(ExportPool(reference(unsafe {
            lumit_vk_export_rgba_pool(self.graph.as_ptr())
        })?))
    }
    pub(super) fn process(&mut self, mut rgb: Option<AVFrame>) -> Result<Vec<AVFrame>, MediaError> {
        let flushing = rgb.is_none();
        let ptr = match rgb.as_mut() {
            Some(frame) => {
                frame.set_pts(self.sent);
                self.sent += 1;
                frame.as_mut_ptr()
            }
            None => std::ptr::null_mut(),
        };
        let status = unsafe { lumit_vk_export_send(self.graph.as_ptr(), ptr) };
        if status < 0 {
            return Err(MediaError::Ffmpeg(format!("submit export image: {status}")));
        }
        let mut frames = Vec::new();
        loop {
            let mut yuv = AVFrame::new();
            match unsafe { lumit_vk_export_receive(self.graph.as_ptr(), yuv.as_mut_ptr()) } {
                0 => break,
                1 => {
                    self.received += 1;
                    frames.push(yuv);
                }
                error => return Err(MediaError::Ffmpeg(format!("convert export image: {error}"))),
            }
        }
        if self.received > self.sent || (flushing && self.received != self.sent) {
            return Err(MediaError::Ffmpeg(format!(
                "Vulkan converter returned {} pictures for {} inputs",
                self.received, self.sent
            )));
        }
        Ok(frames)
    }
}

impl Encoder {
    pub fn open_vulkan(
        path: &Path,
        v: &VideoSettings,
        audio: Option<&AudioSettings>,
        languages: &[String],
        metadata: &Metadata,
        device: &MediaDevice,
    ) -> Result<Self, MediaError> {
        super::subtitles::open_using(
            path,
            Some(v),
            audio,
            0,
            languages,
            metadata,
            |out, v, global| {
                let setup = || {
                    let name = match v.codec {
                        VideoCodec::H264 => "h264_vulkan",
                        VideoCodec::Hevc => "hevc_vulkan",
                        _ => {
                            return Err(MediaError::Ffmpeg(
                                "unsupported Vulkan export codec".into(),
                            ))
                        }
                    };
                    if v.depth != super::BitDepth::Eight
                        || v.colour != super::ColourTags::Bt709
                        || !(v.width > 0
                            && v.height > 0
                            && v.width <= i32::MAX as u32
                            && v.height <= i32::MAX as u32)
                    {
                        return Err(MediaError::Ffmpeg(
                            "Vulkan delivery needs an eight-bit video of valid dimensions".into(),
                        ));
                    }
                    let mut graph = Conversion::open(device, v)?;
                    let pool =
                        reference(unsafe { lumit_vk_export_yuv_pool(graph.graph.as_ptr()) })?;
                    // Some drivers accept a context and fail only when the
                    // first image reaches the encoder. Exercise the complete
                    // graph before adding a stream to the muxer.
                    let mut probe = super::video_context(name, v, false, Some(&pool))?;
                    let mut black = AVFrame::new();
                    black.set_format(ffi::AV_PIX_FMT_RGB0);
                    black.set_width(v.width as i32);
                    black.set_height(v.height as i32);
                    black.alloc_buffer()?;
                    // RGB0 is a single plane in FFmpeg-managed writable storage.
                    let len = (black.linesize[0] as usize)
                        .checked_mul(v.height as usize)
                        .ok_or_else(|| MediaError::Ffmpeg("export dimensions overflow".into()))?;
                    unsafe { std::ptr::write_bytes(black.data[0], 0, len) };
                    let mut rgb = graph.rgb()?.allocate()?;
                    rgb.hwframe_transfer_data(&black)?;
                    let mut pictures = graph.process(Some(rgb))?;
                    pictures.extend(graph.process(None)?);
                    for mut image in pictures {
                        image.set_pts(0);
                        probe.send_frame(Some(&image))?;
                        super::discard_packets(&mut probe, false)?;
                    }
                    probe.send_frame(None)?;
                    super::discard_packets(&mut probe, true)?;
                    drop(probe);
                    let graph = Conversion::open(device, v)?;
                    let pool =
                        reference(unsafe { lumit_vk_export_yuv_pool(graph.graph.as_ptr()) })?;
                    let ctx = super::video_context(name, v, global, Some(&pool))?;
                    Ok((name, ctx, graph))
                };
                match setup() {
                    Ok((name, ctx, graph)) => super::video_track(
                        out,
                        v,
                        name,
                        ctx,
                        Some(super::VideoInput::Vulkan(graph)),
                    ),
                    Err(e) => {
                        use std::io::Write;
                        let _ = writeln!(std::io::stderr(), "Vulkan export unavailable: {e}");
                        super::open_video(out, v, global)
                    }
                }
            },
        )
    }

    pub fn export_pool(&self) -> Option<ExportPool> {
        if let super::VideoInput::Vulkan(graph) = &self.video.as_ref()?.input {
            graph.rgb().ok()
        } else {
            None
        }
    }

    pub fn write_vulkan(&mut self, frame: AVFrame) -> Result<(), MediaError> {
        let track = self
            .video
            .as_mut()
            .ok_or_else(|| MediaError::Ffmpeg("missing video track".into()))?;
        let super::VideoInput::Vulkan(graph) = &mut track.input else {
            return Err(MediaError::Ffmpeg(
                "encoder does not accept Vulkan frames".into(),
            ));
        };
        for yuv in graph.process(Some(frame))? {
            super::write_video_frame(track, &mut self.output, yuv)?;
        }
        Ok(())
    }
}

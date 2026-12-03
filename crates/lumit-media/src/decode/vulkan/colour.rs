use crate::MediaError;
use rsmpeg::{avutil::AVFrame, ffi};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;

extern "C" {
    fn lumit_vk_sample_acquire(
        frame: *mut ffi::AVFrame,
        device: *mut c_void,
        family: u32,
        texture: *mut u64,
        timeline: *mut u64,
        ready: *mut u64,
    ) -> i32;
    fn lumit_vk_sample_release(frame: *mut ffi::AVFrame, timeline: u64, ready: u64);
    fn lumit_vk_colour_create(
        device: *mut ffi::AVBufferRef,
        error: *mut c_char,
        capacity: usize,
    ) -> *mut c_void;
    fn lumit_vk_colour_frame(
        converter: *mut c_void,
        input: *mut ffi::AVFrame,
        output: *mut ffi::AVFrame,
        matrix: *const i32,
        width: i32,
        height: i32,
        error: *mut c_char,
        capacity: usize,
    ) -> i32;
    fn lumit_vk_colour_drop(converter: *mut c_void);
}

/// Keeps the exported image and its semaphore alive until the GPU consumer
/// releases them. Use only as a sampled texture, in SHADER_READ_ONLY_OPTIMAL.
pub struct SampledImage {
    frame: AVFrame,
    image: u64,
    timeline: u64,
    ready: u64,
    width: u32,
    height: u32,
}

impl SampledImage {
    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn image(&self) -> u64 {
        self.image
    }

    pub fn ready(&self) -> u64 {
        self.ready
    }

    pub fn timeline(&self) -> u64 {
        self.timeline
    }

    /// # Safety
    /// The consumer must retain this lease until its submitted GPU work is
    /// finished. It must wait on the producer timeline before sampling.
    #[allow(unsafe_code)]
    pub unsafe fn acquire(
        mut frame: AVFrame,
        device: *mut c_void,
        family: u32,
    ) -> Result<Self, MediaError> {
        let (mut image, mut timeline, mut ready) = (0, 0, 0);
        if unsafe {
            lumit_vk_sample_acquire(
                frame.as_mut_ptr(),
                device,
                family,
                &mut image,
                &mut timeline,
                &mut ready,
            )
        } != 0
        {
            return Err(MediaError::Ffmpeg(
                "Vulkan image cannot be sampled on the render device".into(),
            ));
        }
        Ok(Self {
            image,
            timeline,
            ready,
            width: frame.width as u32,
            height: frame.height as u32,
            frame,
        })
    }
}

impl Drop for SampledImage {
    fn drop(&mut self) {
        // SAFETY: this object owns the frame and the reserved timeline value.
        #[allow(unsafe_code)]
        unsafe {
            lumit_vk_sample_release(self.frame.as_mut_ptr(), self.timeline, self.ready)
        }
    }
}

/// A persistent colour pipeline for planar and semiplanar YUV Vulkan images from one device.
/// The returned RGBA frame carries its producer's timeline semaphore. Other
/// layouts must go through a consumer that understands that format.
#[derive(Default)]
pub struct VulkanColour(Option<NonNull<c_void>>);

// The native converter holds device objects without thread affinity. All
// operations, including queue submission and destruction, take unique access.
#[allow(unsafe_code)]
unsafe impl Send for VulkanColour {}

impl VulkanColour {
    pub fn rgba(&mut self, input: AVFrame) -> Result<AVFrame, MediaError> {
        self.rgba_sized(input, None)
    }

    /// Convert and area-filter the visible picture directly into the preview
    /// image. The output follows the same sizing rules as the software reader.
    pub fn rgba_sized(
        &mut self,
        mut input: AVFrame,
        target_width: Option<u32>,
    ) -> Result<AVFrame, MediaError> {
        if input.format != ffi::AV_PIX_FMT_VULKAN
            || input.hw_frames_ctx.is_null()
            || input.data[0].is_null()
        {
            return Err(MediaError::Ffmpeg(
                "colour conversion requires a Vulkan hardware frame".into(),
            ));
        }
        let mut error = [0; 256];
        let mut output = AVFrame::new();
        let (width, height) = target_width
            .filter(|w| *w < input.width as u32)
            .map_or((input.width, input.height), |w| {
                crate::decode::scaled_size(input.width, input.height, Some(w), None)
            });
        // SAFETY: the hardware frame owns the pool and device for this call.
        // The native converter takes independent references to all objects
        // used by pending submissions, and leaves output owned by Rust.
        #[allow(unsafe_code)]
        unsafe {
            let pool = (*input.hw_frames_ctx).data.cast::<ffi::AVHWFramesContext>();
            let descriptor = ffi::av_pix_fmt_desc_get((*pool).sw_format)
                .as_ref()
                .ok_or_else(|| MediaError::Ffmpeg("unknown Vulkan video pixel format".into()))?;
            let depth = descriptor.comp[0].depth as u32;
            if !(8..=16).contains(&depth) {
                return Err(MediaError::Ffmpeg(
                    "unsupported Vulkan component depth".into(),
                ));
            }
            let matrix = crate::decode::scaler::vulkan_shader_matrix(
                crate::probe::yuv_matrix(input.colorspace, input.height),
                input.color_range == ffi::AVCOL_RANGE_JPEG,
                depth,
            );
            let converter = match self.0 {
                Some(owned) => owned,
                None => {
                    let ptr =
                        lumit_vk_colour_create((*pool).device_ref, error.as_mut_ptr(), error.len());
                    let owned = NonNull::new(ptr).ok_or_else(|| {
                        MediaError::Ffmpeg(
                            CStr::from_ptr(error.as_ptr())
                                .to_string_lossy()
                                .into_owned(),
                        )
                    })?;
                    self.0 = Some(owned);
                    owned
                }
            };
            if lumit_vk_colour_frame(
                converter.as_ptr(),
                input.as_mut_ptr(),
                output.as_mut_ptr(),
                matrix.as_ptr(),
                width,
                height,
                error.as_mut_ptr(),
                error.len(),
            ) != 0
            {
                return Err(MediaError::Ffmpeg(
                    CStr::from_ptr(error.as_ptr())
                        .to_string_lossy()
                        .into_owned(),
                ));
            }
        }
        Ok(output)
    }
}

impl Drop for VulkanColour {
    fn drop(&mut self) {
        if let Some(converter) = self.0 {
            // SAFETY: the converter is uniquely owned and this is its last use.
            #[allow(unsafe_code)]
            unsafe {
                lumit_vk_colour_drop(converter.as_ptr())
            };
        }
    }
}

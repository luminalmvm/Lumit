//! Exact-seek media input for a Vulkan consumer. The returned AVFrame retains
//! the decoder's image and timeline semaphore until the consumer releases it.
use super::{hw::HwKind, FrameIndex, MediaSource, VideoDecoder};
use crate::MediaError;
pub use rsmpeg::avutil::{AVFrame, AVHWDeviceContext};
use rsmpeg::ffi;

#[cfg(feature = "desktop-vulkan")]
mod colour;
#[cfg(feature = "desktop-vulkan")]
pub use colour::{SampledImage, VulkanColour};
#[cfg(feature = "desktop-vulkan")]
pub mod renderer_device;

pub struct VulkanVideoDecoder(VideoDecoder);

impl VulkanVideoDecoder {
    /// Use the Vulkan device chosen by the caller so multiple clips can share
    /// the device used to process their images.
    pub fn open(
        source: impl Into<MediaSource>,
        index: FrameIndex,
        device: &AVHWDeviceContext,
    ) -> Result<Self, MediaError> {
        // SAFETY: the AVBufferRef owned by AVHWDeviceContext contains the
        // corresponding FFmpeg device struct for its entire lifetime.
        #[allow(unsafe_code)]
        let is_vulkan = unsafe {
            device
                .data
                .cast::<ffi::AVHWDeviceContext>()
                .as_ref()
                .is_some_and(|context| context.type_ == ffi::AV_HWDEVICE_TYPE_VULKAN)
        };
        if !is_vulkan {
            return Err(MediaError::Ffmpeg(
                "Vulkan video requires a Vulkan device".into(),
            ));
        }
        let reader = VideoDecoder::open_on(source, index, Some(HwKind::Vulkan(device)))?;
        if !reader.index.interpret.is_plain()
            || reader.own.is_some()
            || reader.turns != 0
            || reader.run.is_some()
        {
            return Err(MediaError::Ffmpeg(
                "source requires frame interpretation before Vulkan sampling".into(),
            ));
        }
        Ok(Self(reader))
    }

    /// Return the exact source frame in FFmpeg's AV_PIX_FMT_VULKAN format.
    /// Consumers must honour its image layout, queue ownership and semaphore
    /// values, and retain the reference until their GPU access is complete.
    pub fn frame(&mut self, n: usize) -> Result<AVFrame, MediaError> {
        self.0.decode_exact(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires a Vulkan Video adapter and LUMIT_VULKAN_TEST_MEDIA"]
    fn exact_gpu_frames_agree_with_software_after_seeking() {
        let path = PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").unwrap());
        let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
        let index = crate::index::load_or_build_index(&path, cache.as_deref()).unwrap();
        let count = index.frame_count();
        assert!(count >= 8);
        let device =
            AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_VULKAN, None, None, 0).unwrap();
        let mut gpu = VulkanVideoDecoder::open(&path, index.clone(), &device).unwrap();
        let mut software = VideoDecoder::open_with(&path, index.clone(), false).unwrap();
        let mut held = Vec::new();
        #[cfg(feature = "desktop-vulkan")]
        let mut colour = VulkanColour::default();
        #[cfg(feature = "desktop-vulkan")]
        let mut converted = Vec::new();
        for n in [count / 50, count / 2, count - count / 50 - 1, count / 2] {
            let frame = gpu.frame(n).unwrap();
            assert_eq!(frame.pts, index.pts_of_frame(n).unwrap());
            assert_eq!(frame.format, ffi::AV_PIX_FMT_VULKAN);
            #[cfg(feature = "desktop-vulkan")]
            converted.push((n, colour.rgba(frame.clone()).unwrap()));
            held.push((n, frame));
        }
        #[cfg(feature = "desktop-vulkan")]
        {
            drop(colour);
            for (n, frame) in converted {
                assert_eq!(frame.format, ffi::AV_PIX_FMT_VULKAN);
                assert_eq!(frame.pts, index.pts_of_frame(n).unwrap());
                let mut download = AVFrame::new();
                download.hwframe_transfer_data(&frame).unwrap();
                let actual = super::super::hw::flat(&download).unwrap();
                let expected = software.frame_rgba(n, None).unwrap();
                assert_eq!(actual.len(), expected.rgba.len());
                let worst = actual
                    .iter()
                    .zip(&expected.rgba)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                assert_eq!(worst, Some(0), "RGBA differs for frame {n}");
                eprintln!("frame {n}: exact GPU RGBA match");
            }
        }
        drop((gpu, device));
        let mut scalers = super::super::scaler::Scalers::default();
        for (n, frame) in held {
            let expected = software.decode_exact(n).unwrap();
            let mut download = AVFrame::new();
            download.hwframe_transfer_data(&frame).unwrap();
            let planar = scalers.repack(&download, expected.format).unwrap();
            let actual = super::super::hw::flat(&planar).unwrap();
            let reference = super::super::hw::flat(&expected).unwrap();
            assert!(actual == reference, "decoded planes differ for frame {n}");
            eprintln!("frame {n}: exact software sample match");
        }
    }
}

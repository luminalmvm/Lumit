use super::VideoDecoder;
#[cfg(any(feature = "desktop-vulkan", test))]
use super::{backend::Decoder, hw::Vulkan, FrameIndex, MediaSource};
use crate::MediaError;
use rsmpeg::avutil::AVFrame;
#[cfg(test)]
use rsmpeg::avutil::AVHWDeviceContext;
#[cfg(test)]
use rsmpeg::ffi;

#[cfg(feature = "desktop-vulkan")]
pub mod colour;
#[cfg(feature = "desktop-vulkan")]
pub mod renderer_device;

#[derive(Clone)]
pub struct DecodedPicture(#[cfg_attr(not(feature = "desktop-vulkan"), allow(dead_code))] AVFrame);

pub struct VulkanVideoDecoder(VideoDecoder);

impl VulkanVideoDecoder {
    #[cfg(feature = "desktop-vulkan")]
    pub fn open(
        source: impl Into<MediaSource>,
        index: FrameIndex,
        device: &renderer_device::MediaDevice,
    ) -> Result<Self, MediaError> {
        Self::from_device(source, index, device.decoder())
    }

    #[cfg(any(feature = "desktop-vulkan", test))]
    fn from_device(
        source: impl Into<MediaSource>,
        index: FrameIndex,
        device: Vulkan,
    ) -> Result<Self, MediaError> {
        let (reader, _) =
            VideoDecoder::open_reader(source, index, Decoder::Vulkan, Some(device), None, false)?;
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

    #[must_use]
    pub fn card_bytes(&self) -> u64 {
        self.0.card_bytes()
    }

    pub fn frame(&mut self, n: usize) -> Result<DecodedPicture, MediaError> {
        self.0.decode_exact(n).map(DecodedPicture)
    }

    pub fn sequential_start(&self, n: usize) -> Option<usize> {
        let next = self.0.next_sequential?;
        (next < n && self.0.index.nearest_keyframe_at_or_before(n) <= next).then_some(next)
    }

    pub fn frame_until(
        &mut self,
        n: usize,
        interrupted: impl Fn() -> bool,
    ) -> Result<DecodedPicture, MediaError> {
        self.0
            .decode_exact_until(n, interrupted)
            .map(DecodedPicture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    #[ignore = "requires a Vulkan Video adapter and LUMIT_VULKAN_TEST_MEDIA"]
    fn exact_gpu_frames_agree_with_software_after_seeking() -> Result<(), Box<dyn std::error::Error>>
    {
        let path =
            PathBuf::from(std::env::var_os("LUMIT_VULKAN_TEST_MEDIA").ok_or("missing test media")?);
        let cache = std::env::var_os("LUMIT_VULKAN_TEST_INDEX").map(PathBuf::from);
        let index = crate::index::load_or_build_index(&path, cache.as_deref())?;
        let count = index.frame_count();
        assert!(count >= 8);
        let device = AVHWDeviceContext::create(ffi::AV_HWDEVICE_TYPE_VULKAN, None, None, 0)?;
        let mut gpu = VulkanVideoDecoder::from_device(
            &path,
            index.clone(),
            Vulkan {
                context: device,
                operations: u32::MAX,
                #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
                device: None,
            },
        )?;
        let mut software = VideoDecoder::open_with(&path, index.clone(), false)?;
        let mut held = Vec::new();
        #[cfg(feature = "desktop-vulkan")]
        let mut colour = colour::VulkanColour::default();
        #[cfg(feature = "desktop-vulkan")]
        let mut converted = Vec::new();
        for n in [count / 50, count / 2, count - count / 50 - 1, count / 2] {
            let frame = gpu.frame(n)?;
            assert_eq!(
                frame.0.pts,
                index.pts_of_frame(n).ok_or("missing frame timestamp")?
            );
            assert_eq!(frame.0.format, ffi::AV_PIX_FMT_VULKAN);
            #[cfg(feature = "desktop-vulkan")]
            converted.push((n, colour.rgba_sized(frame.0.clone(), None)?));
            held.push((n, frame));
        }
        #[cfg(feature = "desktop-vulkan")]
        {
            for (n, frame) in converted {
                assert_eq!(frame.format, ffi::AV_PIX_FMT_VULKAN);
                assert_eq!(
                    frame.pts,
                    index.pts_of_frame(n).ok_or("missing frame timestamp")?
                );
                let mut download = AVFrame::new();
                download.hwframe_transfer_data(&frame)?;
                let actual = super::super::hw::flat(&download).ok_or("missing pixels")?;
                let expected = software.frame_rgba(n, None)?;
                assert_eq!(actual.len(), expected.rgba.len());
                let worst = actual
                    .iter()
                    .zip(&expected.rgba)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max();
                assert_eq!(worst, Some(0), "RGBA differs for frame {n}");
                eprintln!("frame {n}: exact GPU RGBA match");
            }
            let n = count / 2;
            let reference = software.frame_rgba(n, None)?;
            let target = reference.width / 3 + 1;
            let (reduced, bytes) = colour.rgba_and_input_bytes(gpu.frame(n)?, Some(target))?;
            assert!(bytes >= u64::from(reference.width) * u64::from(reference.height));
            let (w, h) = (reduced.0.width as u32, reduced.0.height as u32);
            assert_eq!(w, target);
            assert_eq!(h, (reference.height * w / reference.width).max(2) & !1);
            let mut download = AVFrame::new();
            download.hwframe_transfer_data(&reduced.0)?;
            let actual = super::super::hw::flat(&download).ok_or("missing pixels")?;
            for y in [0, h / 2, h - 1] {
                for x in [0, w / 2, w - 1] {
                    let left = x * reference.width;
                    let top = y * reference.height;
                    let right = left + reference.width;
                    let bottom = top + reference.height;
                    let mut sum = [0u64; 4];
                    for j in top / h..bottom.div_ceil(h) {
                        for i in left / w..right.div_ceil(w) {
                            let dx = right.min((i + 1) * w) - left.max(i * w);
                            let dy = bottom.min((j + 1) * h) - top.max(j * h);
                            let offset = ((j * reference.width + i) * 4) as usize;
                            for (c, total) in sum.iter_mut().enumerate() {
                                *total += u64::from(reference.rgba[offset + c])
                                    * u64::from(dx)
                                    * u64::from(dy);
                            }
                        }
                    }
                    let area = u64::from(reference.width) * u64::from(reference.height);
                    for (c, total) in sum.into_iter().enumerate() {
                        let expected = ((total + area / 2) / area) as u8;
                        assert!(actual[((y * w + x) * 4) as usize + c].abs_diff(expected) <= 1);
                    }
                }
            }
        }
        drop(gpu);
        let mut scalers = super::super::scaler::Scalers::default();
        for (n, frame) in held {
            let expected = software.decode_exact(n)?;
            let mut download = AVFrame::new();
            download.hwframe_transfer_data(&frame.0)?;
            let planar = scalers.repack(&download, expected.format)?;
            let actual = super::super::hw::flat(&planar).ok_or("missing pixels")?;
            let reference = super::super::hw::flat(&expected).ok_or("missing pixels")?;
            assert!(actual == reference, "decoded planes differ for frame {n}");
            eprintln!("frame {n}: exact software sample match");
        }
        Ok(())
    }
}

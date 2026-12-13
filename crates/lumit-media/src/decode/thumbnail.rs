//! A small RGBA tap used for source analysis. The NVDEC decoder can resize
//! before transferring its output, avoiding a full-size download and repack.
use super::{DecodedFrame, FrameIndex, MediaError, MediaSource, VideoDecoder};
use rsmpeg::avcodec::{AVCodec, AVCodecContext, AVCodecParameters};
use rsmpeg::avutil::AVDictionary;
use rsmpeg::ffi;
use std::ffi::CString;
use std::ops::Range;

pub struct ThumbnailDecoder {
    reader: VideoDecoder,
    width: u32,
    reduced: bool,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    colour: Option<super::vulkan::VulkanColour>,
}

impl ThumbnailDecoder {
    pub fn open(src: &MediaSource, index: FrameIndex, width: u32) -> Result<Self, MediaError> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if super::hardware_decode_enabled() && src.interpret.is_plain() {
            if let Some(device) = super::vulkan::renderer_device::MediaDevice::for_cpu_reader() {
                if let Ok(mut reader) = VideoDecoder::open_on(
                    src,
                    index.clone(),
                    Some(super::hw::HwKind::Vulkan(&device.reference())),
                ) {
                    if reader.own.is_none() && reader.run.is_none() && reader.turns == 0 {
                        reader._media_device = Some(device);
                        return Ok(Self {
                            reader,
                            width,
                            reduced: true,
                            colour: Some(Default::default()),
                        });
                    }
                }
            }
        }
        let (reader, reduced) = VideoDecoder::open_platform_reader(
            src,
            index,
            super::hardware_decode_enabled(),
            Some(width),
        )?;
        Ok(Self {
            reader,
            width,
            reduced,
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            colour: None,
        })
    }

    /// Whether this analysis reader is using the fixed-function resize path.
    pub fn hardware_resized(&self) -> bool {
        self.reduced
    }

    pub fn frame_count(&self) -> usize {
        self.reader.frame_count()
    }

    pub fn for_frames(
        &mut self,
        frames: Range<usize>,
        mut receive: impl FnMut(DecodedFrame),
    ) -> Result<(), MediaError> {
        let mut frames = frames;
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        while let Some(colour) = &mut self.colour {
            if frames.is_empty() {
                return Ok(());
            }
            let end = frames.end.min(frames.start.saturating_add(3));
            let batch = (frames.start..end)
                .map(|frame| colour.rgba_sized(self.reader.decode_exact(frame)?, Some(self.width)))
                .collect::<Result<Vec<_>, _>>()
                .and_then(|images| {
                    images
                        .into_iter()
                        .map(vulkan_pixels)
                        .collect::<Result<Vec<_>, _>>()
                });
            let Ok(batch) = batch else {
                self.reopen_reader()?;
                break;
            };
            batch.into_iter().for_each(&mut receive);
            frames.start = end;
        }
        for frame in &mut frames {
            receive(self.frame(frame)?);
        }
        Ok(())
    }

    pub fn frame(&mut self, n: usize) -> Result<DecodedFrame, MediaError> {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if let Some(colour) = &mut self.colour {
            let image = self
                .reader
                .decode_exact(n)
                .and_then(|frame| colour.rgba_sized(frame, Some(self.width)))
                .and_then(vulkan_pixels);
            if image.is_ok() {
                return image;
            }
            self.reopen_reader()?;
        }
        match self.reader.frame_rgba(n, Some(self.width)) {
            Err(_) if self.reduced => {
                // A codec may open before the driver's capabilities, or a new
                // sequence header, are known. Retry the same indexed timestamp.
                self.reader = VideoDecoder::open(&self.reader.src, self.reader.index.clone())?;
                self.reduced = false;
                self.reader.frame_rgba(n, Some(self.width))
            }
            result => result,
        }
    }

    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    fn reopen_reader(&mut self) -> Result<(), MediaError> {
        self.reader = VideoDecoder::open(&self.reader.src, self.reader.index.clone())?;
        self.colour = None;
        self.reduced = false;
        Ok(())
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
fn vulkan_pixels(small: rsmpeg::avutil::AVFrame) -> Result<DecodedFrame, MediaError> {
    let mut host = rsmpeg::avutil::AVFrame::new();
    host.hwframe_transfer_data(&small)?;
    Ok(DecodedFrame {
        width: small.width as u32,
        height: small.height as u32,
        rgba: super::hw::flat(&host)
            .ok_or_else(|| MediaError::Ffmpeg("invalid RGBA thumbnail".into()))?,
        format: super::PixelFormat::Srgb8,
    })
}

pub(super) fn reduced_decoder(
    par: &AVCodecParameters,
    time_base: ffi::AVRational,
    target: u32,
) -> Option<AVCodecContext> {
    let name = match par.codec_id {
        ffi::AV_CODEC_ID_HEVC => c"hevc_cuvid",
        ffi::AV_CODEC_ID_H264 => c"h264_cuvid",
        _ => return None,
    };
    if !matches!(
        par.field_order,
        ffi::AV_FIELD_UNKNOWN | ffi::AV_FIELD_PROGRESSIVE
    ) || !matches!(
        par.format,
        ffi::AV_PIX_FMT_YUV420P | ffi::AV_PIX_FMT_YUV420P10LE
    ) || par.color_range == ffi::AVCOL_RANGE_JPEG
    {
        return None;
    }
    // Keep an oversampled image for the histogram. Exact halves preserve the
    // aspect ratio and chroma alignment. Keep HD above the scaler's BT.709
    // fallback threshold when the stream doesn't name its matrix.
    let (mut w, mut h) = (par.width, par.height);
    // Keep at least eight input samples across each final thumbnail pixel.
    // A wide VOD otherwise downloads an HD surface for a 24-pixel strip.
    while w % 4 == 0
        && h % 4 == 0
        && w.min(h) / 2 >= 64
        && (w / 2) as u32 >= target.saturating_mul(8)
        && (par.color_space != ffi::AVCOL_SPC_UNSPECIFIED || par.height < 720 || h / 2 >= 720)
    {
        w /= 2;
        h /= 2;
    }
    if w == par.width {
        return None;
    }
    let codec = AVCodec::find_decoder_by_name(name)?;
    let mut ctx = AVCodecContext::new(&codec);
    ctx.apply_codecpar(par).ok()?;
    ctx.set_pkt_timebase(time_base);
    let dimensions = CString::new(format!("{w}x{h}")).ok()?;
    let options = AVDictionary::new(c"resize", &dimensions, 0);
    if ctx.open(Some(options)).ok()?.is_some() {
        return None;
    }
    Some(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{build_frame_index, tests_support::ffmpeg_bin};

    #[test]
    fn small_analysis_frames_follow_indexed_pts_across_b_frames_and_seeks() {
        let Some(ffmpeg) = ffmpeg_bin() else { return };
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("frame-colors.mp4");
        // Each picture has a different luma, including consecutive B frames.
        let status = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "nullsrc=s=32x18:r=24,geq=lum='16+mod(N*53,216)':cb=128:cr=128,scale=1920:1080",
                "-frames:v",
                "36",
                "-c:v",
                "libx264",
                "-g",
                "12",
                "-bf",
                "3",
                "-colorspace",
                "bt709",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&file)
            .status()
            .unwrap();
        assert!(status.success());
        let index = build_frame_index(&file).unwrap();
        let src = MediaSource::from(&file);
        let mut reference = VideoDecoder::open_with(&src, index.clone(), false).unwrap();
        let mut small = ThumbnailDecoder::open(&src, index, 24).unwrap();
        for n in (0..36).chain([25, 26, 13, 35, 9]) {
            let frame = small.frame(n).unwrap();
            let original = reference.frame_rgba(n, Some(24)).unwrap();
            assert_eq!(
                (frame.width, frame.height),
                (original.width, original.height)
            );
            assert!(
                frame
                    .rgba
                    .iter()
                    .zip(&original.rgba)
                    .all(|(a, b)| a.abs_diff(*b) <= 2),
                "analysis color belongs to the wrong frame at {n}"
            );
        }
    }
}

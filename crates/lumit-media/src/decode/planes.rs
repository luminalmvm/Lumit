use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;

use super::scaler::Matrix;
use super::{unsafe_plane_slice, VideoDecoder};
use crate::MediaError;

pub struct YuvFrame {
    pub width: u32,
    pub height: u32,
    pub across: u32,
    pub down: u32,
    pub wide: bool,
    pub planes: [Vec<u8>; 3],
    #[cfg(all(windows, feature = "vulkan-video"))]
    pub video: Option<lumit_gpu::video::VideoFrame>,
    pub matrix: [i32; 7],
}

impl YuvFrame {
    #[must_use]
    pub fn is_whole(&self) -> bool {
        #[cfg(all(windows, feature = "vulkan-video"))]
        if self.video.is_some() {
            return true;
        }
        !self.planes[0].is_empty()
    }
}

impl VideoDecoder {
    pub fn frame_yuv(&mut self, n: usize) -> Result<Option<YuvFrame>, MediaError> {
        if self.turns != 0 || !self.index.interpret.is_plain() {
            return Ok(None);
        }
        let frame = self.frame_for_planes(n)?;
        #[cfg(lumit_ffmpeg_vulkan)]
        if frame.format == ffi::AV_PIX_FMT_VULKAN {
            let host = match self.transfer_video(&frame) {
                Ok(Some(video)) => return Ok(Some(video)),
                Ok(None) => self
                    .download(n, frame)
                    .or_else(|e| self.again_in_software(n, e))?,
                Err(e) => self.again_in_software(n, e)?,
            };
            return yuv_of(&host);
        }
        yuv_of(&frame)
    }
}

fn yuv_of(frame: &AVFrame) -> Result<Option<YuvFrame>, MediaError> {
    let (across, down, full, wide, interleaved) = match frame.format {
        ffi::AV_PIX_FMT_YUV420P => (1, 1, false, false, false),
        ffi::AV_PIX_FMT_YUVJ420P => (1, 1, true, false, false),
        ffi::AV_PIX_FMT_YUV422P => (1, 0, false, false, false),
        ffi::AV_PIX_FMT_YUVJ422P => (1, 0, true, false, false),
        ffi::AV_PIX_FMT_YUV444P => (0, 0, false, false, false),
        ffi::AV_PIX_FMT_YUVJ444P => (0, 0, true, false, false),
        ffi::AV_PIX_FMT_P010LE => (1, 1, false, true, true),
        ffi::AV_PIX_FMT_P210LE => (1, 0, false, true, true),
        _ => return Ok(None),
    };
    let (Ok(w), Ok(h)) = (u32::try_from(frame.width), u32::try_from(frame.height)) else {
        return Ok(None);
    };
    let cw = (w + (1 << across) - 1) >> across;
    let ch = (h + (1 << down) - 1) >> down;
    let bytes = if wide { 2 } else { 1 };
    let chroma = if interleaved { 2 * bytes } else { bytes };
    let shapes = [
        (w * bytes, h),
        (cw * chroma, ch),
        if interleaved {
            (0, 0)
        } else {
            (cw * chroma, ch)
        },
    ];
    let mut planes: [Vec<u8>; 3] = Default::default();
    for (i, (plane, (row, rows))) in planes.iter_mut().zip(shapes).enumerate() {
        if rows == 0 {
            continue;
        }
        let (row, rows) = (row as usize, rows as usize);
        let stride = usize::try_from(frame.linesize[i]).unwrap_or(0);
        if stride < row {
            return Ok(None);
        }
        let data = unsafe_plane_slice(frame, i, stride * (rows - 1) + row)?;
        plane.reserve_exact(row * rows);
        for r in data.chunks(stride).take(rows) {
            plane.extend_from_slice(r.get(..row).unwrap_or_default());
        }
    }
    let matrix = crate::probe::yuv_matrix(frame.colorspace, frame.height);
    let full = full || frame.color_range == ffi::AVCOL_RANGE_JPEG;
    let m = Matrix::new(matrix, full, wide);
    Ok(Some(YuvFrame {
        width: w,
        height: h,
        across,
        down,
        wide,
        planes,
        #[cfg(all(windows, feature = "vulkan-video"))]
        video: None,
        matrix: [m.grey, m.ky, m.oy, m.rv, m.gu, m.gv, m.bu],
    }))
}

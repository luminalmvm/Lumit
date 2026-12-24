use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;

use super::scaler::{Matrix, DEEP};
use super::{scaled_size, unsafe_plane_slice, VideoDecoder};
use crate::MediaError;

pub struct YuvFrame {
    pub width: u32,
    pub height: u32,
    pub natural: (u32, u32),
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
    pub fn frame_yuv(
        &mut self,
        n: usize,
        target_width: Option<u32>,
    ) -> Result<Option<YuvFrame>, MediaError> {
        if self.turns != 0 || !self.index.interpret.is_plain() {
            return Ok(None);
        }
        let frame = self.frame_for_planes(n)?;
        let (w, h) = (frame.width, frame.height);
        if self
            .own
            .is_some_and(|own| Ok(own.0) != w.try_into() || Ok(own.1) != h.try_into())
        {
            return Ok(None);
        }
        let (dst_w, dst_h) = scaled_size(w, h, target_width, None);
        #[cfg(lumit_ffmpeg_vulkan)]
        let frame = if frame.format == ffi::AV_PIX_FMT_VULKAN {
            let sent = if (dst_w, dst_h) == (w, h) {
                self.transfer_video(&frame)
            } else {
                Ok(None)
            };
            match sent {
                Ok(Some(video)) => return Ok(Some(video)),
                Ok(None) => self
                    .download(n, frame)
                    .or_else(|e| self.again_in_software(n, e))?,
                Err(e) => self.again_in_software(n, e)?,
            }
        } else {
            frame
        };
        if (dst_w, dst_h) == (w, h) {
            return yuv_of(&frame, &frame);
        }
        match self.scalers.yuv(&frame, dst_w, dst_h)? {
            Some(small) => yuv_of(small, &frame),
            None => Ok(None),
        }
    }
}

fn yuv_of(frame: &AVFrame, source: &AVFrame) -> Result<Option<YuvFrame>, MediaError> {
    let (across, down, full, wide, interleaved) = match frame.format {
        ffi::AV_PIX_FMT_YUV420P => (1, 1, false, false, false),
        ffi::AV_PIX_FMT_YUVJ420P => (1, 1, true, false, false),
        ffi::AV_PIX_FMT_YUV422P => (1, 0, false, false, false),
        ffi::AV_PIX_FMT_YUVJ422P => (1, 0, true, false, false),
        ffi::AV_PIX_FMT_YUV444P => (0, 0, false, false, false),
        ffi::AV_PIX_FMT_YUVJ444P => (0, 0, true, false, false),
        ffi::AV_PIX_FMT_YUV420P16LE => (1, 1, false, true, false),
        ffi::AV_PIX_FMT_YUV422P16LE => (1, 0, false, true, false),
        ffi::AV_PIX_FMT_YUV444P16LE => (0, 0, false, true, false),
        format => match DEEP.iter().find(|p| p.0 == format) {
            Some(p) => (p.1.into(), p.2.into(), false, true, p.4),
            None => return Ok(None),
        },
    };
    let up = DEEP.iter().find(|p| p.0 == frame.format).map_or(0, |p| p.3);
    let size = |f: &AVFrame| Some((f.width.try_into().ok()?, f.height.try_into().ok()?));
    let (Some((w, h)), Some(natural)) = (size(frame), size(source)) else {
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
            let r = r.get(..row).unwrap_or_default();
            if up == 0 {
                plane.extend_from_slice(r);
            } else {
                let at = plane.len();
                plane.resize(at + row, 0);
                let to = plane.get_mut(at..).unwrap_or_default();
                for (to, from) in to.chunks_exact_mut(2).zip(r.chunks_exact(2)) {
                    if let [a, b] = from {
                        let lifted = u16::from_le_bytes([*a, *b]) << up;
                        to.copy_from_slice(&lifted.to_le_bytes());
                    }
                }
            }
        }
    }
    let matrix = crate::probe::yuv_matrix(source.colorspace, source.height);
    let full = full || source.color_range == ffi::AVCOL_RANGE_JPEG;
    let m = Matrix::new(matrix, full, wide);
    Ok(Some(YuvFrame {
        width: w,
        height: h,
        natural,
        across,
        down,
        wide,
        planes,
        #[cfg(all(windows, feature = "vulkan-video"))]
        video: None,
        matrix: [m.grey, m.ky, m.oy, m.rv, m.gu, m.gv, m.bu],
    }))
}

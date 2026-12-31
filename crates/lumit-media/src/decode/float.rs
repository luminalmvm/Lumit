use rayon::prelude::*;
use rsmpeg::avutil::{AVFrame, AVPixFmtDescriptorRef};
use rsmpeg::ffi;

use super::{unsafe_plane_slice, DecodedFrame, PixelFormat};
use crate::MediaError;

struct Channel<'a> {
    plane: &'a [u8],
    stride: usize,
    step: usize,
    offset: usize,
    half: bool,
    big: bool,
}

impl Channel<'_> {
    fn at(&self, x: usize, y: usize) -> f32 {
        let i = y * self.stride + x * self.step + self.offset;
        if self.half {
            let b = self
                .plane
                .get(i..i + 2)
                .and_then(|b| <[u8; 2]>::try_from(b).ok());
            let b = b.unwrap_or_default();
            let bits = if self.big {
                u16::from_be_bytes(b)
            } else {
                u16::from_le_bytes(b)
            };
            return exr::prelude::f16::from_bits(bits).to_f32();
        }
        let b = self
            .plane
            .get(i..i + 4)
            .and_then(|b| <[u8; 4]>::try_from(b).ok());
        let b = b.unwrap_or_default();
        if self.big {
            f32::from_be_bytes(b)
        } else {
            f32::from_le_bytes(b)
        }
    }
}

fn channels(frame: &AVFrame) -> Result<[Option<Channel<'_>>; 4], MediaError> {
    let desc = AVPixFmtDescriptorRef::get(frame.format)
        .ok_or_else(|| MediaError::Ffmpeg("float frame of an unknown format".into()))?;
    let flag = |f: u32| desc.flags & u64::from(f) != 0;
    let alpha = flag(ffi::AV_PIX_FMT_FLAG_ALPHA);
    let count = usize::from(desc.nb_components);
    let height = usize::try_from(frame.height).unwrap_or(0);
    let channel = |i: usize| -> Result<Channel<'_>, MediaError> {
        let comp = desc
            .comp
            .get(i)
            .ok_or_else(|| MediaError::Ffmpeg("float frame missing a channel".into()))?;
        let plane = usize::try_from(comp.plane).unwrap_or(0);
        let stride = frame.linesize.get(plane).copied().unwrap_or(0);
        let stride = usize::try_from(stride).unwrap_or(0);
        Ok(Channel {
            plane: unsafe_plane_slice(frame, plane, stride.saturating_mul(height))?,
            stride,
            step: usize::try_from(comp.step).unwrap_or(0),
            offset: usize::try_from(comp.offset).unwrap_or(0),
            half: comp.depth == 16,
            big: flag(ffi::AV_PIX_FMT_FLAG_BE),
        })
    };
    let rgb = count.saturating_sub(usize::from(alpha)) >= 3;
    let colour = |c: usize| channel(if rgb { c } else { 0 });
    Ok([
        Some(colour(0)?),
        Some(colour(1)?),
        Some(colour(2)?),
        alpha
            .then(|| channel(count.saturating_sub(1)))
            .transpose()?,
    ])
}

fn span(i: usize, from: usize, to: usize) -> (usize, usize) {
    let lo = i * from / to.max(1);
    (lo, ((i + 1) * from / to.max(1)).max(lo + 1))
}

pub(super) fn rgba(frame: &AVFrame, dst_w: i32, dst_h: i32) -> Result<DecodedFrame, MediaError> {
    if frame.linesize.iter().any(|&stride| stride < 0) {
        let upright = super::fields::top_row_first(frame)
            .ok_or_else(|| MediaError::Ffmpeg("a picture could not be copied".into()))?;
        return rgba(&upright, dst_w, dst_h);
    }
    let size = |v: i32| usize::try_from(v).unwrap_or(0);
    let (sw, sh) = (size(frame.width), size(frame.height));
    let (dw, dh) = (size(dst_w).min(sw), size(dst_h).min(sh));
    let channels = channels(frame)?;
    let row = dw * 16;
    let mut rgba = vec![0u8; row * dh];
    rgba.par_chunks_mut(row.max(1))
        .enumerate()
        .for_each(|(y, out)| {
            let (y0, y1) = span(y, sh, dh);
            for (x, px) in out.chunks_exact_mut(16).enumerate() {
                let (x0, x1) = span(x, sw, dw);
                let n = ((y1 - y0) * (x1 - x0)) as f32;
                for (to, ch) in px.chunks_exact_mut(4).zip(&channels) {
                    let v = ch.as_ref().map_or(1.0, |ch| {
                        let mut sum = -0.0f32;
                        for y in y0..y1 {
                            for x in x0..x1 {
                                sum += super::depth::finite(ch.at(x, y));
                            }
                        }
                        sum / n
                    });
                    to.copy_from_slice(&v.to_le_bytes());
                }
            }
        });
    let frame = DecodedFrame {
        width: u32::try_from(dw).unwrap_or(0),
        height: u32::try_from(dh).unwrap_or(0),
        rgba,
        format: PixelFormat::LinearF32,
    };
    let size = |v: i32| u32::try_from(v).unwrap_or(0);
    Ok(crate::interpret::resize(frame, size(dst_w), size(dst_h)))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    #[test]
    fn a_picture_stored_from_its_bottom_row_up_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("float.pfm");
        let mut bytes = b"PF\n2 2\n-1.0\n".to_vec();
        for value in [
            0.25f32, 0.5, 0.75, 0.5, 0.5, 0.5, 1.0, 2.0, 3.0, 4.0, 4.0, 4.0,
        ] {
            bytes.extend(value.to_le_bytes());
        }
        std::fs::write(&file, bytes).unwrap();
        let index = crate::index::build_frame_index(&file).unwrap();
        let mut dec = crate::decode::VideoDecoder::open_with(&file, index, false).unwrap();
        let frame = dec.frame_rgba(0, None).unwrap();
        let read: Vec<f32> = frame
            .rgba
            .chunks(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect();
        let rows = [
            1.0, 2.0, 3.0, 1.0, 4.0, 4.0, 4.0, 1.0, 0.25, 0.5, 0.75, 1.0, 0.5, 0.5, 0.5, 1.0,
        ];
        assert_eq!(read, rows);
    }
}

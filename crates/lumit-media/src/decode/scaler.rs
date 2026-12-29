use rayon::prelude::*;
use rsmpeg::avutil::{AVFrame, AVPixFmtDescriptorRef};
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;

use super::{
    copy_tight_rows, unsafe_data_slice, unsafe_plane_slice, DecodedFrame, LumaFrame, PixelFormat,
};
use crate::MediaError;

/// What a kept context was made for. A frame that differs gets a new one.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Shape {
    src: (i32, i32, i32),
    dst: (i32, i32),
    colorspace: ffi::AVColorSpace,
}

impl Shape {
    fn of(frame: &AVFrame, dst_w: i32, dst_h: i32) -> Self {
        Self {
            src: (frame.width, frame.height, frame.format),
            dst: (dst_w, dst_h),
            colorspace: frame.colorspace,
        }
    }
}

/// A decoder's scalers and output frame, kept while its frames keep the same
/// shape, as making them every frame cost time and page faults.
#[derive(Default)]
pub(super) struct Scalers {
    rgba: Option<(Shape, SwsContext)>,
    /// Let go of while the decoder sits idle, so only decoders in use hold one.
    out: Option<AVFrame>,
    repack: Option<(Shape, ffi::AVPixelFormat, SwsContext)>,
    repack_frames: Vec<AVFrame>,
}

impl Scalers {
    pub(super) fn rgba(
        &mut self,
        frame: &AVFrame,
        dst_w: i32,
        dst_h: i32,
    ) -> Result<DecodedFrame, MediaError> {
        if is_float(frame.format) {
            return super::float::rgba(frame, dst_w, dst_h);
        }
        let width = u32::try_from(dst_w).unwrap_or(0);
        let height = u32::try_from(dst_h).unwrap_or(0);
        let deep = AVPixFmtDescriptorRef::get(frame.format).is_some_and(|d| d.comp[0].depth > 8);
        let done = |rgba| {
            Ok(DecodedFrame {
                width,
                height,
                rgba,
                format: if deep {
                    PixelFormat::Srgb16
                } else {
                    PixelFormat::Srgb8
                },
            })
        };
        // swscale reads darks up to 3 codes dark, so it only resizes and YUV turns into RGB here.
        let yuv = yuv_target(frame.format);
        let matrix = crate::probe::yuv_matrix(frame.colorspace, frame.height);
        let full = frame.color_range == ffi::AVCOL_RANGE_JPEG;
        if (frame.width, frame.height) == (dst_w, dst_h) {
            if let Some(rgba) = yuv_to_rgba(frame, matrix, full)? {
                return done(rgba);
            }
        }
        let target = yuv.unwrap_or(if deep {
            ffi::AV_PIX_FMT_RGBA64LE
        } else {
            ffi::AV_PIX_FMT_RGBA
        });
        let rgb = crate::probe::pix_fmt_flag(frame.format, ffi::AV_PIX_FMT_FLAG_RGB);
        // The kept frame is written whole by every scale and only read after
        // it, so nothing carries from one frame on.
        let out = if pixels(frame) >= 1 << 21 && rgb {
            let out = kept_frame(&mut self.out, dst_w, dst_h, target)?;
            scale_threaded(frame, out)?;
            out
        } else {
            self.resized(frame, dst_w, dst_h, target)?
        };
        if yuv.is_some() {
            return match yuv_to_rgba(out, matrix, full)? {
                Some(rgba) => done(rgba),
                None => Err(MediaError::Ffmpeg("scaled YUV frame unreadable".into())),
            };
        }

        let stride = usize::try_from(out.linesize[0]).unwrap_or(0);
        let row_bytes = (width as usize).saturating_mul(if deep { 8 } else { 4 });
        let height_usize = height as usize;
        // Checked (not saturating): if this would overflow, the buffer cannot
        // possibly be that large, so treat it as an error rather than reading
        // out of bounds with a silently-truncated length.
        let buf_len = stride
            .checked_mul(height_usize)
            .ok_or_else(|| MediaError::Ffmpeg("scaled frame buffer size overflow".into()))?;
        let data = unsafe_data_slice(out, buf_len)?;
        done(copy_tight_rows(data, stride, row_bytes, height_usize)?)
    }

    pub(super) fn yuv(
        &mut self,
        frame: &AVFrame,
        dst_w: i32,
        dst_h: i32,
    ) -> Result<Option<&AVFrame>, MediaError> {
        let Some(target) = yuv_target(frame.format) else {
            return Ok(None);
        };
        Ok(Some(self.resized(frame, dst_w, dst_h, target)?))
    }

    fn resized(
        &mut self,
        frame: &AVFrame,
        dst_w: i32,
        dst_h: i32,
        target: ffi::AVPixelFormat,
    ) -> Result<&mut AVFrame, MediaError> {
        let shape = Shape::of(frame, dst_w, dst_h);
        let kept = match self.rgba.take() {
            Some(kept) if kept.0 == shape => kept,
            _ => (shape, scale_context(frame, dst_w, dst_h, target)?),
        };
        let (_, sws) = self.rgba.insert(kept);
        let out = kept_frame(&mut self.out, dst_w, dst_h, target)?;
        scale(sws, frame, out)?;
        Ok(out)
    }

    /// Let go of the scaled frame, made again when next wanted. The contexts
    /// are small and stay.
    pub(super) fn let_go_of_rgba(&mut self) {
        self.out = None;
        self.repack_frames.clear();
    }

    pub(super) fn repack(
        &mut self,
        src: &AVFrame,
        format: ffi::AVPixelFormat,
    ) -> Result<AVFrame, MediaError> {
        let shape = Shape::of(src, src.width, src.height);
        let kept = match self.repack.take() {
            Some(kept) if (kept.0, kept.1) == (shape, format) => kept,
            _ => {
                self.repack_frames.clear();
                (shape, format, repack_context(src, format)?)
            }
        };
        let (_, _, sws) = self.repack.insert(kept);
        // The last decoded picture can still be held by the caller. Reuse
        // only planes with no other references, keeping at most two sets.
        let free = self
            .repack_frames
            .iter()
            .position(|f| f.is_writable().unwrap_or(false));
        let mut planes = match free {
            Some(i) => self.repack_frames.swap_remove(i),
            None => scaled_frame(src.width, src.height, format)?,
        };
        sws.scale_frame(src, 0, src.height, &mut planes)?;
        let mut out = planes.clone();
        if self.repack_frames.len() == 2 {
            self.repack_frames.remove(0);
        }
        self.repack_frames.push(planes);
        // Copy metadata onto the returned frame alone. Reusable planes carry
        // no previous picture's side data into this one.
        // SAFETY: both frames are valid and ours; no pixel buffer is changed.
        #[allow(unsafe_code)]
        unsafe {
            ffi::av_frame_copy_props(out.as_mut_ptr(), src.as_ptr());
        }
        Ok(out)
    }
}

pub(super) fn convert_luma(frame: &AVFrame) -> Result<LumaFrame, MediaError> {
    let (w, h) = (frame.width, frame.height);
    let mut sws = SwsContext::get_context(
        w,
        h,
        frame.format,
        w,
        h,
        ffi::AV_PIX_FMT_GRAY8,
        ffi::SWS_POINT,
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("gray8 context creation failed".into()))?;
    let mut out = AVFrame::new();
    out.set_width(w);
    out.set_height(h);
    out.set_format(ffi::AV_PIX_FMT_GRAY8);
    out.alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    sws.scale_frame(frame, 0, h, &mut out)?;

    let stride = usize::try_from(out.linesize[0]).unwrap_or(0);
    let width = u32::try_from(w).unwrap_or(0);
    let height = u32::try_from(h).unwrap_or(0);
    let row_bytes = width as usize;
    let buf_len = stride
        .checked_mul(height as usize)
        .ok_or_else(|| MediaError::Ffmpeg("luma frame buffer size overflow".into()))?;
    let data = unsafe_data_slice(&out, buf_len)?;
    let tight = copy_tight_rows(data, stride, row_bytes, height as usize)?;
    Ok(LumaFrame {
        width,
        height,
        luma: tight.iter().map(|v| f32::from(*v) / 255.0).collect(),
    })
}

pub(super) fn is_float(format: i32) -> bool {
    crate::probe::pix_fmt_flag(format, ffi::AV_PIX_FMT_FLAG_FLOAT)
}

fn scale_context(
    frame: &AVFrame,
    dst_w: i32,
    dst_h: i32,
    target: ffi::AVPixelFormat,
) -> Result<SwsContext, MediaError> {
    let flags = if target == ffi::AV_PIX_FMT_RGBA {
        ffi::SWS_BILINEAR
    } else {
        ffi::SWS_BILINEAR | ffi::SWS_ACCURATE_RND
    };
    let deep = AVPixFmtDescriptorRef::get(frame.format).is_some_and(|d| d.comp[0].depth > 8);
    let threads = if deep && pixels(frame) >= 1 << 20 {
        4
    } else {
        1
    };
    let mut sws = context(frame, (dst_w, dst_h, target), flags, threads)?;
    if target == ffi::AV_PIX_FMT_RGBA {
        crate::probe::use_yuv_matrix(&mut sws, frame.colorspace, frame.height, true);
    }
    Ok(sws)
}

pub(super) fn scale_threaded(frame: &AVFrame, out: &mut AVFrame) -> Result<(), MediaError> {
    let to = (out.width, out.height, out.format);
    scale(&mut context(frame, to, ffi::SWS_BILINEAR, 0)?, frame, out)
}

fn pixels(frame: &AVFrame) -> i64 {
    i64::from(frame.width) * i64::from(frame.height)
}

fn context(
    frame: &AVFrame,
    (dst_w, dst_h, target): (i32, i32, ffi::AVPixelFormat),
    flags: ffi::SwsFlags,
    threads: i32,
) -> Result<SwsContext, MediaError> {
    let failed = || MediaError::Ffmpeg("swscale context creation failed".into());
    // SAFETY: the context is new and only ours, set up before it is initialised and freed by its wrapper.
    #[allow(unsafe_code)]
    unsafe {
        let raw = std::ptr::NonNull::new(ffi::sws_alloc_context()).ok_or_else(failed)?;
        let owned = SwsContext::from_raw(raw);
        let c = raw.as_ptr();
        (*c).threads = threads;
        (*c).flags = flags as _;
        ((*c).src_w, (*c).src_h, (*c).src_format) = (frame.width, frame.height, frame.format);
        ((*c).dst_w, (*c).dst_h, (*c).dst_format) = (dst_w, dst_h, target);
        let ready = ffi::sws_init_context(c, std::ptr::null_mut(), std::ptr::null_mut()) >= 0;
        ready.then_some(owned).ok_or_else(failed)
    }
}

fn scale(sws: &mut SwsContext, frame: &AVFrame, out: &mut AVFrame) -> Result<(), MediaError> {
    // SAFETY: the context was made for these two frames' sizes and formats.
    #[allow(unsafe_code)]
    let done = unsafe { ffi::sws_scale_frame(sws.as_mut_ptr(), out.as_mut_ptr(), frame.as_ptr()) };
    if done < 0 {
        return Err(MediaError::Ffmpeg("swscale failed".into()));
    }
    Ok(())
}

fn kept_frame(
    slot: &mut Option<AVFrame>,
    dst_w: i32,
    dst_h: i32,
    target: ffi::AVPixelFormat,
) -> Result<&mut AVFrame, MediaError> {
    let out = match slot.take() {
        Some(out) if (out.width, out.height, out.format) == (dst_w, dst_h, target) => out,
        _ => scaled_frame(dst_w, dst_h, target)?,
    };
    Ok(slot.insert(out))
}

fn scaled_frame(dst_w: i32, dst_h: i32, target: ffi::AVPixelFormat) -> Result<AVFrame, MediaError> {
    let mut out = AVFrame::new();
    out.set_width(dst_w);
    out.set_height(dst_h);
    out.set_format(target);
    out.alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    Ok(out)
}

fn repack_context(src: &AVFrame, format: ffi::AVPixelFormat) -> Result<SwsContext, MediaError> {
    SwsContext::get_context(
        src.width,
        src.height,
        src.format,
        src.width,
        src.height,
        format,
        ffi::SWS_POINT,
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("hardware frame repack context creation failed".into()))
}

/// Format, chroma shift across and down, alpha plane, full range, bytes a sample.
const PLANAR: [(ffi::AVPixelFormat, u8, u8, bool, bool, usize); 19] = [
    (ffi::AV_PIX_FMT_YUV420P, 1, 1, false, false, 1),
    (ffi::AV_PIX_FMT_YUVJ420P, 1, 1, false, true, 1),
    (ffi::AV_PIX_FMT_YUV422P, 1, 0, false, false, 1),
    (ffi::AV_PIX_FMT_YUVJ422P, 1, 0, false, true, 1),
    (ffi::AV_PIX_FMT_YUV444P, 0, 0, false, false, 1),
    (ffi::AV_PIX_FMT_YUVJ444P, 0, 0, false, true, 1),
    (ffi::AV_PIX_FMT_YUV440P, 0, 1, false, false, 1),
    (ffi::AV_PIX_FMT_YUVJ440P, 0, 1, false, true, 1),
    (ffi::AV_PIX_FMT_YUV411P, 2, 0, false, false, 1),
    (ffi::AV_PIX_FMT_YUVJ411P, 2, 0, false, true, 1),
    (ffi::AV_PIX_FMT_YUVA420P, 1, 1, true, false, 1),
    (ffi::AV_PIX_FMT_YUVA422P, 1, 0, true, false, 1),
    (ffi::AV_PIX_FMT_YUVA444P, 0, 0, true, false, 1),
    (ffi::AV_PIX_FMT_YUV420P16LE, 1, 1, false, false, 2),
    (ffi::AV_PIX_FMT_YUV422P16LE, 1, 0, false, false, 2),
    (ffi::AV_PIX_FMT_YUV444P16LE, 0, 0, false, false, 2),
    (ffi::AV_PIX_FMT_YUVA420P16LE, 1, 1, true, false, 2),
    (ffi::AV_PIX_FMT_YUVA422P16LE, 1, 0, true, false, 2),
    (ffi::AV_PIX_FMT_YUVA444P16LE, 0, 0, true, false, 2),
];

/// Chroma shift across and down, shift up to sixteen bits, U and V in one plane.
pub(super) const DEEP: [(ffi::AVPixelFormat, u8, u8, u8, bool); 8] = [
    (ffi::AV_PIX_FMT_YUV420P10LE, 1, 1, 6, false),
    (ffi::AV_PIX_FMT_YUV422P10LE, 1, 0, 6, false),
    (ffi::AV_PIX_FMT_YUV444P10LE, 0, 0, 6, false),
    (ffi::AV_PIX_FMT_YUV420P12LE, 1, 1, 4, false),
    (ffi::AV_PIX_FMT_YUV422P12LE, 1, 0, 4, false),
    (ffi::AV_PIX_FMT_YUV444P12LE, 0, 0, 4, false),
    (ffi::AV_PIX_FMT_P010LE, 1, 1, 0, true),
    (ffi::AV_PIX_FMT_P210LE, 1, 0, 0, true),
];

fn yuv_target(format: i32) -> Option<ffi::AVPixelFormat> {
    if PLANAR.iter().any(|p| p.0 == format) {
        return Some(format);
    }
    let not_yuv = ffi::AV_PIX_FMT_FLAG_RGB
        | ffi::AV_PIX_FMT_FLAG_PAL
        | ffi::AV_PIX_FMT_FLAG_HWACCEL
        | ffi::AV_PIX_FMT_FLAG_BITSTREAM
        | ffi::AV_PIX_FMT_FLAG_BAYER
        | ffi::AV_PIX_FMT_FLAG_FLOAT
        | ffi::AV_PIX_FMT_FLAG_XYZ;
    // SAFETY: `av_pix_fmt_desc_get` takes a format value and returns a pointer
    // to a static descriptor libav owns for the life of the process, or null
    // for a value it does not know, which is checked before it is read.
    #[allow(unsafe_code)]
    let (across, down, flags, depth) = unsafe {
        let desc = ffi::av_pix_fmt_desc_get(format);
        if desc.is_null() || (*desc).nb_components < 3 {
            return None;
        }
        let d = &*desc;
        (d.log2_chroma_w, d.log2_chroma_h, d.flags, d.comp[0].depth)
    };
    if flags & u64::from(not_yuv) != 0 {
        return None;
    }
    let alpha = flags & u64::from(ffi::AV_PIX_FMT_FLAG_ALPHA) != 0;
    let bytes = if depth > 8 { 2 } else { 1 };
    let fits = |p: &&(_, u8, u8, bool, bool, usize)| (p.3, p.4, p.5) == (alpha, false, bytes);
    let same = PLANAR
        .iter()
        .filter(fits)
        .find(|p| (p.1, p.2) == (across, down));
    let full = PLANAR.iter().filter(fits).find(|p| (p.1, p.2) == (0, 0));
    same.or(full).map(|p| p.0)
}

fn yuv_to_rgba(frame: &AVFrame, matrix: i32, ranged: bool) -> Result<Option<Vec<u8>>, MediaError> {
    let plain = PLANAR.iter().find(|p| p.0 == frame.format);
    let deep = DEEP.iter().find(|p| p.0 == frame.format);
    let (across, down, alpha, full, bytes, up, paired) = match (plain, deep) {
        (Some(p), _) => (p.1, p.2, p.3, p.4, p.5, 0, false),
        (_, Some(d)) => (d.1, d.2, false, false, 2, d.3, d.4),
        _ => return Ok(None),
    };
    let (Ok(w), Ok(h)) = (usize::try_from(frame.width), usize::try_from(frame.height)) else {
        return Ok(None);
    };
    let (cw, ch) = (
        (w + (1 << across) - 1) >> across,
        (h + (1 << down) - 1) >> down,
    );
    let mut planes: [&[u8]; 4] = [&[]; 4];
    for (i, plane) in planes.iter_mut().enumerate().take(match (alpha, paired) {
        (true, _) => 4,
        (_, true) => 2,
        _ => 3,
    }) {
        let Ok(stride) = usize::try_from(frame.linesize[i]) else {
            return Ok(None);
        };
        let (row, rows) = if i == 1 || i == 2 { (cw, ch) } else { (w, h) };
        let row = row.saturating_mul(if paired && i == 1 { 2 * bytes } else { bytes });
        if stride < row {
            return Ok(None);
        }
        let len = stride
            .saturating_mul(rows.saturating_sub(1))
            .saturating_add(row);
        *plane = unsafe_plane_slice(frame, i, len)?;
    }
    let mut rgba = vec![0u8; w.saturating_mul(h).saturating_mul(4 * bytes)];
    let frame = Planes {
        planes,
        strides: [0, 1, 2, 3].map(|i| usize::try_from(frame.linesize[i]).unwrap_or(0)),
        w,
        cw,
        down,
        across,
        alpha,
        up,
        paired,
        m: Matrix::new(matrix, full || ranged, bytes == 2),
    };
    rgba.par_chunks_mut(w.saturating_mul(4 * bytes * BAND).max(1))
        .enumerate()
        .try_for_each(|(band, out)| {
            let top = band * BAND;
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") {
                // SAFETY: the processor has AVX2, the only thing the copies add.
                #[allow(unsafe_code)]
                return unsafe {
                    match bytes {
                        1 if !alpha && across == 1 && w.is_multiple_of(8) => {
                            frame.fill_subsampled_8bit(top, out);
                            Ok(())
                        }
                        1 => frame.fill_avx2::<1>(top, out),
                        _ => frame.fill_avx2::<2>(top, out),
                    }
                };
            }
            match bytes {
                1 => frame.fill::<1>(top, out),
                _ => frame.fill::<2>(top, out),
            }
        })?;
    Ok(Some(rgba))
}

const BAND: usize = 64;

struct Planes<'a> {
    planes: [&'a [u8]; 4],
    strides: [usize; 4],
    w: usize,
    cw: usize,
    down: u8,
    across: u8,
    alpha: bool,
    up: u8,
    paired: bool,
    m: Matrix,
}

impl Planes<'_> {
    fn row<const B: usize>(
        &self,
        i: usize,
        r: usize,
        n: usize,
    ) -> Result<std::slice::ChunksExact<'_, u8>, MediaError> {
        Ok(self.plane_row(i, r, n.saturating_mul(B))?.chunks_exact(B))
    }

    fn plane_row(&self, i: usize, r: usize, bytes: usize) -> Result<&[u8], MediaError> {
        self.planes[i]
            .get(r.saturating_mul(self.strides[i])..)
            .and_then(|p| p.get(..bytes))
            .ok_or_else(|| MediaError::Ffmpeg("YUV plane shorter than its rows".into()))
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn fill_subsampled_8bit(&self, top: usize, rgba: &mut [u8]) {
        use std::arch::x86_64::*;
        let m = &self.m;
        let ky = _mm256_set1_epi32(m.ky);
        let oy = _mm256_set1_epi32(m.oy);
        let grey = _mm256_set1_epi32(m.grey);
        let rv = _mm256_set1_epi32(m.rv);
        let gu = _mm256_set1_epi32(m.gu);
        let gv = _mm256_set1_epi32(m.gv);
        let bu = _mm256_set1_epi32(m.bu);
        let zero = _mm256_setzero_si256();
        let limit = _mm256_set1_epi32(255);
        let alpha = _mm256_set1_epi32(-16777216);
        let chroma = |four: [u8; 4]| {
            let bytes = _mm_cvtsi32_si128(i32::from_ne_bytes(four));
            _mm256_sub_epi32(_mm256_cvtepu8_epi32(_mm_unpacklo_epi8(bytes, bytes)), grey)
        };
        let code = |v| _mm256_min_epi32(limit, _mm256_max_epi32(zero, _mm256_srai_epi32::<16>(v)));
        // Plane lengths and positive strides were checked by yuv_to_rgba.
        for (row, dst) in rgba.chunks_exact_mut(self.w * 4).enumerate() {
            let row = top + row;
            let y = &self.planes[0][row * self.strides[0]..][..self.w];
            let sub = row >> self.down;
            let u = &self.planes[1][sub * self.strides[1]..][..self.cw];
            let v = &self.planes[2][sub * self.strides[2]..][..self.cw];
            for (((dst, y), u), v) in dst
                .as_chunks_mut::<32>()
                .0
                .iter_mut()
                .zip(y.as_chunks::<8>().0)
                .zip(u.as_chunks::<4>().0)
                .zip(v.as_chunks::<4>().0)
            {
                let luma = _mm256_cvtepu8_epi32(_mm_cvtsi64_si128(i64::from_ne_bytes(*y)));
                let l = _mm256_add_epi32(_mm256_mullo_epi32(luma, ky), oy);
                let u = chroma(*u);
                let v = chroma(*v);
                let red = code(_mm256_add_epi32(l, _mm256_mullo_epi32(v, rv)));
                let green = code(_mm256_add_epi32(
                    l,
                    _mm256_add_epi32(_mm256_mullo_epi32(u, gu), _mm256_mullo_epi32(v, gv)),
                ));
                let blue = code(_mm256_add_epi32(l, _mm256_mullo_epi32(u, bu)));
                let pixel = _mm256_or_si256(
                    alpha,
                    _mm256_or_si256(
                        red,
                        _mm256_or_si256(
                            _mm256_slli_epi32::<8>(green),
                            _mm256_slli_epi32::<16>(blue),
                        ),
                    ),
                );
                // SAFETY: dst is one complete 32-byte group; the store is unaligned.
                #[allow(unsafe_code)]
                unsafe {
                    _mm256_storeu_si256(dst.as_mut_ptr().cast(), pixel);
                }
            }
        }
    }

    /// Integer sums, so the AVX2 build gives the same codes in half the time.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn fill_avx2<const B: usize>(&self, top: usize, rgba: &mut [u8]) -> Result<(), MediaError> {
        self.fill::<B>(top, rgba)
    }

    #[inline(always)]
    fn fill<const B: usize>(&self, top: usize, rgba: &mut [u8]) -> Result<(), MediaError> {
        let (w, cw, m, up) = (self.w, self.cw, &self.m, self.up);
        let (mut sr, mut sg, mut sb) = (vec![0; cw], vec![0; cw], vec![0; cw]);
        let (mut cr, mut cg, mut cb) = (vec![0; w], vec![0; w], vec![0; w]);
        let mut chroma_row = usize::MAX;
        for (r, out) in rgba
            .chunks_exact_mut(w.saturating_mul(4 * B).max(1))
            .enumerate()
        {
            let r = top + r;
            if r >> self.down != chroma_row {
                chroma_row = r >> self.down;
                let shares = sr.iter_mut().zip(sg.iter_mut()).zip(sb.iter_mut());
                let share = |((r, g), b): ((&mut i32, &mut i32), &mut i32), u: &[u8], v: &[u8]| {
                    let (u, v) = (sample(u, up) - m.grey, sample(v, up) - m.grey);
                    *r = v * m.rv;
                    *g = u * m.gu + v * m.gv;
                    *b = u * m.bu;
                };
                if self.paired {
                    let both = self.plane_row(1, chroma_row, cw.saturating_mul(2 * B))?;
                    for (to, uv) in shares.zip(both.chunks_exact(2 * B)) {
                        let (u, v) = uv.split_at(B);
                        share(to, u, v);
                    }
                } else {
                    let u = self.row::<B>(1, chroma_row, cw)?;
                    let v = self.row::<B>(2, chroma_row, cw)?;
                    for (to, (u, v)) in shares.zip(u.zip(v)) {
                        share(to, u, v);
                    }
                }
                for (to, from) in [(&mut cr, &sr), (&mut cg, &sg), (&mut cb, &sb)] {
                    match self.across {
                        0 => to.copy_from_slice(from),
                        1 => spread::<2>(to, from),
                        _ => spread::<4>(to, from),
                    }
                }
            }
            let pixels = out.chunks_exact_mut(4 * B).zip(self.row::<B>(0, r, w)?);
            for ((p, y), ((&cr, &cg), &cb)) in pixels.zip(cr.iter().zip(&cg).zip(&cb)) {
                let l = sample(y, up) * m.ky + m.oy;
                if B == 1 {
                    p.copy_from_slice(&[code(l + cr), code(l + cg), code(l + cb), 255]);
                } else {
                    let [r, g, b] = [l + cr, l + cg, l + cb].map(|v| code16(v).to_le_bytes());
                    p.copy_from_slice(&[r[0], r[1], g[0], g[1], b[0], b[1], 255, 255]);
                }
            }
            if self.alpha {
                for (p, a) in out.chunks_exact_mut(4 * B).zip(self.row::<B>(3, r, w)?) {
                    match a {
                        [a] => p[3] = *a,
                        [lo, hi, ..] => p[6..8].copy_from_slice(&[*lo, *hi]),
                        [] => {}
                    }
                }
            }
        }
        Ok(())
    }
}

#[inline(always)]
fn sample(s: &[u8], up: u8) -> i32 {
    match s {
        [a] => i32::from(*a),
        [a, b, ..] => i32::from(u16::from_le_bytes([*a, *b]) << up),
        [] => 0,
    }
}

#[inline(always)]
fn spread<const N: usize>(to: &mut [i32], from: &[i32]) {
    let mut chunks = to.chunks_exact_mut(N);
    for (to, &from) in (&mut chunks).zip(from) {
        to.fill(from);
    }
    if let Some(&last) = from.last() {
        chunks.into_remainder().fill(last);
    }
}

#[inline(always)]
fn code(v: i32) -> u8 {
    (v >> 16).clamp(0, 255) as u8
}

#[inline(always)]
fn code16(v: i32) -> u16 {
    ((v + 4096) >> 13).clamp(0, 65535) as u16
}

pub(super) struct Matrix {
    pub(super) grey: i32,
    pub(super) ky: i32,
    pub(super) oy: i32,
    pub(super) rv: i32,
    pub(super) gu: i32,
    pub(super) gv: i32,
    pub(super) bu: i32,
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn vulkan_shader_matrix(matrix: i32, full_range: bool, depth: u32) -> [i32; 8] {
    // The CPU reader expands high-depth planes to 16 bits and takes the upper 12.
    let m = Matrix::with_steps(matrix, full_range, false, if depth == 8 { 1 } else { 16 });
    [m.grey, m.ky, m.oy, m.rv, m.gu, m.gv, m.bu, (1 << depth) - 1]
}

impl Matrix {
    pub(super) fn new(matrix: i32, full: bool, deep: bool) -> Self {
        Self::with_steps(matrix, full, deep, if deep { 256 } else { 1 })
    }

    fn with_steps(matrix: i32, full: bool, deep: bool, steps: i32) -> Self {
        // SAFETY: `sws_getCoefficients` returns a pointer to one of
        // libswscale's static rows of four, for any value: an unknown matrix
        // gets BT.601's.
        #[allow(unsafe_code)]
        let [crv, cbu, cgu, cgv] = unsafe {
            let c = ffi::sws_getCoefficients(matrix);
            [*c, *c.add(1), *c.add(2), *c.add(3)].map(f64::from)
        };
        let (ky, oy, kc) = if full {
            (1.0, 0.0, 224.0 / 255.0)
        } else {
            (255.0 / 219.0, 16.0, 1.0)
        };
        let fixed = |v: f64| v.round() as i32;
        let scale = if deep {
            8192.0 * 257.0 / 256.0
        } else {
            65536.0 / f64::from(steps)
        };
        let y_scale = fixed(ky * scale);
        Self {
            grey: 128 * steps,
            ky: y_scale,
            oy: if deep {
                -fixed(oy) * steps * y_scale
            } else {
                fixed((0.5 - oy * ky) * 65536.0)
            },
            rv: fixed(crv * kc * scale / 65536.0),
            gu: fixed(-cgu * kc * scale / 65536.0),
            gv: fixed(-cgv * kc * scale / 65536.0),
            bu: fixed(cbu * kc * scale / 65536.0),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn vector_conversion_matches_scalar_with_padded_and_subsampled_rows() {
        if !std::arch::is_x86_feature_detected!("avx2") {
            return;
        }
        let bytes: Vec<u8> = (0..4096).map(|i| (i * 73 + i / 17) as u8).collect();
        for down in [0, 1] {
            for full in [false, true] {
                for matrix in [ffi::SWS_CS_ITU709, ffi::SWS_CS_ITU601, ffi::SWS_CS_BT2020] {
                    let planes = Planes {
                        planes: [&bytes, &bytes[43..], &bytes[271..], &[]],
                        strides: [79, 45, 50, 0],
                        w: 72,
                        cw: 36,
                        down,
                        across: 1,
                        alpha: false,
                        up: 0,
                        paired: false,
                        m: Matrix::new(matrix as i32, full, false),
                    };
                    let mut expected = vec![0; 72 * 9 * 4];
                    let mut actual = expected.clone();
                    planes.fill::<1>(0, &mut expected).unwrap();
                    // SAFETY: the AVX2 feature was checked at entry.
                    #[allow(unsafe_code)]
                    unsafe {
                        planes.fill_subsampled_8bit(0, &mut actual);
                    }
                    assert_eq!(actual, expected);
                }
            }
        }
    }

    #[test]
    fn yuv_rounds_to_the_nearest_code() {
        let (y, u, v) = ([16u8, 17, 20, 31, 235], [128u8, 100, 160], [128u8, 150, 90]);
        let frame = scaled_frame(5, 1, ffi::AV_PIX_FMT_YUV420P).unwrap();
        // SAFETY: each plane was just allocated with room for its row.
        #[allow(unsafe_code)]
        unsafe {
            std::ptr::copy_nonoverlapping(y.as_ptr(), frame.data[0], 5);
            std::ptr::copy_nonoverlapping(u.as_ptr(), frame.data[1], 3);
            std::ptr::copy_nonoverlapping(v.as_ptr(), frame.data[2], 3);
        }
        let rgba = yuv_to_rgba(&frame, ffi::SWS_CS_ITU709 as i32, false)
            .unwrap()
            .unwrap();
        for (x, p) in rgba.chunks_exact(4).enumerate() {
            let l = (f64::from(y[x]) - 16.0) * 255.0 / 219.0;
            let (cb, cr) = (f64::from(u[x / 2]) - 128.0, f64::from(v[x / 2]) - 128.0);
            let k = 255.0 / 224.0;
            let want = [
                l + 1.5748 * k * cr,
                l - 0.1873 * k * cb - 0.4681 * k * cr,
                l + 1.8556 * k * cb,
            ]
            .map(|c| c.round().clamp(0.0, 255.0) as u8);
            assert_eq!(p, [want[0], want[1], want[2], 255], "pixel {x}");
        }
        let m = Matrix::new(ffi::SWS_CS_ITU709 as i32, false, true);
        for y in [4096u16, 4097, 4098, 32768, 32769, 60160] {
            let l = sample(&y.to_le_bytes(), 0) * m.ky + m.oy;
            let want = ((f64::from(y) - 4096.0) * 65535.0 / 56064.0).round() as u16;
            assert!(code16(l).abs_diff(want) <= 1);
        }
    }

    #[test]
    fn deep_frames_read_as_they_are_match_the_long_way() {
        let (w, h) = (322, 130);
        for (format, across, down, up, paired) in DEEP {
            let frame = scaled_frame(w, h, format).unwrap();
            let mut seed = 7u32;
            for i in 0..if paired { 2 } else { 3 } {
                let rows = if i > 0 { h >> down } else { h };
                let len = usize::try_from(frame.linesize[i] / 2 * rows).unwrap();
                // SAFETY: the plane was just allocated with this many rows.
                #[allow(unsafe_code)]
                let plane =
                    unsafe { std::slice::from_raw_parts_mut(frame.data[i].cast::<u16>(), len) };
                for v in plane {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let top = (seed >> 16) as u16 & if up == 4 { 0xfff0 } else { 0xffc0 };
                    *v = top >> up;
                }
            }
            let target = yuv_target(format).unwrap();
            let mut long = scaled_frame(w, h, target).unwrap();
            let mut sws = scale_context(&frame, w, h, target).unwrap();
            sws.scale_frame(&frame, 0, h, &mut long).unwrap();
            let matrix = ffi::SWS_CS_ITU709 as i32;
            let want = yuv_to_rgba(&long, matrix, false).unwrap().unwrap();
            let got = yuv_to_rgba(&frame, matrix, false).unwrap().unwrap();
            assert!(got == want, "{format} {across} {down}");
        }
    }
}

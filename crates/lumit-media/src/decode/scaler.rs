use rsmpeg::avutil::AVFrame;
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
            return convert_linear_f32(frame, dst_w, dst_h);
        }
        let width = u32::try_from(dst_w).unwrap_or(0);
        let height = u32::try_from(dst_h).unwrap_or(0);
        let done = |rgba| {
            Ok(DecodedFrame {
                width,
                height,
                rgba,
                format: PixelFormat::Srgb8,
            })
        };
        // swscale's fast paths truncate and read darks up to 3 codes dark, so
        // YUV turns into RGB here and swscale only resizes.
        let yuv = yuv_target(frame.format);
        let matrix = crate::probe::yuv_matrix(frame.colorspace, frame.height);
        if yuv == Some(frame.format) && (frame.width, frame.height) == (dst_w, dst_h) {
            if let Some(rgba) = yuv_to_rgba(frame, matrix)? {
                return done(rgba);
            }
        }
        let target = yuv.unwrap_or(ffi::AV_PIX_FMT_RGBA);
        let shape = Shape::of(frame, dst_w, dst_h);
        let kept = match self.rgba.take() {
            Some(kept) if kept.0 == shape => kept,
            _ => (shape, scale_context(frame, dst_w, dst_h, target)?),
        };
        let (_, sws) = self.rgba.insert(kept);
        let out = match self.out.take() {
            Some(out) if (out.width, out.height, out.format) == (dst_w, dst_h, target) => out,
            _ => scaled_frame(dst_w, dst_h, target)?,
        };
        // The kept frame is written whole by every scale and only read after
        // it, so nothing carries from one frame on.
        let out = self.out.insert(out);
        sws.scale_frame(frame, 0, frame.height, out)?;
        if yuv.is_some() {
            return match yuv_to_rgba(out, matrix)? {
                Some(rgba) => done(rgba),
                None => Err(MediaError::Ffmpeg("scaled YUV frame unreadable".into())),
            };
        }

        let stride = usize::try_from(out.linesize[0]).unwrap_or(0);
        let row_bytes = (width as usize).saturating_mul(4);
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

fn is_float(format: i32) -> bool {
    crate::probe::pix_fmt_flag(format, ffi::AV_PIX_FMT_FLAG_FLOAT)
}

fn convert_linear_f32(frame: &AVFrame, dst_w: i32, dst_h: i32) -> Result<DecodedFrame, MediaError> {
    let src_w = frame.width;
    let src_h = frame.height;

    let mut sws = SwsContext::get_context(
        src_w,
        src_h,
        frame.format,
        dst_w,
        dst_h,
        ffi::AV_PIX_FMT_GBRAPF32LE,
        ffi::SWS_BILINEAR,
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("float swscale context creation failed".into()))?;

    let mut out = AVFrame::new();
    out.set_width(dst_w);
    out.set_height(dst_h);
    out.set_format(ffi::AV_PIX_FMT_GBRAPF32LE);
    out.alloc_buffer()
        .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
    sws.scale_frame(frame, 0, src_h, &mut out)?;

    let width = u32::try_from(dst_w).unwrap_or(0);
    let height = u32::try_from(dst_h).unwrap_or(0);
    let height_usize = height as usize;
    let row_f32 = (width as usize).saturating_mul(4);

    let mut planes: [Vec<u8>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (i, plane) in planes.iter_mut().enumerate() {
        let stride = usize::try_from(out.linesize[i]).unwrap_or(0);
        let buf_len = stride
            .checked_mul(height_usize)
            .ok_or_else(|| MediaError::Ffmpeg("float frame buffer size overflow".into()))?;
        let data = unsafe_plane_slice(&out, i, buf_len)?;
        *plane = copy_tight_rows(data, stride, row_f32, height_usize)?;
    }

    let px = (width as usize).saturating_mul(height_usize);
    let mut rgba = Vec::with_capacity(px.saturating_mul(16));
    for n in 0..px {
        let at = n.saturating_mul(4);
        for plane in [&planes[2], &planes[0], &planes[1], &planes[3]] {
            rgba.extend_from_slice(plane.get(at..at + 4).unwrap_or(&[0; 4]));
        }
    }
    Ok(DecodedFrame {
        width,
        height,
        rgba,
        format: PixelFormat::LinearF32,
    })
}

fn scale_context(
    frame: &AVFrame,
    dst_w: i32,
    dst_h: i32,
    target: ffi::AVPixelFormat,
) -> Result<SwsContext, MediaError> {
    let mut sws = SwsContext::get_context(
        frame.width,
        frame.height,
        frame.format,
        dst_w,
        dst_h,
        target,
        if target == ffi::AV_PIX_FMT_RGBA {
            ffi::SWS_BILINEAR
        } else {
            ffi::SWS_BILINEAR | ffi::SWS_ACCURATE_RND
        },
        None,
        None,
        None,
    )
    .ok_or_else(|| MediaError::Ffmpeg("swscale context creation failed".into()))?;
    if target == ffi::AV_PIX_FMT_RGBA {
        crate::probe::use_yuv_matrix(&mut sws, frame.colorspace, frame.height, true);
    }
    Ok(sws)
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

fn yuv_to_rgba(frame: &AVFrame, matrix: i32) -> Result<Option<Vec<u8>>, MediaError> {
    let Some(&(_, across, down, alpha, full, bytes)) = PLANAR.iter().find(|p| p.0 == frame.format)
    else {
        return Ok(None);
    };
    let (Ok(w), Ok(h)) = (usize::try_from(frame.width), usize::try_from(frame.height)) else {
        return Ok(None);
    };
    let (cw, ch) = (
        (w + (1 << across) - 1) >> across,
        (h + (1 << down) - 1) >> down,
    );
    let mut planes: [&[u8]; 4] = [&[]; 4];
    for (i, plane) in planes
        .iter_mut()
        .enumerate()
        .take(if alpha { 4 } else { 3 })
    {
        let Ok(stride) = usize::try_from(frame.linesize[i]) else {
            return Ok(None);
        };
        let (row, rows) = if i == 1 || i == 2 { (cw, ch) } else { (w, h) };
        let row = row.saturating_mul(bytes);
        if stride < row {
            return Ok(None);
        }
        let len = stride
            .saturating_mul(rows.saturating_sub(1))
            .saturating_add(row);
        *plane = unsafe_plane_slice(frame, i, len)?;
    }
    let mut rgba = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
    let frame = Planes {
        planes,
        strides: [0, 1, 2, 3].map(|i| usize::try_from(frame.linesize[i]).unwrap_or(0)),
        w,
        cw,
        down,
        across,
        alpha,
        m: Matrix::new(matrix, full, if bytes == 2 { 16 } else { 1 }),
    };
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2, the only thing the copies add.
        #[allow(unsafe_code)]
        unsafe {
            match bytes {
                1 if !alpha && across == 1 && w.is_multiple_of(8) => {
                    frame.fill_subsampled_8bit(&mut rgba)
                }
                1 => frame.fill_avx2::<1>(&mut rgba)?,
                _ => frame.fill_avx2::<2>(&mut rgba)?,
            }
        }
        return Ok(Some(rgba));
    }
    match bytes {
        1 => frame.fill::<1>(&mut rgba)?,
        _ => frame.fill::<2>(&mut rgba)?,
    }
    Ok(Some(rgba))
}

struct Planes<'a> {
    planes: [&'a [u8]; 4],
    strides: [usize; 4],
    w: usize,
    cw: usize,
    down: u8,
    across: u8,
    alpha: bool,
    m: Matrix,
}

impl Planes<'_> {
    fn row<const B: usize>(
        &self,
        i: usize,
        r: usize,
        n: usize,
    ) -> Result<std::slice::ChunksExact<'_, u8>, MediaError> {
        self.planes[i]
            .get(r.saturating_mul(self.strides[i])..)
            .and_then(|p| p.get(..n.saturating_mul(B)))
            .map(|p| p.chunks_exact(B))
            .ok_or_else(|| MediaError::Ffmpeg("YUV plane shorter than its rows".into()))
    }

    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn fill_subsampled_8bit(&self, rgba: &mut [u8]) {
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
    fn fill_avx2<const B: usize>(&self, rgba: &mut [u8]) -> Result<(), MediaError> {
        self.fill::<B>(rgba)
    }

    #[inline(always)]
    fn fill<const B: usize>(&self, rgba: &mut [u8]) -> Result<(), MediaError> {
        let (w, cw, m) = (self.w, self.cw, &self.m);
        let (mut sr, mut sg, mut sb) = (vec![0; cw], vec![0; cw], vec![0; cw]);
        let (mut cr, mut cg, mut cb) = (vec![0; w], vec![0; w], vec![0; w]);
        let mut chroma_row = usize::MAX;
        for (r, out) in rgba
            .chunks_exact_mut(w.saturating_mul(4).max(1))
            .enumerate()
        {
            if r >> self.down != chroma_row {
                chroma_row = r >> self.down;
                let u = self.row::<B>(1, chroma_row, cw)?;
                let v = self.row::<B>(2, chroma_row, cw)?;
                let shares = sr.iter_mut().zip(sg.iter_mut()).zip(sb.iter_mut());
                for (((r, g), b), (u, v)) in shares.zip(u.zip(v)) {
                    let (u, v) = (sample(u) - m.grey, sample(v) - m.grey);
                    *r = v * m.rv;
                    *g = u * m.gu + v * m.gv;
                    *b = u * m.bu;
                }
                for (to, from) in [(&mut cr, &sr), (&mut cg, &sg), (&mut cb, &sb)] {
                    match self.across {
                        0 => to.copy_from_slice(from),
                        1 => spread::<2>(to, from),
                        _ => spread::<4>(to, from),
                    }
                }
            }
            let pixels = out.chunks_exact_mut(4).zip(self.row::<B>(0, r, w)?);
            for ((p, y), ((&cr, &cg), &cb)) in pixels.zip(cr.iter().zip(&cg).zip(&cb)) {
                let l = sample(y) * m.ky + m.oy;
                p.copy_from_slice(&[code(l + cr), code(l + cg), code(l + cb), 255]);
            }
            if self.alpha {
                for (p, a) in out.chunks_exact_mut(4).zip(self.row::<B>(3, r, w)?) {
                    p[3] = match a {
                        [a] => *a,
                        _ => code((sample(a) * 255 + 2048) * 16),
                    };
                }
            }
        }
        Ok(())
    }
}

#[inline(always)]
fn sample(s: &[u8]) -> i32 {
    match s {
        [a] => i32::from(*a),
        [a, b, ..] => i32::from(u16::from_le_bytes([*a, *b]) >> 4),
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

struct Matrix {
    grey: i32,
    ky: i32,
    oy: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(super) fn vulkan_shader_matrix(matrix: i32, full_range: bool, depth: u32) -> [i32; 8] {
    // The CPU reader expands high-depth planes to 16 bits and takes the upper 12.
    let m = Matrix::new(matrix, full_range, if depth == 8 { 1 } else { 16 });
    [m.grey, m.ky, m.oy, m.rv, m.gu, m.gv, m.bu, (1 << depth) - 1]
}

impl Matrix {
    fn new(matrix: i32, full: bool, steps: i32) -> Self {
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
        let per = f64::from(steps);
        Self {
            grey: 128 * steps,
            ky: fixed(ky * 65536.0 / per),
            oy: fixed((0.5 - oy * ky) * 65536.0),
            rv: fixed(crv * kc / per),
            gu: fixed(-cgu * kc / per),
            gv: fixed(-cgv * kc / per),
            bu: fixed(cbu * kc / per),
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
                        m: Matrix::new(matrix as i32, full, 1),
                    };
                    let mut expected = vec![0; 72 * 9 * 4];
                    let mut actual = expected.clone();
                    planes.fill::<1>(&mut expected).unwrap();
                    // SAFETY: the AVX2 feature was checked at entry.
                    #[allow(unsafe_code)]
                    unsafe {
                        planes.fill_subsampled_8bit(&mut actual);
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
        let rgba = yuv_to_rgba(&frame, ffi::SWS_CS_ITU709 as i32)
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
    }
}

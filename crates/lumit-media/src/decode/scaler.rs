use rsmpeg::avutil::AVFrame;
use rsmpeg::ffi;
use rsmpeg::swscale::SwsContext;

use super::{
    convert_linear_f32, copy_tight_rows, is_float, unsafe_data_slice, unsafe_plane_slice,
    DecodedFrame, PixelFormat,
};
use crate::MediaError;

/// What a kept context was made for: the source's size and format, the size
/// asked for, and the matrix the file states. A frame that differs in any of
/// them gets a new context, made exactly as before.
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

/// A decoder's scalers, and the frame the RGBA one writes into, kept while
/// its frames keep the same shape. A new context and a fresh output buffer
/// every frame cost time and page faults before any pixel was made.
#[derive(Default)]
pub(super) struct Scalers {
    rgba: Option<(Shape, SwsContext)>,
    /// Let go of while the decoder sits idle, so only decoders in use hold one.
    out: Option<AVFrame>,
    repack: Option<(Shape, ffi::AVPixelFormat, SwsContext)>,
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
        // YUV is turned into RGB here, not by swscale, whose fast paths
        // truncate and read near-blacks up to three codes dark. swscale only
        // brings a frame to the asked size as planar YUV.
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
        // The kept frame is written whole by every scale and only read
        // through `copy_tight_rows` or `yuv_to_rgba`, so nothing carries from
        // one frame on.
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

    /// Let go of the scaled frame, made again when next wanted. The contexts
    /// are small and stay.
    pub(super) fn let_go_of_rgba(&mut self) {
        self.out = None;
    }

    /// `src` in the planar `format`, by a same-size point "scale": a plane
    /// copy plus the chroma deinterleave, with no value changed.
    ///
    /// The context is kept; the frame is not, because it is handed on and
    /// held as the decoder's last picture.
    pub(super) fn repack(
        &mut self,
        src: &AVFrame,
        format: ffi::AVPixelFormat,
    ) -> Result<AVFrame, MediaError> {
        let shape = Shape::of(src, src.width, src.height);
        let kept = match self.repack.take() {
            Some(kept) if (kept.0, kept.1) == (shape, format) => kept,
            _ => (shape, format, repack_context(src, format)?),
        };
        let (_, _, sws) = self.repack.insert(kept);
        let mut out = AVFrame::new();
        out.set_width(src.width);
        out.set_height(src.height);
        out.set_format(format);
        out.alloc_buffer()
            .map_err(|e| MediaError::Ffmpeg(e.to_string()))?;
        sws.scale_frame(src, 0, src.height, &mut out)?;
        // SAFETY: both frames are valid and ours; this copies plain fields and
        // side data, never the planes.
        #[allow(unsafe_code)]
        unsafe {
            ffi::av_frame_copy_props(out.as_mut_ptr(), src.as_ptr());
        }
        Ok(out)
    }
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
        // Rounded, not truncated, so a resize keeps blacks where they were.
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

/// The planar YUV layouts read here: chroma shift across and down, a fourth
/// plane of alpha, full range, and bytes a sample.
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

/// For a YUV `format`, the one of [`PLANAR`] with its chroma layout, alpha
/// and range, eight bits or sixteen, which swscale brings it to at the asked
/// size. `None` for RGB, grey and the rest.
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

/// `frame`, one of [`PLANAR`], as tight RGBA, each channel rounded to the
/// nearest code, with swscale's own coefficients for `matrix`. Chroma is
/// taken from the nearest sample, as swscale's same-size path does. `None`
/// for a frame of another format or stored bottom up.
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
        // Sixteen-bit samples are read as twelve, sixteen steps a code, which
        // keeps the sums inside an `i32`.
        m: Matrix::new(matrix, full, if bytes == 2 { 16 } else { 1 }),
    };
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the processor has AVX2, the only thing the copies add.
        #[allow(unsafe_code)]
        unsafe {
            match bytes {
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

/// A frame of [`PLANAR`] checked and ready to read.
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
    /// Row `r` of plane `i`, `n` samples of `B` bytes each.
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

    /// The same code built for AVX2, where it runs in about half the time. The
    /// sums are integers, so both give the same codes.
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn fill_avx2<const B: usize>(&self, rgba: &mut [u8]) -> Result<(), MediaError> {
        self.fill::<B>(rgba)
    }

    #[inline(always)]
    fn fill<const B: usize>(&self, rgba: &mut [u8]) -> Result<(), MediaError> {
        let (w, cw, m) = (self.w, self.cw, &self.m);
        // Chroma's share of R, G and B, per sample and then per pixel of the
        // chroma row in use, so the loop over pixels is plain arithmetic the
        // compiler vectorises.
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

/// One sample: eight bits as they are, sixteen read as twelve.
#[inline(always)]
fn sample(s: &[u8]) -> i32 {
    match s {
        [a] => i32::from(*a),
        [a, b, ..] => i32::from(u16::from_le_bytes([*a, *b]) >> 4),
        [] => 0,
    }
}

/// Each of `from` over `N` of `to`, the last over what is left of an odd row.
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

/// One channel from 16.16 fixed point; the half that rounds it is already in.
#[inline(always)]
fn code(v: i32) -> u8 {
    (v >> 16).clamp(0, 255) as u8
}

/// Luma's scale and offset, and how much of R, G and B each step of chroma
/// away from grey adds, in 16.16 fixed point.
struct Matrix {
    grey: i32,
    ky: i32,
    oy: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Matrix {
    /// `steps` is how many steps of a sample make one eight-bit code.
    fn new(matrix: i32, full: bool, steps: i32) -> Self {
        // SAFETY: `sws_getCoefficients` returns a pointer to one of
        // libswscale's static rows of four, for any value: an unknown matrix
        // gets BT.601's.
        #[allow(unsafe_code)]
        let [crv, cbu, cgu, cgv] = unsafe {
            let c = ffi::sws_getCoefficients(matrix);
            [*c, *c.add(1), *c.add(2), *c.add(3)].map(f64::from)
        };
        // The rows are for limited range; full range spreads chroma over 255
        // codes, not 224.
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

    /// Near-blacks were read up to three codes dark. Every channel of every
    /// pixel is now the nearest code, also on an odd width.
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

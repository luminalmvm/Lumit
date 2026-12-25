//! Byte-level colour helpers shared by every path that hands sRGB pixels to
//! the GPU or a colour picker.
//!
//! # In plain terms
//!
//! These are the small, boring conversions everything else leans on: turning a
//! scene-linear colour into the sRGB bytes a screen or a texture upload wants,
//! crossfading two frames, fitting one image inside another, and working out
//! *which* source frame of a clip a given moment lands on. None of it needs
//! FFmpeg or a graphics card, so it lives in the engine root where every crate
//! — the render pipeline, both frontends, the bridge — can reach it, including
//! in a build with no media support at all (the Project panel still has to draw
//! a solid's colour swatch).

use crate::model::LinearColour;
use rayon::prelude::*;

const BLEND_RUN: usize = 65536;

pub fn srgb_encode(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let e = if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (e * 255.0).round() as u8
}

pub fn srgb_decode(v: u8) -> f32 {
    let e = f32::from(v) / 255.0;
    if e <= 0.040_45 {
        e / 12.92
    } else {
        ((e + 0.055) / 1.055).powf(2.4)
    }
}

pub fn solid_rgba(c: LinearColour) -> [u8; 4] {
    [
        srgb_encode(c.0[0]),
        srgb_encode(c.0[1]),
        srgb_encode(c.0[2]),
        (c.0[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

pub fn px_tile(px: &[u8; 4], w: u32, h: u32) -> Vec<u8> {
    px.repeat((w * h) as usize)
}

/// Contain-fit a `src_w × src_h` image inside `dst_w × dst_h`, keeping aspect
/// ratio: returns `(w, h, off_x, off_y)` — the scaled size and the top-left
/// offset that centres it (the black bars of a letterbox fill the rest).
pub fn fit_contain(src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> (u32, u32, u32, u32) {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return (0, 0, 0, 0);
    }
    let scale = (f64::from(dst_w) / f64::from(src_w)).min(f64::from(dst_h) / f64::from(src_h));
    let w = ((f64::from(src_w) * scale).round() as u32).clamp(1, dst_w);
    let h = ((f64::from(src_h) * scale).round() as u32).clamp(1, dst_h);
    ((w), (h), (dst_w - w) / 2, (dst_h - h) / 2)
}

/// One colour channel as the processor carries it on the way to a file: eight
/// bits or sixteen.
///
/// # In plain terms
///
/// A frame is a pile of numbers, and the only difference between an eight-bit
/// frame and a sixteen-bit one is how big each number is allowed to be. Rather
/// than write every pixel routine twice — once counting to 255 and once to
/// 65535, with two chances to round differently — the routines are written
/// once and this says what "full" means and how a channel is written into a
/// file. Nothing here decides colour; it is arithmetic about width.
pub trait Channel: Copy + Send + Sync {
    const FULL: Self;
    const SCALE: f64;
    const BYTES: usize;
    fn to_f64(self) -> f64;
    /// Rounded to the nearest code and clamped into range — one rule, so no
    /// two callers can round a channel differently.
    fn from_f64(v: f64) -> Self;
    /// Append this channel to a file buffer, little-endian (the byte order the
    /// encoder seam expects; each format's own order is its business).
    fn write_le(self, out: &mut Vec<u8>);
    fn write_all_le(run: &[Self], out: &mut Vec<u8>) {
        for c in run {
            c.write_le(out);
        }
    }
    fn into_le_bytes(run: Vec<Self>) -> Vec<u8> {
        let mut out = Vec::with_capacity(run.len() * Self::BYTES);
        Self::write_all_le(&run, &mut out);
        out
    }
}

impl Channel for u8 {
    const FULL: Self = u8::MAX;
    const SCALE: f64 = 255.0;
    const BYTES: usize = 1;
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
    fn from_f64(v: f64) -> Self {
        v.round().clamp(0.0, Self::SCALE) as Self
    }
    fn write_le(self, out: &mut Vec<u8>) {
        out.push(self);
    }
    fn write_all_le(run: &[Self], out: &mut Vec<u8>) {
        out.extend_from_slice(run);
    }
    fn into_le_bytes(run: Vec<Self>) -> Vec<u8> {
        run
    }
}

impl Channel for u16 {
    const FULL: Self = u16::MAX;
    const SCALE: f64 = 65_535.0;
    const BYTES: usize = 2;
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
    fn from_f64(v: f64) -> Self {
        v.round().clamp(0.0, Self::SCALE) as Self
    }
    fn write_le(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
    fn write_all_le(run: &[Self], out: &mut Vec<u8>) {
        let start = out.len();
        out.resize(start + run.len() * 2, 0);
        for (to, c) in out[start..].chunks_exact_mut(2).zip(run) {
            to.copy_from_slice(&c.to_le_bytes());
        }
    }
}

impl Channel for f32 {
    const FULL: Self = 1.0;
    const SCALE: f64 = 1.0;
    const BYTES: usize = 4;
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
    fn from_f64(v: f64) -> Self {
        v as Self
    }
    fn write_le(self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.to_le_bytes());
    }
}

/// Bilinearly sample RGBA `src` (`w × h`) at continuous `(x, y)`, clamping to
/// the edges. Returns the four channels.
fn sample_bilinear<C: Channel>(src: &[C], w: u32, h: u32, x: f64, y: f64) -> [C; 4] {
    let x = x.clamp(0.0, f64::from(w - 1));
    let y = y.clamp(0.0, f64::from(h - 1));
    let x0 = x.floor() as u32;
    let y0 = y.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = x - f64::from(x0);
    let fy = y - f64::from(y0);
    let at = |px: u32, py: u32, c: usize| src[((py * w + px) * 4) as usize + c].to_f64();
    let mut out = [C::FULL; 4];
    for (c, o) in out.iter_mut().enumerate() {
        let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
        let bot = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
        *o = C::from_f64(top * (1.0 - fy) + bot * fy);
    }
    out
}

/// Which filter the export's resize samples with.
///
/// In plain terms: shrinking a picture has to decide what happens to the
/// detail that no longer fits. *Fast* reads the four nearest pixels and mixes
/// them, which is quick and is what Lumit has always done. *High* uses a
/// Lanczos-3 window whose reach grows with the shrink, so every source pixel
/// that lands inside an output pixel actually contributes to it — the
/// difference between a shrunken fine check pattern turning into an even grey
/// (correct) and into a moiré (what point sampling gives you).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum Resample {
    /// Bilinear: the four nearest source pixels, weighted by distance. The
    /// behaviour every Lumit export has had, kept as the default so a file
    /// exported today is byte-identical to the same export yesterday.
    #[default]
    Fast,
    /// Lanczos-3 (`sinc(x)·sinc(x/3)`, |x| < 3), separable, with the window
    /// widened by the shrink factor on a downscale so the filter covers the
    /// whole source footprint of each output pixel.
    High,
}

/// One output sample's source taps: the first source index (which may be
/// negative or run past the edge — reads clamp) and the normalised weights.
struct Taps {
    first: i64,
    weights: Vec<f64>,
}

fn lanczos3(x: f64) -> f64 {
    const A: f64 = 3.0;
    if x == 0.0 {
        return 1.0;
    }
    if x.abs() >= A {
        return 0.0;
    }
    let px = std::f64::consts::PI * x;
    (px.sin() / px) * ((px / A).sin() / (px / A))
}

/// Tap tables for one axis: `src` source samples resampled to `dst` outputs.
///
/// The window is widened by the shrink factor (`src/dst` when that exceeds 1),
/// which is what makes a downscale average rather than point-sample. Weights
/// are normalised, so a flat input stays exactly flat and total energy is
/// preserved. Taps that fall outside the source clamp to the edge sample —
/// the same edge rule [`sample_bilinear`] uses — so the border does not darken.
fn lanczos_taps(src: u32, dst: u32) -> Vec<Taps> {
    let ratio = f64::from(src) / f64::from(dst);
    let filter_scale = ratio.max(1.0);
    let support = 3.0 * filter_scale;
    (0..dst)
        .map(|i| {
            let centre = (f64::from(i) + 0.5) * ratio - 0.5;
            let first = (centre - support).ceil() as i64;
            let last = (centre + support).floor() as i64;
            let mut weights: Vec<f64> = (first..=last)
                .map(|s| lanczos3((s as f64 - centre) / filter_scale))
                .collect();
            let sum: f64 = weights.iter().sum();
            if sum.abs() > f64::EPSILON {
                for w in &mut weights {
                    *w /= sum;
                }
            } else {
                // Degenerate (cannot happen for a > 0 support, but a zero sum
                // would divide by nothing): fall back to the nearest sample.
                weights.clear();
                weights.push(1.0);
                return Taps {
                    first: centre.round() as i64,
                    weights,
                };
            }
            Taps { first, weights }
        })
        .collect()
}

/// Separable Lanczos-3 resample of RGBA `src` into a fresh `dst_w × dst_h`
/// buffer of raw f64 channel values (not yet quantised).
fn lanczos_resample<C: Channel>(
    src: &[C],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<f64> {
    let xt = lanczos_taps(src_w, dst_w);
    let yt = lanczos_taps(src_h, dst_h);
    let mut mid = vec![0.0f64; (dst_w as usize) * (src_h as usize) * 4];
    let wide = (dst_w as usize) * 4;
    let rows = src.par_chunks_exact((src_w as usize) * 4);
    mid.par_chunks_exact_mut(wide)
        .zip(rows)
        .for_each(|(to, row)| {
            for (px, t) in to.chunks_exact_mut(4).zip(&xt) {
                for (k, w) in t.weights.iter().enumerate() {
                    let sx = (t.first + k as i64).clamp(0, i64::from(src_w) - 1) as usize;
                    for (o, c) in px.iter_mut().zip(&row[sx * 4..sx * 4 + 4]) {
                        *o += c.to_f64() * w;
                    }
                }
            }
        });
    let mut out = vec![0.0f64; (dst_w as usize) * (dst_h as usize) * 4];
    out.par_chunks_exact_mut(wide).zip(&yt).for_each(|(to, t)| {
        for (k, w) in t.weights.iter().enumerate() {
            let sy = (t.first + k as i64).clamp(0, i64::from(src_h) - 1) as usize;
            for (o, m) in to.iter_mut().zip(&mid[sy * wide..(sy + 1) * wide]) {
                *o += m * w;
            }
        }
    });
    out
}

/// Resize RGBA `src` (`src_w × src_h`) into a fresh `dst_w × dst_h` frame,
/// contain-fitted and centred with nothing either side (letterbox). Used by the
/// export resolution presets; `how` picks the filter, and both up- and
/// downscale. Returns a clear frame if `src` is too short for its stated size.
///
/// Generic over the channel width, so an eight-bit and a sixteen-bit export
/// letterbox through the identical arithmetic (docs/06 §7.4). Both filters run
/// in `f64` in a fixed order, so the result is deterministic (docs/06 §7.3).
pub fn letterbox_resize<C: Channel>(
    src: &[C],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
    how: Resample,
) -> Vec<C> {
    let mut out = vec![C::from_f64(0.0); (dst_w as usize) * (dst_h as usize) * 4];
    let (w, h, ox, oy) = fit_contain(src_w, src_h, dst_w, dst_h);
    if w == 0 || h == 0 || src.len() < (src_w as usize) * (src_h as usize) * 4 {
        return out;
    }
    let wide = (dst_w as usize) * 4;
    let left = (ox as usize) * 4;
    let rows = out
        .par_chunks_exact_mut(wide)
        .skip(oy as usize)
        .take(h as usize)
        .map(|row| &mut row[left..left + (w as usize) * 4])
        .enumerate();
    match how {
        Resample::Fast => {
            rows.for_each(|(y, row)| {
                let sy = (y as f64 + 0.5) * f64::from(src_h) / f64::from(h) - 0.5;
                for (x, px) in row.chunks_exact_mut(4).enumerate() {
                    let sx = (x as f64 + 0.5) * f64::from(src_w) / f64::from(w) - 0.5;
                    px.copy_from_slice(&sample_bilinear(src, src_w, src_h, sx, sy));
                }
            });
        }
        Resample::High => {
            let fit = lanczos_resample(src, src_w, src_h, w, h);
            rows.for_each(|(y, row)| {
                for (to, v) in row.iter_mut().zip(&fit[y * (w as usize) * 4..]) {
                    // Lanczos rings past the ends of the range; `from_f64`
                    // is the one place a channel is clamped and rounded.
                    *to = C::from_f64(*v);
                }
            });
        }
    }
    out
}

/// Source-over one colour onto a pixel, in the straight-alpha bytes the CPU
/// path carries everywhere else. Shared by the shape and paint rasterisers so
/// the two composite identically.
#[inline]
pub(crate) fn over(px: &mut [u8], rgb: [u8; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    if a == 1.0 || (px[3] == 0 && a >= f32::MIN_POSITIVE * 255.0) {
        px[..3].copy_from_slice(&rgb);
        px[3] = (a * 255.0).round() as u8;
        return;
    }
    let dst_a = f32::from(px[3]) / 255.0;
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.0 {
        px.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    let top = [rgb[0], rgb[1], rgb[2], 255].map(|v| f32::from(v) / 255.0);
    let under = [px[0], px[1], px[2], 255].map(|v| f32::from(v) / 255.0);
    let by = [out_a, out_a, out_a, 1.0];
    let out: [u8; 4] = std::array::from_fn(|c| {
        let out = (top[c] * a + under[c] * dst_a * (1.0 - a)) / by[c];
        nearest(out * 255.0).clamp(0, 255) as u8
    });
    px[..4].copy_from_slice(&out);
}

#[inline(always)]
pub(crate) fn nearest(v: f32) -> i32 {
    let whole = v as i32;
    whole + i32::from(v - whole as f32 >= 0.5)
}

/// [`over`] for a scene-linear float pixel.
///
/// The same source-over, minus the two conversions: the colour is already
/// linear and the destination already float, so nothing is decoded, encoded or
/// rounded on the way through. Only alpha is clamped — a colour here may sit
/// above white and must stay there.
pub(crate) fn over_f32(px: &mut [f32; 4], rgb: [f32; 3], a: f32) {
    let a = a.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let dst_a = px[3];
    let out_a = a + dst_a * (1.0 - a);
    if out_a <= 0.0 {
        *px = [0.0; 4];
        return;
    }
    for c in 0..3 {
        px[c] = (rgb[c] * a + px[c] * dst_a * (1.0 - a)) / out_a;
    }
    px[3] = out_a;
}

/// Per-channel linear crossfade of two equal-length RGBA8 buffers:
/// `a·(1−t) + b·t`. `t` is clamped to 0..1 (0 = all `a`). The shared frame-blend
/// used by both preview and export so a blended slow-mo frame is identical in
/// each. Blends in sRGB bytes — standard NLE frame blending.
pub fn blend_rgba(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let t = t.clamp(0.0, 1.0);
    let mut out = vec![0; a.len().min(b.len())];
    out.par_chunks_mut(BLEND_RUN)
        .zip(a.par_chunks(BLEND_RUN).zip(b.par_chunks(BLEND_RUN)))
        .for_each(|(out, (a, b))| {
            for (out, (&a, &b)) in out.iter_mut().zip(a.iter().zip(b)) {
                let v = f32::from(a) * (1.0 - t) + f32::from(b) * t;
                let whole = v as i32;
                let up = i32::from(v - whole as f32 >= 0.5);
                *out = (whole + up).clamp(0, 255) as u8;
            }
        });
    out
}

/// One float sample out of a byte buffer, or nought where the buffer stops
/// short. Every float helper reads through this, so a mismatched length is a
/// calm black pixel rather than a panic (docs/14 §4).
#[must_use]
pub fn f32_at(buf: &[u8], i: usize) -> f32 {
    let at = i.saturating_mul(4);
    buf.get(at..at + 4)
        .and_then(|b| <[u8; 4]>::try_from(b).ok())
        .map_or(0.0, f32::from_le_bytes)
}

#[must_use]
pub fn f32_px(buf: &[u8], n: usize) -> [f32; 4] {
    let base = n.saturating_mul(4);
    [
        f32_at(buf, base),
        f32_at(buf, base + 1),
        f32_at(buf, base + 2),
        f32_at(buf, base + 3),
    ]
}

/// Write pixel `n`'s four channels back into a `LinearF32` buffer. A write past
/// the end does nothing, for [`f32_at`]'s reason.
pub fn set_f32_px(buf: &mut [u8], n: usize, v: [f32; 4]) {
    let at = n.saturating_mul(16);
    let Some(px) = buf.get_mut(at..at + 16) else {
        return;
    };
    for (slot, value) in px.chunks_exact_mut(4).zip(v) {
        slot.copy_from_slice(&value.to_le_bytes());
    }
}

#[must_use]
pub fn blend_u16(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let t = t.clamp(0.0, 1.0);
    let mut out = vec![0; a.len().min(b.len()) / 2 * 2];
    out.par_chunks_mut(BLEND_RUN)
        .zip(a.par_chunks(BLEND_RUN).zip(b.par_chunks(BLEND_RUN)))
        .for_each(|(out, (a, b))| {
            let code = |v: &[u8]| f32::from(u16::from_le_bytes([v[0], v[1]]));
            let pairs = a.chunks_exact(2).zip(b.chunks_exact(2));
            for (out, (a, b)) in out.chunks_exact_mut(2).zip(pairs) {
                let v = code(a) * (1.0 - t) + code(b) * t;
                let whole = v as i32;
                let up = i32::from(v - whole as f32 >= 0.5);
                out.copy_from_slice(&((whole + up) as u16).to_le_bytes());
            }
        });
    out
}

/// [`blend_rgba`] for the float frames a float source decodes to
/// (`lumit_media::decode::PixelFormat::LinearF32`).
///
/// The same crossfade, done on the numbers rather than on bytes. Blending
/// floats *as* bytes would not dim a highlight, it would shred it: the four
/// bytes of a float are a sign, an exponent and a mantissa, and averaging those
/// separately is not averaging anything.
///
/// No clamp at the top. Both inputs are scene-linear and may sit well above
/// white, and a crossfade between two bright frames has no business darkening
/// either of them to 1.0.
#[must_use]
pub fn blend_f32(a: &[u8], b: &[u8], t: f32) -> Vec<u8> {
    let t = t.clamp(0.0, 1.0);
    let mut out = vec![0; a.len().min(b.len()) / 4 * 4];
    out.par_chunks_mut(BLEND_RUN)
        .zip(a.par_chunks(BLEND_RUN).zip(b.par_chunks(BLEND_RUN)))
        .for_each(|(out, (a, b))| {
            let pairs = a.chunks_exact(4).zip(b.chunks_exact(4));
            for (out, (a, b)) in out.chunks_exact_mut(4).zip(pairs) {
                let v = f32_at(a, 0) * (1.0 - t) + f32_at(b, 0) * t;
                out.copy_from_slice(&v.to_le_bytes());
            }
        });
    out
}

/// The sRGB curve as two tables, so a frame's worth of pixels can be mixed in
/// linear light without a `powf` apiece: every byte's linear value, and the
/// byte for a linear value in 4,096 steps. That many steps bring every byte
/// back to itself, which is what leaves either end of a dissolve exact.
fn srgb_tables() -> &'static ([f32; 256], [u8; 4096]) {
    static TABLES: std::sync::OnceLock<([f32; 256], [u8; 4096])> = std::sync::OnceLock::new();
    TABLES.get_or_init(|| {
        (
            std::array::from_fn(|v| srgb_decode(v as u8)),
            std::array::from_fn(|i| srgb_encode(i as f32 / 4095.0)),
        )
    })
}

/// A Sequence layer's dissolve and its fade, in place. With a picture under
/// it, `top` becomes the crossfade `under * (1 - gain) + top * gain`. With
/// none, it fades to transparent: its alpha times `gain`. Both pictures are
/// straight-alpha RGBA8 of one size, and where `under` stops short it is
/// transparent.
///
/// The crossfade is made on premultiplied values in linear light, the sum the
/// compositor makes when a composition is one of the two clips
/// (`lumit_gpu::composite::Blend::Plus`), so a dissolve looks the same whichever way a
/// clip reaches the picture. Premultiplied, so a clip with transparency goes
/// out as the other comes in and does not sit whole under it. A pair of
/// opaque pixels takes the short road, which is every pixel of ordinary
/// footage.
pub fn dissolve_rgba(top: &mut [u8], under: Option<&[u8]>, gain: f64) {
    let g = gain.clamp(0.0, 1.0) as f32;
    // Rounded by the cast: every value here is nought or more.
    let byte = |v: f32| (v + 0.5) as u8;
    let Some(under) = under else {
        for t in top.chunks_exact_mut(4) {
            t[3] = byte(f32::from(t[3]) * g);
        }
        return;
    };
    let (linear, encoded) = srgb_tables();
    let lin = |v: u8| linear[usize::from(v)];
    let enc = |v: f32| encoded[((v * 4095.0 + 0.5) as usize).min(4095)];
    let mut under = under.chunks_exact(4);
    for t in top.chunks_exact_mut(4) {
        let u = under.next().unwrap_or(&[0; 4]);
        if t[3] == u8::MAX && u[3] == u8::MAX {
            for c in 0..3 {
                t[c] = enc(lin(t[c]) * g + lin(u[c]) * (1.0 - g));
            }
        } else {
            let (coming, going) = (
                f32::from(t[3]) / 255.0 * g,
                f32::from(u[3]) / 255.0 * (1.0 - g),
            );
            let alpha = coming + going;
            if alpha > 0.0 {
                for c in 0..3 {
                    t[c] = enc((lin(t[c]) * coming + lin(u[c]) * going) / alpha);
                }
            }
            t[3] = byte(alpha * 255.0);
        }
    }
}

/// [`dissolve_rgba`] for float frames (`lumit_media::decode::PixelFormat::LinearF32`),
/// which are linear already, with no clamp at the top for [`blend_f32`]'s
/// reasons.
pub fn dissolve_f32(top: &mut [u8], under: Option<&[u8]>, gain: f64) {
    let g = gain.clamp(0.0, 1.0) as f32;
    for n in 0..top.len() / 16 {
        let t = f32_px(top, n);
        let mut out = t;
        match under {
            None => out[3] = t[3] * g,
            Some(under) => {
                let u = f32_px(under, n);
                let (coming, going) = (t[3] * g, u[3] * (1.0 - g));
                out[3] = coming + going;
                if t[3] == 1.0 && u[3] == 1.0 {
                    for c in 0..3 {
                        out[c] = t[c] * g + u[c] * (1.0 - g);
                    }
                } else if out[3] > 0.0 {
                    for c in 0..3 {
                        out[c] = (t[c] * coming + u[c] * going) / out[3];
                    }
                }
            }
        }
        set_f32_px(top, n, out);
    }
}

const HALF_WAY: f64 = 1e-6;

#[must_use]
pub fn nearest_frame(source_time: f64, fps: f64) -> f64 {
    (source_time * fps + HALF_WAY).round()
}

#[must_use]
pub fn measured_frame(from: usize, moved: f64, frames: usize) -> (usize, f32) {
    if !moved.is_finite() || moved.abs() < HALF_WAY {
        return (from, 1.0);
    }
    let steps = moved.abs().round().max(1.0);
    let to = from as f64 + steps * moved.signum();
    let to = to.clamp(0.0, frames.saturating_sub(1) as f64) as usize;
    (to, (moved.abs() / steps) as f32)
}

/// Which source frame(s) show `source_time` seconds of footage at `fps` over
/// `frames` frames. Nearest → `(frame, None)`. Blend → `(floor, Some((ceil,
/// weight)))` where `weight` is how far past `floor` the moment sits (0 at the
/// floor). Exact frames and the last frame collapse to a single frame (no
/// blend). Everything is clamped into `0..frames`. Shared by preview + export.
pub fn frame_pick(
    source_time: f64,
    fps: f64,
    frames: usize,
    blend: bool,
    sample_fps: Option<f64>,
) -> (usize, Option<(usize, f32)>) {
    if frames == 0 {
        return (0, None);
    }
    let last = frames - 1;
    if !blend {
        // Nearest shows the native frame at the source time — conform is a
        // blend/flow concept and never applies here.
        let near = nearest_frame(source_time, fps).max(0.0);
        return ((near as usize).min(last), None);
    }
    // The sampling rate: a conform rate below the native one makes
    // flow bracket source frames spaced further apart — real motion for
    // high-fps footage. None, or a rate at/above native, samples adjacent
    // native frames exactly as before.
    let r = match sample_fps {
        Some(r) if r > 0.0 && r < fps => r,
        _ => fps,
    };
    let v = (source_time * r).max(0.0);
    let on = v.round();
    let v = if (v - on).abs() < HALF_WAY { on } else { v };
    let floor_v = v.floor();
    let w = (v - floor_v) as f32;
    let to_native = |vi: f64| (nearest_frame(vi / r, fps).max(0.0) as usize).min(last);
    let a = to_native(floor_v);
    let b = to_native(floor_v + 1.0);
    if a == b || w <= 0.0 {
        (a, None)
    } else {
        (a, Some((b, w)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn motion_is_measured_a_whole_frame_or_more_along() {
        assert_eq!(measured_frame(5, 1.0, 100), (6, 1.0));
        assert_eq!(measured_frame(5, 0.25, 100), (6, 0.25));
        assert_eq!(measured_frame(5, -0.5, 100), (4, 0.5));
        assert_eq!(measured_frame(5, 1.5, 100), (7, 0.75));
        assert_eq!(measured_frame(5, -2.0, 100), (3, 1.0));
        assert_eq!(measured_frame(5, 0.0, 100), (5, 1.0));
        assert_eq!(measured_frame(99, 1.0, 100), (99, 1.0));
        assert_eq!(measured_frame(0, -1.0, 100), (0, 1.0));
        assert_eq!(measured_frame(0, f64::NAN, 0), (0, 1.0));
    }

    #[test]
    fn a_dissolve_mixes_evenly_and_a_lone_fade_goes_to_transparent() {
        const RED: [u8; 4] = [255, 0, 0, 255];
        const BLUE: [u8; 4] = [0, 0, 255, 255];
        let mixed = |top: [u8; 4], gain: f64, under: Option<&[u8]>| {
            let mut top = top.repeat(2);
            dissolve_rgba(&mut top, under, gain);
            top
        };
        let blue = BLUE.repeat(2);
        assert_eq!(mixed(RED, 0.0, Some(&blue)), blue, "the outgoing clip");
        // Half the light of each: 188 is what sRGB writes for a half.
        assert_eq!(mixed(RED, 0.5, Some(&blue)), [188, 0, 188, 255].repeat(2));
        assert_eq!(mixed(RED, 1.0, Some(&blue)), RED.repeat(2), "the incoming");
        for v in 0..=u8::MAX {
            let grey = [v, v, v, 255];
            assert_eq!(mixed(grey, 0.3, Some(&grey.repeat(2))), grey.repeat(2));
        }
        assert_eq!(mixed([0; 4], 0.5, Some(&blue)), [0, 0, 255, 128].repeat(2));
        assert_eq!(mixed(RED, 0.0, None), [255, 0, 0, 0].repeat(2));
        assert_eq!(mixed(RED, 0.5, None), [255, 0, 0, 128].repeat(2));
        assert_eq!(mixed(RED, 1.0, None), RED.repeat(2));

        let float = |px: [f32; 4]| px.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let mut top = float([4.0, 0.0, 0.0, 1.0]);
        dissolve_f32(&mut top, Some(&float([0.0, 0.0, 2.0, 1.0])), 0.5);
        assert_eq!(f32_px(&top, 0), [2.0, 0.0, 1.0, 1.0]);
        dissolve_f32(&mut top, None, 0.25);
        assert_eq!(f32_px(&top, 0), [2.0, 0.0, 1.0, 0.25]);
    }

    #[test]
    fn blend_and_frame_pick() {
        assert_eq!(
            blend_rgba(&[0, 0, 0, 0], &[100, 100, 100, 100], 0.5),
            vec![50, 50, 50, 50]
        );
        assert_eq!(blend_rgba(&[0; 4], &[80; 4], 0.0), vec![0; 4]);
        assert_eq!(blend_rgba(&[0; 4], &[80; 4], 1.0), vec![80; 4]);
        assert_eq!(frame_pick(1.017, 30.0, 100, false, None), (31, None));
        let (f, b) = frame_pick(1.017, 30.0, 100, true, None);
        assert_eq!(f, 30);
        let (c, w) = b.unwrap();
        assert_eq!(c, 31);
        assert!((w - 0.51).abs() < 0.01);
        assert_eq!(frame_pick(1.0, 30.0, 100, true, None), (30, None));
        assert_eq!(frame_pick(100.0, 30.0, 100, true, None), (99, None));
        // Conform: a 60fps clip conformed to 15fps brackets frames
        // spaced 4 native frames apart. At source_time 0.05s the 15fps
        // virtual index is 0.75, so it blends native frames 0 and 4 at 0.75.
        let (f, b) = frame_pick(0.05, 60.0, 100, true, Some(15.0));
        assert_eq!(f, 0);
        let (c, w) = b.unwrap();
        assert_eq!(c, 4);
        assert!((w - 0.75).abs() < 0.01);
        let (f, b) = frame_pick(1.017, 30.0, 100, true, Some(60.0));
        assert_eq!(f, 30);
        let (c, w) = b.unwrap();
        assert_eq!(c, 31);
        assert!((w - 0.51).abs() < 0.01);
    }

    #[test]
    fn a_moment_half_way_between_two_frames_always_shows_the_later() {
        for (num, den, speed) in [
            (30, 1, 1.0),
            (25, 1, 1.0),
            (30_000, 1001, 1.0),
            (25, 1, 0.5),
            (30_000, 1001, 0.5),
        ] {
            let native = crate::time::FrameRate::new(num, den).unwrap();
            let doubled = if speed == 1.0 { num * 2 } else { num };
            let comp = crate::time::FrameRate::new(doubled, den).unwrap();
            for frame in 0..6000 {
                let t = comp.time_of_frame(frame).unwrap().0.to_f64() * speed;
                let shown = usize::try_from((frame + 1) / 2).unwrap();
                let picked = frame_pick(t, native.fps(), 9000, false, None);
                assert_eq!(picked, (shown, None), "{num}/{den} at {speed}: {frame}");
                if frame % 2 == 0 {
                    let mixed = frame_pick(t, native.fps(), 9000, true, None);
                    assert_eq!(mixed, (shown, None), "{num}/{den} at {speed}: {frame}");
                }
            }
        }
    }

    #[test]
    fn letterbox_leaves_nothing_beside_the_image() {
        // A solid red 4×2 into a 2×2 target: contain scale 0.5 ⇒ 2×1, so the
        // top row is red and the bottom row is clear.
        let red = [255u8, 0, 0, 255];
        let src: Vec<u8> = red.iter().copied().cycle().take(4 * 2 * 4).collect();
        let out = letterbox_resize(&src, 4, 2, 2, 2, Resample::Fast);
        assert_eq!(&out[0..4], &red);
        assert_eq!(&out[4..8], &red);
        assert_eq!(&out[8..16], &[0; 8]);
    }

    /// An 8×8 black/white checker box-downscaled to 2×2 has one analytic
    /// answer: every output pixel covers exactly sixteen source pixels, eight
    /// of each, so the mean is half scale. Lanczos-3 with the window widened
    /// by the shrink factor lands on it, because every source pixel inside an
    /// output pixel's footprint actually gets a weight.
    #[test]
    fn high_downscales_a_checker_to_its_mean() {
        let mut src = Vec::with_capacity(8 * 8 * 4);
        for y in 0..8u32 {
            for x in 0..8u32 {
                let v = if (x + y) % 2 == 0 { 255u8 } else { 0 };
                src.extend_from_slice(&[v, v, v, 255]);
            }
        }
        let hi = letterbox_resize(&src, 8, 8, 2, 2, Resample::High);
        for px in hi.chunks_exact(4) {
            for c in &px[..3] {
                assert!(
                    (i32::from(*c) - 128).abs() <= 12,
                    "Lanczos downscale of a checker should be near mid grey, got {c}"
                );
            }
            assert_eq!(px[3], 255);
        }
    }
}

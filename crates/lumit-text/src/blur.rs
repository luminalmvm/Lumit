//! A letter's own blur, for an animator's Blur: the letter is drawn alone
//! into a scratch raster, blurred there and laid over the others.

use lumit_core::shape::ink::Ink;

/// How far the blur of `radius` px reaches, in px: three box passes of half
/// width `b` reach `3 b`.
fn half_width(radius: f32) -> usize {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // px
    let b = (radius * 0.5).round().max(1.0) as usize;
    b.min(256)
}

pub(crate) fn spread(blur: f32) -> f32 {
    if blur.is_finite() && blur >= 0.5 {
        3.0 * (blur * 0.5 + 1.0).min(256.0)
    } else {
        0.0
    }
}

/// One running-sum box pass of half width `b` over `n` samples `stride`
/// apart, four channels each, outside the run counting as nothing.
fn box_pass(buf: &mut [f32], tmp: &mut Vec<f32>, start: usize, n: usize, stride: usize, b: usize) {
    tmp.clear();
    tmp.extend((0..n).flat_map(|i| {
        let at = (start + i * stride) * 4;
        [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]]
    }));
    #[allow(clippy::cast_precision_loss)] // a short window
    let scale = 1.0 / (2 * b + 1) as f32;
    let mut sum = [0.0f32; 4];
    // The window round sample 0: samples 0..=b.
    for i in 0..=b.min(n.saturating_sub(1)) {
        for c in 0..4 {
            sum[c] += tmp[i * 4 + c];
        }
    }
    for i in 0..n {
        let at = (start + i * stride) * 4;
        for c in 0..4 {
            buf[at + c] = sum[c] * scale;
        }
        // Slide: add i + b + 1, take i − b away.
        let add = i + b + 1;
        if add < n {
            for c in 0..4 {
                sum[c] += tmp[add * 4 + c];
            }
        }
        if i >= b {
            let sub = i - b;
            for c in 0..4 {
                sum[c] -= tmp[sub * 4 + c];
            }
        }
    }
}

pub(crate) fn joined(a: [u32; 4], b: [u32; 4]) -> [u32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Blur what `scratch` holds inside `rect` (left, top, right, bottom, the
/// ink before blurring) by `radius` px, lay it over `onto`, and leave
/// `scratch` clear again. Both are straight-alpha RGBA, `w` × `h`.
pub(crate) fn blur_over(
    scratch: &mut [u8],
    onto: &mut [u8],
    (w, h): (u32, u32),
    rect: [u32; 4],
    radius: f32,
) {
    let b = half_width(radius);
    let r = 3 * b;
    let (w, h) = (w as usize, h as usize);
    let x0 = (rect[0] as usize).saturating_sub(r);
    let y0 = (rect[1] as usize).saturating_sub(r);
    let x1 = (rect[2] as usize + r).min(w);
    let y1 = (rect[3] as usize + r).min(h);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (rw, rh) = (x1 - x0, y1 - y0);
    // Premultiplied, so a see-through edge does not darken.
    let mut buf = vec![0.0f32; rw * rh * 4];
    for y in 0..rh {
        for x in 0..rw {
            let i = ((y0 + y) * w + x0 + x) * 4;
            let a = f32::from(scratch[i + 3]) / 255.0;
            let o = (y * rw + x) * 4;
            buf[o] = f32::from(scratch[i]) * a;
            buf[o + 1] = f32::from(scratch[i + 1]) * a;
            buf[o + 2] = f32::from(scratch[i + 2]) * a;
            buf[o + 3] = a;
            scratch[i..i + 4].fill(0);
        }
    }
    let mut tmp = Vec::new();
    for _ in 0..3 {
        for y in 0..rh {
            box_pass(&mut buf, &mut tmp, y * rw, rw, 1, b);
        }
        for x in 0..rw {
            box_pass(&mut buf, &mut tmp, x, rh, rw, b);
        }
    }
    for y in 0..rh {
        for x in 0..rw {
            let o = (y * rw + x) * 4;
            let a = buf[o + 3].clamp(0.0, 1.0);
            if a <= 0.0 {
                continue;
            }
            let i = ((y0 + y) * w + x0 + x) * 4;
            let under = f32::from(onto[i + 3]) / 255.0;
            let out = a + under * (1.0 - a);
            for c in 0..3 {
                let mixed = (buf[o + c] + f32::from(onto[i + c]) * under * (1.0 - a)) / out;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    onto[i + c] = mixed.round().clamp(0.0, 255.0) as u8;
                }
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                onto[i + 3] = (out * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

const FINE: f32 = 32.0;

pub(crate) struct Soft {
    pub(crate) step: f64,
    half: usize,
    pub(crate) spread: f64,
}

impl Soft {
    pub(crate) fn of(radius: f32) -> Self {
        let half = (radius * 0.5).round().max(1.0);
        let step = (half / FINE).floor().max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let small = (half / step).round() as usize;
        Soft {
            step: f64::from(step),
            half: small,
            spread: small as f64 * 3.0 * f64::from(step),
        }
    }

    pub(crate) fn lay<I: Ink<N>, const N: usize>(
        &self,
        ink: &[u8],
        (iw, ih): (usize, usize),
        at: (f64, f64),
        onto: &mut [u8],
        (w, h): (u32, u32),
    ) {
        let r = self.half * 3 + 1;
        let (rw, rh) = (iw + 2 * r, ih + 2 * r);
        let mut buf = vec![0.0f32; rw * rh * 4];
        for (y, line) in ink.chunks_exact(iw.max(1) * N).enumerate() {
            for (x, px) in line
                .chunks_exact(N)
                .map(I::read)
                .enumerate()
                .filter(|(_, px)| px[3] > 0.0)
            {
                let a = px[3];
                let o = ((y + r) * rw + x + r) * 4;
                for c in 0..3 {
                    buf[o + c] = px[c] * a;
                }
                buf[o + 3] = a;
            }
        }
        let mut tmp = Vec::new();
        for _ in 0..3 {
            for y in 0..rh {
                box_pass(&mut buf, &mut tmp, y * rw, rw, 1, self.half);
            }
            for x in 0..rw {
                box_pass(&mut buf, &mut tmp, x, rh, rw, self.half);
            }
        }
        let corner = (at.0 - r as f64 * self.step, at.1 - r as f64 * self.step);
        let span = |from: f64, n: usize, most: u32| {
            let last = from + n as f64 * self.step;
            let edge = |v: f64| v.clamp(0.0, f64::from(most)) as usize;
            edge(from.floor())..edge(last.ceil())
        };
        let place = |v: usize, from: f64, n: usize| {
            let p = (v as f64 + 0.5 - from) / self.step - 0.5;
            let p = p.clamp(0.0, (n - 1) as f64);
            let i = (p.floor() as usize).min(n.saturating_sub(2));
            (i, (p - i as f64) as f32)
        };
        for y in span(corner.1, rh, h) {
            let (iy, fy) = place(y, corner.1, rh);
            for x in span(corner.0, rw, w) {
                let (ix, fx) = place(x, corner.0, rw);
                let read = |c: usize| {
                    let at = |x: usize, y: usize| buf[(y * rw + x) * 4 + c];
                    let top = at(ix, iy) * (1.0 - fx) + at(ix + 1, iy) * fx;
                    let low = at(ix, iy + 1) * (1.0 - fx) + at(ix + 1, iy + 1) * fx;
                    top * (1.0 - fy) + low * fy
                };
                let a = read(3).clamp(0.0, 1.0);
                if a <= 0.0 {
                    continue;
                }
                let px = &mut onto[(y * w as usize + x) * N..][..N];
                let under = I::read(px);
                let rest = under[3] * (1.0 - a);
                let out = a + rest;
                let mix = |c: usize| (read(c) + under[c] * rest) / out;
                I::write(px, [mix(0), mix(1), mix(2), out]);
            }
        }
    }
}

/// The 2 × 2 that slants a letter by `skew` degrees along a line `axis`
/// degrees round from level, in y-down pixels, as `[xx, yx, xy, yy]`: x' =
/// xx x + xy y, y' = yx x + yy y. A positive skew leans the letter's top to
/// the right. `None` for no slant.
#[must_use]
pub(crate) fn skew_matrix(skew: f32, axis: f32) -> Option<[f32; 4]> {
    if skew == 0.0 || !skew.is_finite() || !axis.is_finite() {
        return None;
    }
    let k = -skew.clamp(-85.0, 85.0).to_radians().tan();
    let (s, c) = axis.to_radians().sin_cos();
    Some([1.0 - c * s * k, -s * s * k, c * c * k, 1.0 + s * c * k])
}

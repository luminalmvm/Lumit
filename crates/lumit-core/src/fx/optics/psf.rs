use std::f64::consts::PI;
use std::sync::OnceLock;

use crate::fx::fft::{fft2_inplace, fftshift2, Cx};
use crate::fx::lens_flare::trace::pupil_mask;

pub const SIZE: u32 = 512;
pub const BUILTINS: u32 = 10;
pub const FOOTPRINT: f32 = 0.25;
pub const MAX_GRID: u32 = 4096;
pub const CORE_SOFT: f32 = 2.0;
const LAMBDA: [f64; 3] = [1.16, 1.0, 0.84];
const LOOKS: u64 = 6;
const EDGE: f64 = 0.6;

#[derive(Debug, Clone, PartialEq)]
pub struct Psf {
    pub size: u32,
    pub rgba: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub q: u32,
    pub iw: u32,
    pub ih: u32,
    pub n: u32,
    pub m: u32,
    pub kx: u32,
    pub ky: u32,
    pub src: [u32; 2],
    pub centre: [f32; 2],
    pub mat: [f32; 4],
    pub core: f32,
    pub taps: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Builtin(u32),
    Layer,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Map {
    pub amount: f32,
    pub source: Source,
    pub at: Placement,
}

#[allow(clippy::too_many_arguments)]
pub fn placement(
    w: u32,
    h: u32,
    quality: u32,
    src: [u32; 2],
    centre: [f32; 2],
    px_per_src: f32,
    rotation: f32,
    squeeze: f32,
    core: f32,
) -> Placement {
    let pps = px_per_src.max(1e-4);
    let sq = squeeze.clamp(0.25, 4.0);
    let half_px = 0.5 * (src[0] as f32).hypot(src[1] as f32) * pps * sq.max(1.0);
    let mut q = [4u32, 2, 1][quality.min(2) as usize];
    loop {
        let (iw, ih) = (w.div_ceil(q).max(1), h.div_ceil(q).max(1));
        let half = (half_px / q as f32).ceil().max(0.0) as u32;
        let (kx, ky) = (half.min(iw - 1), half.min(ih - 1));
        let n = (iw + 2 * kx).next_power_of_two();
        let m = (ih + 2 * ky).next_power_of_two();
        if (n <= MAX_GRID && m <= MAX_GRID) || q >= 64 {
            let (s, c) = rotation.to_radians().sin_cos();
            let k = q as f32 / pps;
            return Placement {
                q,
                iw,
                ih,
                n,
                m,
                kx,
                ky,
                src,
                centre,
                mat: [k * c / sq, -k * s, k * s / sq, k * c],
                core: core.max(0.0),
                taps: (q as f32 / pps).ceil().clamp(1.0, 8.0) as u32,
            };
        }
        q *= 2;
    }
}

pub fn core_weight(r: f32, core: f32) -> f32 {
    if core <= 0.0 {
        return 1.0;
    }
    let u = (r - core) / CORE_SOFT;
    if u <= 0.0 {
        0.0
    } else if u >= 1.0 {
        1.0
    } else {
        u * u * (3.0 - 2.0 * u)
    }
}

fn texel(rgba: &[f32], size: [u32; 2], x: i64, y: i64) -> [f32; 3] {
    if x < 0 || y < 0 || x >= i64::from(size[0]) || y >= i64::from(size[1]) {
        return [0.0; 3];
    }
    let i = (y as usize * size[0] as usize + x as usize) * 4;
    match rgba.get(i..i + 3) {
        Some(c) => [c[0], c[1], c[2]],
        None => [0.0; 3],
    }
}

fn psf_at(rgba: &[f32], size: [u32; 2], x: f32, y: f32) -> [f32; 3] {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let a = texel(rgba, size, x0, y0);
    let b = texel(rgba, size, x0 + 1, y0);
    let d = texel(rgba, size, x0, y0 + 1);
    let e = texel(rgba, size, x0 + 1, y0 + 1);
    [0, 1, 2].map(|c| {
        let top = a[c] + (b[c] - a[c]) * fx;
        let bottom = d[c] + (e[c] - d[c]) * fx;
        top + (bottom - top) * fy
    })
}

pub fn kernel(at: &Placement, rgba: &[f32]) -> Vec<[f32; 3]> {
    let (n, m) = (at.n as i64, at.m as i64);
    let (kx, ky) = (i64::from(at.kx), i64::from(at.ky));
    let t = at.taps.max(1);
    let mut out = vec![[0.0f32; 3]; (n * m) as usize];
    for gy in 0..m {
        let dy = if gy > ky { gy - m } else { gy };
        if dy.abs() > ky {
            continue;
        }
        for gx in 0..n {
            let dx = if gx > kx { gx - n } else { gx };
            if dx.abs() > kx {
                continue;
            }
            let mut v = [0.0f32; 3];
            for j in 0..t {
                for i in 0..t {
                    let ox = dx as f32 + (i as f32 + 0.5) / t as f32 - 0.5;
                    let oy = dy as f32 + (j as f32 + 0.5) / t as f32 - 0.5;
                    let sx = at.centre[0] + at.mat[0] * ox + at.mat[1] * oy;
                    let sy = at.centre[1] + at.mat[2] * ox + at.mat[3] * oy;
                    let c = psf_at(rgba, at.src, sx, sy);
                    for (a, b) in v.iter_mut().zip(c) {
                        *a += b;
                    }
                }
            }
            let r = (dx as f32).hypot(dy as f32) * at.q as f32;
            let k = core_weight(r, at.core) / (t * t) as f32;
            if let Some(o) = out.get_mut((gy * n + gx) as usize) {
                *o = v.map(|c| c * k);
            }
        }
    }
    out
}

pub fn seed(light: &[[f32; 4]], w: u32, h: u32, at: &Placement) -> Vec<[f32; 4]> {
    let (q, w, h) = (at.q as usize, w as usize, h as usize);
    let mut out = vec![[0.0f32; 4]; (at.n * at.m) as usize];
    if w == 0 || h == 0 {
        return out;
    }
    let scale = 1.0 / (q * q) as f32;
    for gy in 0..at.ih as usize {
        for gx in 0..at.iw as usize {
            let mut acc = [0.0f32; 4];
            for j in 0..q {
                for i in 0..q {
                    let x = (gx * q + i).min(w - 1);
                    let y = (gy * q + j).min(h - 1);
                    if let Some(c) = light.get(y * w + x) {
                        for (a, b) in acc.iter_mut().zip(c) {
                            *a += b;
                        }
                    }
                }
            }
            if let Some(o) = out.get_mut(gy * at.n as usize + gx) {
                *o = acc.map(|a| a * scale);
            }
        }
    }
    out
}

pub fn spread(light: &[[f32; 4]], w: u32, h: u32, at: &Placement, rgba: &[f32]) -> Vec<[f32; 4]> {
    let (n, m) = (at.n as usize, at.m as usize);
    let grid = seed(light, w, h, at);
    let ker = kernel(at, rgba);
    let mut out = vec![[0.0f32; 4]; (at.iw * at.ih) as usize];
    let gain = ((n * m) as f64).sqrt();
    let mut spectra: Vec<Vec<Cx>> = Vec::with_capacity(3);
    for c in 0..3 {
        let total: f64 = ker.iter().map(|k| f64::from(k[c])).sum();
        let norm = if total.abs() > 1e-30 {
            1.0 / total
        } else {
            0.0
        };
        let mut z: Vec<Cx> = ker
            .iter()
            .map(|k| Cx::new(f64::from(k[c]) * norm, 0.0))
            .collect();
        fft2_inplace(&mut z, n, m, false);
        spectra.push(z);
    }
    for (c, kc) in [0usize, 1, 2, 1].into_iter().enumerate() {
        let mut z: Vec<Cx> = grid.iter().map(|g| Cx::new(f64::from(g[c]), 0.0)).collect();
        fft2_inplace(&mut z, n, m, false);
        if let Some(k) = spectra.get(kc) {
            for (a, b) in z.iter_mut().zip(k) {
                *a = *a * *b;
            }
        }
        fft2_inplace(&mut z, n, m, true);
        for y in 0..at.ih as usize {
            for x in 0..at.iw as usize {
                if let (Some(o), Some(v)) = (out.get_mut(y * at.iw as usize + x), z.get(y * n + x))
                {
                    o[c] = (v.re * gain) as f32;
                }
            }
        }
    }
    out
}

pub fn builtin(index: u32) -> Option<&'static Psf> {
    static MAPS: [OnceLock<Psf>; BUILTINS as usize] =
        [const { OnceLock::new() }; BUILTINS as usize];
    let slot = MAPS.get(usize::try_from(index.checked_sub(1)?).ok()?)?;
    Some(slot.get_or_init(|| generate(index)))
}

fn hash(i: i64, j: i64, seed: u64) -> f64 {
    let mut h = (i as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
        .wrapping_add(seed.wrapping_mul(0x1656_67B1_9E37_79F9));
    h ^= h >> 31;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 27;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

fn noise(x: f64, y: f64, seed: u64) -> f64 {
    let (x0, y0) = (x.floor(), y.floor());
    let s = |t: f64| t * t * (3.0 - 2.0 * t);
    let (fx, fy) = (s(x - x0), s(y - y0));
    let (i, j) = (x0 as i64, y0 as i64);
    let top = hash(i, j, seed) + (hash(i + 1, j, seed) - hash(i, j, seed)) * fx;
    let bottom = hash(i, j + 1, seed) + (hash(i + 1, j + 1, seed) - hash(i, j + 1, seed)) * fx;
    let spread = ((1.0 - fx).powi(2) + fx * fx) * ((1.0 - fy).powi(2) + fy * fy);
    (top + (bottom - top) * fy) / spread.sqrt()
}

fn fbm(x: f64, y: f64, seed: u64) -> f64 {
    (0..4u32)
        .map(|o| {
            let f = f64::from(1u32 << o);
            noise(x * f, y * f, seed + u64::from(o)) * 0.5f64.powi(o as i32)
        })
        .sum::<f64>()
        / 1.875
}

fn lines(t: f64, count: i64, width: f64, seed: u64) -> f64 {
    (0..count)
        .map(|k| {
            let at = hash(k, 7, seed) * 0.95;
            let d = ((t - at).abs() / width).min(1.0);
            1.0 - d * d * (3.0 - 2.0 * d)
        })
        .fold(0.0, f64::max)
}

fn iris(u: f64, v: f64, blades: u32, roundness: f32, radius: f64) -> f64 {
    f64::from(pupil_mask(
        u as f32,
        v as f32,
        blades,
        0.0,
        roundness,
        (1.5 / radius) as f32,
    ))
}

type Pupil = dyn Fn(f64, f64, f64, u64) -> (f64, f64);

fn round(u: f64, v: f64, r: f64) -> f64 {
    iris(u, v, 16, 1.0, r)
}

fn generate(index: u32) -> Psf {
    match index {
        1 => far_field(30.0, 1, &|u, v, r, _| (iris(u, v, 5, 0.0, r), 0.0)),
        2 => far_field(30.0, 1, &|u, v, r, _| (iris(u, v, 6, 0.0, r), 0.0)),
        3 => far_field(30.0, 1, &|u, v, r, _| (iris(u, v, 9, 0.3, r), 0.0)),
        4 => far_field(14.0, 1, &|u, v, r, _| (iris(u, v, 7, 0.0, r), 0.0)),
        5 => far_field(40.0, LOOKS, &|u, v, r, k| {
            let smear = fbm(u * 3.0, v * 0.8, 51);
            (
                round(u, v, r) * (1.0 - 0.45 * smear.max(0.0)),
                2.4 * fbm(u * 1.6, v * 1.6, 52 + 8 * k),
            )
        }),
        6 => far_field(40.0, LOOKS, &|u, v, r, k| {
            (round(u, v, r), 0.9 * noise(u * 14.0, v * 14.0, 61 + k))
        }),
        7 => far_field(40.0, LOOKS, &|u, v, r, k| {
            let (cx, cy) = ((u / 0.08).floor() as i64, (v / 0.08).floor() as i64);
            let seed = 71 + 4 * k;
            let mut dot = 0.0f64;
            for j in cy - 1..=cy + 1 {
                for i in cx - 1..=cx + 1 {
                    if hash(i, j, seed) > 0.0 {
                        let px = (i as f64 + 0.5 + 0.5 * hash(i, j, seed + 1)) * 0.08;
                        let py = (j as f64 + 0.5 + 0.5 * hash(i, j, seed + 2)) * 0.08;
                        let d = ((u - px).hypot(v - py) / 0.03).min(1.0);
                        dot = dot.max(1.0 - d * d * (3.0 - 2.0 * d));
                    }
                }
            }
            (round(u, v, r), PI * dot)
        }),
        8 => far_field(36.0, LOOKS, &|u, v, r, k| {
            let l = lines(u, 9, 0.025, 81 + 2 * k).max(lines(v, 9, 0.025, 82 + 2 * k));
            (iris(u, v, 8, 0.6, r), PI * l)
        }),
        9 => far_field(30.0, 1, &|u, v, r, _| (iris(2.0 * u, v, 10, 0.7, r), 0.0)),
        _ => far_field(30.0, LOOKS, &|u, v, r, k| {
            (
                iris(2.0 * u, v, 10, 0.7, r),
                PI * lines(u, 7, 0.02, 101 + k),
            )
        }),
    }
}

fn far_field(radius: f64, looks: u64, pupil: &Pupil) -> Psf {
    let n = SIZE as usize;
    let mut sum = vec![[0.0f64; 3]; n * n];
    for (c, lambda) in LAMBDA.iter().enumerate() {
        let r = radius / lambda;
        for k in 0..looks {
            let mut field = vec![Cx::ZERO; n * n];
            for y in 0..n {
                for x in 0..n {
                    let u = (x as f64 - n as f64 * 0.5) / r;
                    let v = (y as f64 - n as f64 * 0.5) / r;
                    if u * u + v * v > 4.0 {
                        continue;
                    }
                    let (a, phase) = pupil(u, v, r, k);
                    if let (true, Some(f)) = (a > 0.0, field.get_mut(y * n + x)) {
                        *f = Cx::cis(phase / lambda).scale(a);
                    }
                }
            }
            fft2_inplace(&mut field, n, n, false);
            fftshift2(&mut field, n, n);
            for (o, z) in sum.iter_mut().zip(&field) {
                o[c] += z.norm_sq();
            }
        }
    }
    let half = n as f64 * 0.5;
    for (i, o) in sum.iter_mut().enumerate() {
        let r = ((i % n) as f64 - half).hypot((i / n) as f64 - half) / half;
        let t = ((r - EDGE) / (1.0 - EDGE)).clamp(0.0, 1.0);
        let keep = 1.0 - t * t * (3.0 - 2.0 * t);
        o.iter_mut().for_each(|v| *v *= keep);
    }
    let mut rgba = vec![0.0f32; n * n * 4];
    for c in 0..3 {
        let total: f64 = sum.iter().map(|o| o[c]).sum();
        let norm = if total > 0.0 { 1.0 / total } else { 0.0 };
        for (i, o) in sum.iter().enumerate() {
            if let Some(v) = rgba.get_mut(i * 4 + c) {
                *v = (o[c] * norm) as f32;
            }
        }
    }
    Psf { size: SIZE, rgba }
}

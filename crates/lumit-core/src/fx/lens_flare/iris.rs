use super::params::FlareExtras;
use crate::fx::optics::{aperture::Aperture, dust};

pub const PUPIL_RES: usize = 512;
pub const PUPIL_REACH: f32 = 1.1;

pub fn wants_table(ex: &FlareExtras) -> bool {
    ex.shape != 0 || ex.wear > 0.0 || ex.interior_dust > 0.0 || ex.fibres > 0.0
}

pub fn pupil_table(
    ex: &FlareExtras,
    blades: u32,
    rot_rad: f32,
    roundness: f32,
    picture: Option<&[f32]>,
) -> Vec<f32> {
    use rayon::prelude::*;
    let iris = Aperture {
        shape: ex.shape.min(2),
        wear: ex.wear,
        ..Aperture::IRIS
    };
    let n = PUPIL_RES;
    let unit = |i: usize| (i as f32 / (n - 1) as f32 * 2.0 - 1.0) * PUPIL_REACH;
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            let (u, v) = (unit(k % n), unit(k / n));
            let open = match picture {
                Some(t) => t.get(k).copied().unwrap_or(0.0),
                None => iris.at(u, v, blades, rot_rad, roundness),
            };
            if open <= 0.0 {
                return 0.0;
            }
            let specks = dust::at(u, v, ex.interior_dust, ex.fibres);
            open * (1.0 - ex.dust_strength * (1.0 - specks))
        })
        .collect()
}

pub fn picture_open(rgba: &[f32], w: usize, h: usize, rot_rad: f32) -> Vec<f32> {
    use rayon::prelude::*;
    let n = PUPIL_RES;
    let unit = |i: usize| (i as f32 / (n - 1) as f32 * 2.0 - 1.0) * PUPIL_REACH;
    let half = 0.5 * w.min(h) as f32;
    let (s, c) = rot_rad.sin_cos();
    (0..n * n)
        .into_par_iter()
        .map(|k| {
            let (u, v) = (unit(k % n), unit(k / n));
            let x = (0.5 * w as f32 + (c * u + s * v) * half).floor();
            let y = (0.5 * h as f32 + (c * v - s * u) * half).floor();
            if !(x >= 0.0 && y >= 0.0 && x < w as f32 && y < h as f32) {
                return 0.0;
            }
            let i = (y as usize * w + x as usize) * 4;
            rgba.get(i..i + 3).map_or(0.0, |p| {
                (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]).clamp(0.0, 1.0)
            })
        })
        .collect()
}

pub fn picture_key(table: &[f32]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for v in table {
        v.to_bits().hash(&mut h);
    }
    h.finish().max(1)
}

pub fn pupil_at(table: &[f32], u: f32, v: f32) -> f32 {
    let n = PUPIL_RES;
    let last = (n - 1) as f32;
    let fx = (u / PUPIL_REACH * 0.5 + 0.5) * last;
    let fy = (v / PUPIL_REACH * 0.5 + 0.5) * last;
    if !(fx >= 0.0 && fy >= 0.0 && fx <= last && fy <= last) {
        return 0.0;
    }
    let x0 = (fx as usize).min(n - 2);
    let y0 = (fy as usize).min(n - 2);
    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
    let at = |i: usize| table.get(i).copied().unwrap_or(0.0);
    let i = y0 * n + x0;
    let a = at(i) + (at(i + 1) - at(i)) * tx;
    let b = at(i + n) + (at(i + n + 1) - at(i + n)) * tx;
    a + (b - a) * ty
}

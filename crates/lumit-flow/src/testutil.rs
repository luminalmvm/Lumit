use super::Gray;

/// Deterministic integer hash → [0,1) (no rand dependency; same every run).
pub fn hash01(ix: i32, iy: i32, seed: u32) -> f32 {
    let mut n = (ix as u32)
        .wrapping_mul(1_619)
        .wrapping_add((iy as u32).wrapping_mul(31_337))
        .wrapping_add(seed.wrapping_mul(1_013));
    n = (n >> 13) ^ n;
    n = n
        .wrapping_mul(
            n.wrapping_mul(n)
                .wrapping_mul(60_493)
                .wrapping_add(19_990_303),
        )
        .wrapping_add(1_376_312_589);
    (n & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn smoothstep(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn value_noise(x: f32, y: f32, seed: u32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = smoothstep(x - ix);
    let fy = smoothstep(y - iy);
    let (ix, iy) = (ix as i32, iy as i32);
    let a = hash01(ix, iy, seed);
    let b = hash01(ix + 1, iy, seed);
    let c = hash01(ix, iy + 1, seed);
    let d = hash01(ix + 1, iy + 1, seed);
    (a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy
}

/// A Perlin-style multi-octave texture, evaluated continuously — sampling
/// it at shifted/rotated coordinates gives exact ground-truth motion.
pub fn perlin(x: f32, y: f32, seed: u32) -> f32 {
    0.40 * value_noise(x / 64.0, y / 64.0, seed)
        + 0.35 * value_noise(x / 24.0, y / 24.0, seed.wrapping_add(7))
        + 0.25 * value_noise(x / 10.0, y / 10.0, seed.wrapping_add(13))
}

/// Fine-grained detail octave — mix into `perlin` when a scene needs real
/// 2D texture at patch (8 px) scale, as photographed surfaces have.
pub fn detail(x: f32, y: f32, seed: u32) -> f32 {
    value_noise(x / 8.0, y / 8.0, seed.wrapping_add(23))
}

pub fn render(w: usize, h: usize, f: impl Fn(f32, f32) -> f32) -> Gray {
    let mut data = vec![0f32; w * h];
    for y in 0..h {
        for x in 0..w {
            data[y * w + x] = f(x as f32, y as f32).clamp(0.0, 1.0);
        }
    }
    Gray { w, h, data }
}

/// Mean endpoint error against an analytic flow, over the interior
/// (borders are unknowable — content enters/leaves the frame there).
pub fn mean_epe(
    f: &super::FlowField,
    margin: usize,
    truth: impl Fn(usize, usize) -> (f32, f32),
) -> f32 {
    let (mut sum, mut n) = (0.0f64, 0usize);
    for y in margin..f.h - margin {
        for x in margin..f.w - margin {
            let i = y * f.w + x;
            let (tu, tv) = truth(x, y);
            let e = f64::from(((f.u[i] - tu).powi(2) + (f.v[i] - tv).powi(2)).sqrt());
            sum += e;
            n += 1;
        }
    }
    (sum / n as f64) as f32
}

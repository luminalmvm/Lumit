use super::bake::FlareBaked;
use super::iris::{pupil_at, PUPIL_REACH};
use super::params::{
    sensor_diag_mm, LensFlareParams, APERTURE_RES, APERTURE_SIZE, STARBURST_FIELDS, STARBURST_RES,
    STARBURST_SAMPLES,
};
use super::trace::{pupil_mask, trace_transmit};
use crate::fx::cie;
use crate::fx::fft::{fft2_inplace, fftshift2, Cx};

const STARBURST_PEAK: f32 = 5.0;
const LEAST_OPEN: f32 = 0.35;

fn soften(pattern: &[f32], n: usize) -> Vec<f32> {
    let last = n.saturating_sub(1);
    let across: Vec<f32> = (0..n * n)
        .map(|k| {
            let (x, row) = (k % n, k / n * n);
            let sides = pattern[row + x.saturating_sub(1)] + pattern[row + (x + 1).min(last)];
            0.5 * pattern[k] + 0.25 * sides
        })
        .collect();
    (0..n * n)
        .map(|k| {
            let (x, y) = (k % n, k / n);
            let sides = across[y.saturating_sub(1) * n + x] + across[(y + 1).min(last) * n + x];
            0.5 * across[k] + 0.25 * sides
        })
        .collect()
}

pub fn iris_mask(p: &LensFlareParams, rot: f32, roundness: f32, pupil: &[f32]) -> Vec<f32> {
    use rayon::prelude::*;
    let n = APERTURE_RES as usize;
    let softness = (p.aperture_softness * 0.25).max(0.004);
    (0..n * n)
        .into_par_iter()
        .with_min_len(n)
        .map(|k| {
            let (u, v) = aperture_point(k % n, k / n);
            if pupil.is_empty() {
                pupil_mask(u, v, p.blades, rot, roundness, softness)
            } else {
                pupil_at(pupil, u, v)
            }
        })
        .collect()
}

fn aperture_point(x: usize, y: usize) -> (f32, f32) {
    let last = (APERTURE_RES - 1) as f32;
    let ndc = |i: usize| 2.0 * (i as f32 / last) - 1.0;
    (ndc(x) / APERTURE_SIZE, ndc(y) / APERTURE_SIZE)
}

pub(crate) fn vignettes(baked: &FlareBaked, sensor_w_mm: f32) -> Vec<f32> {
    use rayon::prelude::*;
    let n = APERTURE_RES as usize;
    let half_diag = 0.5 * sensor_diag_mm(sensor_w_mm);
    let widest = (half_diag / baked.focal_mm.max(1e-3)).atan();
    let front_z = baked.surfaces.first().map_or(0.0, |s| s.z_mm);
    let entrance_mm = (baked.focal_mm / (2.0 * baked.native_fstop.max(0.7)))
        .clamp(1.0, baked.front_semi_ap.max(1.0));
    let mut passes: Vec<f32> = (0..STARBURST_FIELDS * n * n)
        .into_par_iter()
        .with_min_len(n)
        .map(|k| {
            let theta = (k / (n * n)) as f32 / (STARBURST_FIELDS - 1) as f32 * widest;
            let dir = [theta.sin(), 0.0, theta.cos()];
            let lead = dir[0] / dir[2] * (front_z - baked.start_z_mm);
            let (u, v) = aperture_point(k % n, k / n % n);
            if u.abs().max(v.abs()) > PUPIL_REACH {
                return 0.0;
            }
            let origin = [u * entrance_mm - lead, v * entrance_mm, baked.start_z_mm];
            trace_transmit(baked, 550.0, origin, dir).unwrap_or(0.0)
        })
        .collect();
    hold_open(&mut passes, n * n);
    passes
}

fn hold_open(passes: &mut [f32], slice: usize) {
    let open = |s: &[f32]| s.iter().sum::<f32>();
    let least = LEAST_OPEN * open(&passes[..slice]);
    for at in (slice..passes.len()).step_by(slice) {
        let (nearer, here) = passes.split_at_mut(at);
        if open(&here[..slice]) < least {
            here[..slice].copy_from_slice(&nearer[at - slice..]);
        }
    }
}

pub(crate) fn starburst(mask: &[f32], vignettes: &[f32]) -> Vec<f32> {
    use rayon::prelude::*;
    let n = STARBURST_RES as usize;
    let mut slices: Vec<Vec<f32>> = vignettes
        .par_chunks(n * n)
        .map(|passes| {
            let aperture: Vec<f32> = mask.iter().zip(passes).map(|(m, v)| m * v).collect();
            bake_starburst(&aperture, n)
        })
        .collect();
    let floor = slices.first().map_or(0.0, |s| s.iter().sum::<f32>()) * 1e-3;
    for f in 1..slices.len() {
        if slices[f].iter().sum::<f32>() <= floor {
            slices[f] = slices[f - 1].clone();
        }
    }
    slices.concat()
}

fn phase_at(i: usize, n: usize) -> f64 {
    let lambda_mm = f64::from(cie::LAMBDA_MID) * 1e-6;
    let d_mm = 1.0e3_f64;
    let ndc = 2.0 * (i as f64 / (n - 1) as f64) - 1.0;
    std::f64::consts::PI / (lambda_mm * d_mm) * (ndc * ndc)
}

fn bands() -> impl Iterator<Item = [f32; 4]> {
    (0..STARBURST_SAMPLES).map(|k| {
        let step = k as f32 / STARBURST_SAMPLES as f32;
        let lambda = cie::LAMBDA_MIN + step * (cie::LAMBDA_MAX - cie::LAMBDA_MIN);
        let [r, g, b] = cie::xyz_to_linear_rgb(cie::xyz_at(lambda));
        [cie::LAMBDA_MID / lambda, r, g, b]
    })
}

pub fn wave_tables() -> Vec<f32> {
    let n = STARBURST_RES as usize;
    let turn = |a: f64| [a.cos() as f32, a.sin() as f32];
    let twiddle = (0..n / 2).flat_map(|k| turn(-std::f64::consts::TAU * k as f64 / n as f64));
    let phase = (0..n).flat_map(|i| turn(phase_at(i, n)));
    twiddle
        .chain(phase)
        .chain(bands().flatten())
        .chain([STARBURST_PEAK, 0.0, 0.0, 0.0])
        .collect()
}

pub(crate) fn bake_starburst(aperture: &[f32], n: usize) -> Vec<f32> {
    let phase: Vec<f64> = (0..n).map(|i| phase_at(i, n)).collect();
    let mut cx: Vec<Cx> = (0..n * n)
        .map(|k| Cx::cis(phase[k % n] + phase[k / n]).scale(f64::from(aperture[k])))
        .collect();
    fft2_inplace(&mut cx, n, n, false);
    fftshift2(&mut cx, n, n);
    let pattern: Vec<f32> = cx.iter().map(|z| z.norm_sq().sqrt() as f32).collect();
    let pattern = soften(&pattern, n);

    let mut out = vec![0.0_f32; n * n * 3];
    let bilinear = |u: f32, v: f32| -> f32 {
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return 0.0;
        }
        let fx = u * (n - 1) as f32;
        let fy = v * (n - 1) as f32;
        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let x1 = (x0 + 1).min(n - 1);
        let y1 = (y0 + 1).min(n - 1);
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let a = pattern[y0 * n + x0] * (1.0 - tx) + pattern[y0 * n + x1] * tx;
        let b = pattern[y1 * n + x0] * (1.0 - tx) + pattern[y1 * n + x1] * tx;
        a * (1.0 - ty) + b * ty
    };
    let bands: Vec<[f32; 4]> = bands().collect();
    for y in 0..n {
        for x in 0..n {
            let ndc_x = 2.0 * (x as f32 / (n - 1) as f32) - 1.0;
            let ndc_y = 2.0 * (y as f32 / (n - 1) as f32) - 1.0;
            let mut rgb = [0.0_f32; 3];
            for &[scale, r, g, b] in &bands {
                let val = bilinear(ndc_x * scale * 0.5 + 0.5, ndc_y * scale * 0.5 + 0.5);
                rgb[0] += r * val;
                rgb[1] += g * val;
                rgb[2] += b * val;
            }
            let i = (y * n + x) * 3;
            out[i] = rgb[0].max(0.0);
            out[i + 1] = rgb[1].max(0.0);
            out[i + 2] = rgb[2].max(0.0);
        }
    }
    let peak = out.iter().fold(0.0_f32, |m, &v| m.max(v)).max(1e-9);
    for v in out.iter_mut() {
        *v *= STARBURST_PEAK / peak;
    }
    for y in 0..n {
        let ny = 2.0 * (y as f32 / (n - 1) as f32) - 1.0;
        for x in 0..n {
            let nx = 2.0 * (x as f32 / (n - 1) as f32) - 1.0;
            let r = nx.hypot(ny);
            let t = ((r - 0.7) / 0.3).clamp(0.0, 1.0);
            let window = 1.0 - t * t * (3.0 - 2.0 * t);
            let i = (y * n + x) * 3;
            out[i] *= window;
            out[i + 1] *= window;
            out[i + 2] *= window;
        }
    }
    out
}

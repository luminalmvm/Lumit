use super::coating::{cauchy_ior, fresnel_cos, stack_reflectance, surface_design, FlareSurface};
use crate::fx::cie;

/// The traced wavelengths with their linear-RGB weights. Each traced λ
/// *represents its whole band* of the visible range, so its weight is the
/// band's INTEGRAL of the colour-matching functions (sampled at 2 nm), not a
/// point sample — a 3-band ladder point-sampled at 673 nm would weigh red at
/// a tenth of its true energy and tint every flare blue-green (found by
/// eye). Brightness-normalised by ΣY so the wavelength count (a quality
/// setting) does not change exposure.
pub fn lambda_weights(count: u32, dispersion: f32) -> Vec<(f32, [f32; 3])> {
    let ladder = cie::wavelength_ladder(count as usize, dispersion);
    let band = (cie::LAMBDA_MAX - cie::LAMBDA_MIN) / count.max(1) as f32;
    let band_xyz: Vec<[f32; 3]> = (0..ladder.len())
        .map(|k| {
            let lo = cie::LAMBDA_MIN + band * k as f32;
            let mut acc = [0.0_f32; 3];
            let steps = (band / 2.0).ceil().max(1.0) as usize;
            for i in 0..steps {
                let nm = lo + band * (i as f32 + 0.5) / steps as f32;
                let w = cie::xyz_at(nm);
                acc[0] += w[0];
                acc[1] += w[1];
                acc[2] += w[2];
            }
            let inv = 1.0 / steps as f32;
            [acc[0] * inv, acc[1] * inv, acc[2] * inv]
        })
        .collect();
    let sum_y: f32 = band_xyz.iter().map(|w| w[1]).sum();
    let norm = 1.0 / sum_y.max(1e-6);
    ladder
        .iter()
        .zip(band_xyz)
        .map(|(&(traced_nm, _), xyz)| {
            let rgb = cie::xyz_to_linear_rgb(xyz);
            (
                traced_nm,
                [
                    rgb[0].max(0.0) * norm,
                    rgb[1].max(0.0) * norm,
                    rgb[2].max(0.0) * norm,
                ],
            )
        })
        .collect()
}

/// Lambda samples in the baked reflectance table: [`cie::LAMBDA_MIN`] to
/// [`cie::LAMBDA_MAX`] inclusive at 5 nm - fine enough to resolve a 7-layer
/// stack's W-shaped reflectance, which the traced bands alone cannot.
pub const REFL_LAMBDA_BINS: usize = 69;

/// cos theta bins in the baked reflectance table (bin centres, linear).
pub const REFL_COS_BINS: usize = 16;

/// Radiometric sub-samples per traced wavelength band. Geometry
/// varies slowly with lambda (dispersion is smooth), so the ray path is
/// traced once per band - but the coating reflectance oscillates several
/// times across the visible, so each ray's *energy* is integrated at 8
/// points across its band. Even the lowest quality tier then samples the
/// spectrum 24 times where it sampled 3.
pub const SPECTRAL_SUB: usize = 8;

/// One traced wavelength band with its radiometric sub-samples:
/// the geometry wavelength, and per sub-sample the reflectance table's
/// lambda index plus the CIE weight (already through XYZ to RGB). Across
/// every band the sub-weights sum to one in each channel, so a spectrally
/// flat throughput renders white.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpectralBand {
    /// The wavelength the geometry is traced at (dispersion-scaled).
    pub traced_nm: f32,
    /// Reflectance-table lambda index per sub-sample (the sub-lambda
    /// snapped to the table's 5 nm grid, so the lookup is exact in lambda).
    pub sub_idx: [u32; SPECTRAL_SUB],
    /// Linear working RGB weight per sub-sample.
    pub sub_rgb: [[f32; 3]; SPECTRAL_SUB],
}

/// The traced bands with their radiometric sub-samples - [`lambda_weights`]
/// refined. Same geometry ladder; each band's single RGB weight becomes
/// [`SPECTRAL_SUB`] weights, balanced at the end so an even spectrum is
/// white.
pub fn spectral_bands(count: u32, dispersion: f32) -> Vec<SpectralBand> {
    let ladder = cie::wavelength_ladder(count as usize, dispersion);
    let count = count.max(1) as usize;
    let range = cie::LAMBDA_MAX - cie::LAMBDA_MIN;
    let band_w = range / count as f32;
    // Per band, per sub: the mean CIE XYZ over the sub-span (matching
    // lambda_weights' ~2 nm integration step), divided by SPECTRAL_SUB so
    // the subs sum to the band mean.
    let mut bands_xyz: Vec<[[f32; 3]; SPECTRAL_SUB]> = Vec::with_capacity(count);
    let mut sum_y = 0.0_f32;
    for k in 0..count {
        let lo = cie::LAMBDA_MIN + band_w * k as f32;
        let sub_w = band_w / SPECTRAL_SUB as f32;
        let mut subs = [[0.0_f32; 3]; SPECTRAL_SUB];
        for (si, sub) in subs.iter_mut().enumerate() {
            let s_lo = lo + sub_w * si as f32;
            let steps = (sub_w / 2.0).ceil().max(1.0) as usize;
            let mut acc = [0.0_f32; 3];
            for i in 0..steps {
                let nm = s_lo + sub_w * (i as f32 + 0.5) / steps as f32;
                let w = cie::xyz_at(nm);
                acc[0] += w[0];
                acc[1] += w[1];
                acc[2] += w[2];
            }
            let inv = 1.0 / (steps * SPECTRAL_SUB) as f32;
            *sub = [acc[0] * inv, acc[1] * inv, acc[2] * inv];
            sum_y += sub[1];
        }
        bands_xyz.push(subs);
    }
    let norm = 1.0 / sum_y.max(1e-6);
    let mut bands: Vec<SpectralBand> = ladder
        .iter()
        .zip(bands_xyz)
        .enumerate()
        .map(|(k, (&(traced_nm, _), subs))| {
            let lo = cie::LAMBDA_MIN + band_w * k as f32;
            let sub_w = band_w / SPECTRAL_SUB as f32;
            let mut sub_idx = [0u32; SPECTRAL_SUB];
            let mut sub_rgb = [[0.0_f32; 3]; SPECTRAL_SUB];
            for si in 0..SPECTRAL_SUB {
                let nm = lo + sub_w * (si as f32 + 0.5);
                sub_idx[si] = refl_lambda_index(nm);
                let rgb = cie::xyz_to_linear_rgb(subs[si]);
                sub_rgb[si] = [
                    rgb[0].max(0.0) * norm,
                    rgb[1].max(0.0) * norm,
                    rgb[2].max(0.0) * norm,
                ];
            }
            SpectralBand {
                traced_nm,
                sub_idx,
                sub_rgb,
            }
        })
        .collect();
    // The clamp above only ever adds light, and mostly red: the blue-greens
    // sit far outside Rec. 709 with a large negative red. So the weights are
    // scaled per channel until an even spectrum sums to white, or every ghost
    // leans pink.
    let mut sum = [0.0_f32; 3];
    for sub in bands.iter().flat_map(|b| b.sub_rgb.iter()) {
        for c in 0..3 {
            sum[c] += sub[c];
        }
    }
    for sub in bands.iter_mut().flat_map(|b| b.sub_rgb.iter_mut()) {
        for c in 0..3 {
            sub[c] /= sum[c].max(1e-6);
        }
    }
    bands
}

/// A wavelength snapped to the reflectance table's 5 nm grid.
pub fn refl_lambda_index(nm: f32) -> u32 {
    let step = (cie::LAMBDA_MAX - cie::LAMBDA_MIN) / (REFL_LAMBDA_BINS - 1) as f32;
    (((nm - cie::LAMBDA_MIN) / step).round() as i64).clamp(0, REFL_LAMBDA_BINS as i64 - 1) as u32
}

/// Bake the per-surface reflectance table (see [`FlareBaked::reflectance`]).
/// Direction 0 keys `(n1 = medium before, n2 = medium after)`; direction 1
/// swaps them, which is what a phase-2 backward crossing evaluates.
pub(super) fn bake_reflectance(surfs: &[FlareSurface], camera_gain: f32) -> Vec<f32> {
    let step = (cie::LAMBDA_MAX - cie::LAMBDA_MIN) / (REFL_LAMBDA_BINS - 1) as f32;
    let mut out = vec![0.0_f32; surfs.len() * 2 * REFL_LAMBDA_BINS * REFL_COS_BINS];
    for (si, s) in surfs.iter().enumerate() {
        let design = surface_design(s);
        let bare = design.stack[0].0 <= 0.0;
        for dir in 0..2usize {
            for li in 0..REFL_LAMBDA_BINS {
                let nm = cie::LAMBDA_MIN + step * li as f32;
                let before = if si == 0 {
                    1.0
                } else {
                    cauchy_ior(surfs[si - 1].cauchy_a, surfs[si - 1].cauchy_b, nm)
                };
                let after = cauchy_ior(s.cauchy_a, s.cauchy_b, nm);
                let (n1, n2) = if dir == 0 {
                    (before, after)
                } else {
                    (after, before)
                };
                for ci in 0..REFL_COS_BINS {
                    let cos_i = (ci as f32 + 0.5) / REFL_COS_BINS as f32;
                    let r = if s.coating_layers < -0.5 {
                        (super::camera::camera_reflectance(s.coating_layers, n1, n2, nm, cos_i)
                            * camera_gain)
                            .clamp(0.0, 1.0)
                    } else if bare {
                        fresnel_cos(cos_i, n1, n2)
                    } else {
                        stack_reflectance(cos_i, n1, n2, &design, nm)
                    };
                    out[((si * 2 + dir) * REFL_LAMBDA_BINS + li) * REFL_COS_BINS + ci] = r;
                }
            }
        }
    }
    out
}

/// Read the baked table at (surface, direction, lambda index, cos theta):
/// linear interpolation across the cos bins, exact in lambda (the caller's
/// index is already on the grid). The WGSL trace mirrors this arithmetic
/// op for op.
pub fn refl_lookup(table: &[f32], surf: usize, reverse: bool, lambda_idx: u32, cos_i: f32) -> f32 {
    let base = ((surf * 2 + usize::from(reverse)) * REFL_LAMBDA_BINS + lambda_idx as usize)
        * REFL_COS_BINS;
    let c = cos_i.clamp(0.0, 1.0) * REFL_COS_BINS as f32 - 0.5;
    let j0 = (c.floor().max(0.0) as usize).min(REFL_COS_BINS - 1);
    let j1 = (j0 + 1).min(REFL_COS_BINS - 1);
    let f = (c - j0 as f32).clamp(0.0, 1.0);
    let (Some(&a), Some(&b)) = (table.get(base + j0), table.get(base + j1)) else {
        return 0.0;
    };
    a + (b - a) * f
}

/// Raster pixels per sensor mm for a `w`-wide target: resolution-independent
/// framing (§2.3), matching [`light_direction`]'s half-sensor convention.
pub fn screen_transform(w: u32, sensor_w_mm: f32) -> f32 {
    w as f32 / sensor_w_mm
}

// ---------------------------------------------------------------------------
// CPU reference renderer (the §1.6 staged oracle's frame side; not a
// production path — the CPU degradation rung renders the effect as identity).
// ---------------------------------------------------------------------------

use super::gradient::{display_value, linear_value};
use super::{matte_strength, matte_toward, perceptual, unpremult};
use crate::fx::noise::{hash01, value3};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AddGrainParams {
    /// The grain's amplitude in perceptual units, per channel — Intensity, the
    /// channel gain and the fixed 0.1 scale already multiplied together.
    pub amplitude: [f32; 3],
    /// `1 ÷ Size`, raster pixels.
    pub inv_size: f32,
    /// Softness ÷ 100.
    pub softness: f32,
    /// The three tonal weights, each already divided by 100.
    pub tonal: [f32; 3],
    /// True to read one lane for all three channels.
    pub monochrome: bool,
    pub display: bool,
    pub seed: u32,
    /// The frame's draw, zero when Animate is off.
    pub tick: i32,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
}

/// One channel's grain at one cell coordinate — the expression both paths
/// evaluate. The hard reading is one flat cell, the soft one the same lattice
/// interpolated, and Softness crossfades them (§3.77's second note).
#[must_use]
pub fn grain_at(qx: f32, qy: f32, lane: u32, p: &AddGrainParams) -> f32 {
    let hard = hash01(p.seed, lane, qx.floor() as i32, qy.floor() as i32, p.tick) * 2.0 - 1.0;
    let soft = value3(p.seed, lane, qx, qy, p.tick as f32, 0);
    hard + (soft - hard) * p.softness
}

/// Add grain (docs/08 §3.77) — the CPU reference and §1.6 oracle. Unpremultiplied
/// (§2.2); the wobble is added on the perceptual value and squared back.
pub fn add_grain(rgba: &mut [f32], w: u32, h: u32, p: &AddGrainParams) {
    add_grain_matted(rgba, w, h, p, &[]);
}

/// [`add_grain`] driven by a matte (docs/08 §2.6): each pixel's matte
/// strength `k` pulls its **Intensity toward 0** ([`matte_toward`], on the
/// amplitude Intensity is spent into) before the grain is added.
///
/// Not the generic dissolve, because the wobble is added on the *perceptual*
/// value and squared back: half the Intensity is a genuinely finer grain, not a
/// half-fade of a coarse one. An empty matte is the unmatted path to the byte.
pub fn add_grain_matted(rgba: &mut [f32], w: u32, h: u32, p: &AddGrainParams, matte: &[f32]) {
    // Intensity 0: the bit-exact identity, and it needs saying rather than
    // arriving — `perceptual(v)²` is not `v` in the last bit (the WGSL twin
    // short-circuits identically). The matte can only shrink the amplitude, so
    // this holds under one too.
    if p.amplitude[0] == 0.0 && p.amplitude[1] == 0.0 && p.amplitude[2] == 0.0 {
        return;
    }
    for y in 0..h {
        for x in 0..w {
            let d = ((y * w + x) * 4) as usize;
            let a = rgba[d + 3];
            let u = unpremult(&rgba[d..d + 4]);
            let qx = (x as f32 + 0.5) * p.inv_size;
            let qy = (y as f32 + 0.5) * p.inv_size;
            let k = matte_strength(matte, d);
            for c in 0..3 {
                let v = if p.display {
                    display_value(u[c].max(0.0))
                } else {
                    perceptual(u[c])
                };
                // Three hats summing to one, so 100/100/100 is provably neutral.
                let h0 = (1.0 - 2.0 * v).clamp(0.0, 1.0);
                let h2 = (2.0 * v - 1.0).clamp(0.0, 1.0);
                let weight = p.tonal[0] * h0 + p.tonal[1] * (1.0 - h0 - h2) + p.tonal[2] * h2;
                let lane = if p.monochrome { 0 } else { c as u32 };
                let g = grain_at(qx, qy, lane, p);
                let amp = matte_toward(p.amplitude[c], 0.0, k);
                let out = (v + g * amp * weight).max(0.0);
                let lit = if p.display {
                    linear_value(out)
                } else {
                    out * out
                };
                rgba[d + c] = rgba[d + c] * (1.0 - p.mix) + lit * a * p.mix;
            }
        }
    }
}

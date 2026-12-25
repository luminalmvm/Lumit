use crate::fx::maths::{glow_bright, glow_gate};

pub fn glow_seed(
    src: &[f32],
    whole_colour: bool,
    threshold: f32,
    knee: f32,
    matte: &[f32],
) -> Vec<f32> {
    let mut seed = vec![0.0f32; src.len()];
    for (i, (out, px)) in seed
        .chunks_exact_mut(4)
        .zip(src.chunks_exact(4))
        .enumerate()
    {
        let k = if matte.is_empty() {
            1.0
        } else {
            super::matte_strength(matte, i * 4)
        };
        let gate = glow_gate(px[0].max(px[1]).max(px[2]) * k, threshold, knee);
        for (o, x) in out.iter_mut().zip(px) {
            *o = if whole_colour {
                (x * k).max(0.0) * gate
            } else {
                glow_bright(x * k, threshold, knee)
            };
        }
    }
    seed
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowEdge {
    pub step: i32,
    pub gain: f32,
}

impl GlowEdge {
    #[must_use]
    pub fn of(width_px: f32) -> Self {
        let step = width_px.round().clamp(1.0, 100.0);
        Self {
            step: step as i32,
            gain: width_px / step,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn glow_edge_seed(
    src: &[f32],
    w: u32,
    h: u32,
    halo: &super::GlowHalo,
    edge: GlowEdge,
    threshold: f32,
    knee: f32,
    matte: &[f32],
) -> Vec<f32> {
    const AROUND: [(i32, i32); 8] = [
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ];
    let mut seed = vec![0.0f32; src.len()];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let i = ((y * w as i32 + x) * 4) as usize;
            let k = super::matte_strength(matte, i);
            let mut lit = [0.0f32; 4];
            lit.copy_from_slice(&src[i..i + 4]);
            let (mut gx, mut gy) = ([0.0f32; 4], [0.0f32; 4]);
            for (dx, dy) in AROUND {
                let sx = (x + dx * edge.step).clamp(0, w as i32 - 1);
                let sy = (y + dy * edge.step).clamp(0, h as i32 - 1);
                let s = ((sy * w as i32 + sx) * 4) as usize;
                for c in 0..4 {
                    let v = src[s + c].max(0.0);
                    lit[c] = lit[c].max(v);
                    let root = v.sqrt();
                    gx[c] += root * (dx * (2 - dy.abs())) as f32;
                    gy[c] += root * (dy * (2 - dx.abs())) as f32;
                }
            }
            let mut e: [f32; 4] =
                std::array::from_fn(|c| (gx[c] * gx[c] + gy[c] * gy[c]).sqrt() * k);
            if halo.whole_colour {
                e = [e.into_iter().fold(0.0, f32::max); 4];
            }
            for c in 0..4 {
                let strength = e[c].min(1.0) * glow_gate(e[c], threshold, knee);
                seed[i + c] = lit[c] * strength * k * edge.gain;
            }
        }
    }
    seed
}

/// How far out a glow's gaussian is read, in σ. The kernel is down to e⁻¹⁸ of
/// its peak there, so even a very bright highlight never shows the square the
/// two passes would otherwise stop in.
pub const GLOW_GAUSS_REACH: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowGaussian {
    /// The grid it is blurred on, in full-size pixels a texel: a quarter of σ,
    /// so a wide glow reads 6σ out for no more than a narrow one costs.
    pub step: f32,
    /// σ in texels of that grid, less the little the tent already blurred.
    pub sigma: f32,
    pub reach: f32,
}

/// The gaussian behind a glow of `radius_px` at Falloff 0 on a `w × h`
/// picture. σ is half the Radius, as it always was.
pub fn glow_gaussian_plan(radius_px: f32, w: u32, h: u32) -> GlowGaussian {
    let sigma = radius_px.max(0.0) * 0.5;
    let step = if sigma > 3.0 {
        let room = (2 * w.max(h)).max(2) as f32;
        (sigma * 0.25).round().clamp(2.0, room)
    } else {
        1.0
    };
    // The tent and the scale-up are blurs of their own, step² ÷ 6 and step² ÷ 3
    // of variance an axis, so the grid takes that back off and the finished halo
    // keeps its width.
    let grid_sigma = if step > 1.0 {
        (sigma * sigma - step * step * 0.5).max(0.0).sqrt() / step
    } else {
        sigma
    };
    GlowGaussian {
        step,
        sigma: grid_sigma.max(1e-3),
        // Only a capped step reads further than 30, and its grid is one texel.
        reach: (GLOW_GAUSS_REACH * sigma / step).min(4.0 * GLOW_GAUSS_REACH),
    }
}

/// The halo at Falloff 0 (docs/08 §3.3): the bright pass tent-sampled onto a
/// grid, blurred there by the same two passes as Gaussian blur, and scaled back
/// up through a cubic B-spline. At a Radius of 6 or less the grid is the
/// picture itself.
pub fn glow_gaussian(seed: &[f32], w: u32, h: u32, g: &GlowGaussian) -> Vec<f32> {
    let (fw, fh) = (w as usize, h as usize);
    // A grid as fine as the picture is the picture, as on the GPU.
    if g.step <= 1.0 {
        let lit = glow_gauss_pass(seed, fw, fh, g, false);
        return glow_gauss_pass(&lit, fw, fh, g, true);
    }
    let (cw, ch) = (glow_grid(w, g.step) as usize, glow_grid(h, g.step) as usize);
    let out = [0.0, glow_margin(g.step)];
    let across = glow_tent(seed, (fw, fh), (cw, fh), g.step, out, true);
    let coarse = glow_tent(&across, (cw, fh), (cw, ch), g.step, out, false);
    let lit = glow_gauss_pass(&coarse, cw, ch, g, false);
    let lit = glow_gauss_pass(&lit, cw, ch, g, true);
    let mut halo = vec![0.0f32; seed.len()];
    let back = [glow_margin(g.step), 0.0];
    glow_up_add(&mut halo, (fw, fh), &lit, (cw, ch), g.step, back, b_spline);
    halo
}

/// One axis of `fx_blur.wgsl` with σ and reach set apart, edges repeated.
fn glow_gauss_pass(src: &[f32], w: usize, h: usize, g: &GlowGaussian, down: bool) -> Vec<f32> {
    let r = g.reach.ceil() as i32;
    let weights: Vec<f32> = (-r..=r)
        .map(|i| {
            let d = i as f32 / g.sigma.max(1e-3);
            (-0.5 * d * d).exp()
        })
        .collect();
    // Added up in tap order, as the WGSL loop adds them.
    let wsum = weights.iter().fold(0.0f32, |a, b| a + b);
    let mut out = vec![0.0f32; src.len()];
    let len = if down { h } else { w } as i32;
    for y in 0..h {
        for x in 0..w {
            let along = if down { y } else { x } as i32;
            let mut acc = [0.0f32; 4];
            for (k, wt) in weights.iter().enumerate() {
                let q = (along + k as i32 - r).clamp(0, len - 1) as usize;
                let s = if down {
                    (q * w + x) * 4
                } else {
                    (y * w + q) * 4
                };
                for c in 0..4 {
                    acc[c] += src[s + c] * wt;
                }
            }
            let d = (y * w + x) * 4;
            for c in 0..4 {
                out[d + c] = acc[c] / wsum;
            }
        }
    }
    out
}

/// How many exponentials a halo with Falloff is summed from, each twice as
/// wide as the one before it.
pub const GLOW_OCTAVES: usize = 5;

/// The first exponential's decay length for each pixel of Radius. It keeps
/// the same share of the light inside Radius as the gaussian does (1 − e⁻²),
/// so turning Falloff on doesn't change how big the glow looks.
pub const GLOW_CORE: f32 = 0.285_287;

/// How far out each exponential is read, in decay lengths. It fades to nothing
/// over the last third so even a very bright halo never shows where it stops.
pub const GLOW_REACH: f32 = 16.0;

pub const GLOW_CORES: i32 = 4;
pub const GLOW_CORE_REACH: f32 = 6.0;
pub const GLOW_CORE_FLOOR: f32 = 2.0;

/// How many times finer the grid an exponential is shrunk from has to be, so
/// shrinking a grid again blurs no more than shrinking the picture does.
pub const GLOW_LEAP: f32 = 3.99;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlowOctave {
    /// The grid it is worked out on, in full-size pixels a texel. One decay
    /// length, so the cost doesn't grow with the size of the glow.
    pub step: f32,
    /// The decay length in texels of that grid.
    pub lambda: f32,
    pub reach: f32,
    pub taps: i32,
    /// Its share of the halo's light. A halo's shares add up to one.
    pub weight: f32,
}

/// The five exponentials behind a halo of `radius_px` and `falloff` on a
/// `w × h` picture. Each one is twice as wide as the last and gets
/// `falloff ÷ (1 + falloff)` of the light the one before it got, so a higher
/// Falloff sends more light further out. Shared by the CPU and the WGSL paths
/// so they walk the same numbers.
pub fn glow_octaves(radius_px: f32, falloff: f32, w: u32, h: u32) -> [GlowOctave; GLOW_OCTAVES] {
    // Written this way round so an infinite Falloff is 1 rather than NaN.
    let ratio = 1.0 - 1.0 / (1.0 + falloff.max(0.0));
    // Past twice the picture the grid is one texel either way, and a bigger
    // step would only make the tent pass longer.
    let cap = (2.0 * w.max(h) as f32).max(1.0);
    let mut lambda = radius_px.max(0.0) * GLOW_CORE;
    let (mut share, mut total) = (1.0f32, 0.0f32);
    let mut out = [GlowOctave {
        step: 1.0,
        lambda: 0.0,
        reach: 0.0,
        taps: 0,
        weight: 0.0,
    }; GLOW_OCTAVES];
    for o in &mut out {
        *o = glow_octave(lambda, share, cap);
        total += share;
        share *= ratio;
        lambda *= 2.0;
    }
    for o in &mut out {
        o.weight /= total;
    }
    out
}

fn glow_octave(lambda: f32, weight: f32, cap: f32) -> GlowOctave {
    let step = lambda.clamp(1.0, cap);
    let l = (lambda / step).max(1e-3);
    GlowOctave {
        step,
        lambda: l,
        // The same product the GPU is handed, so the fade lands on the same tap.
        reach: GLOW_REACH * l,
        taps: ((GLOW_REACH * l).ceil() as i32).min(GLOW_REACH as i32),
        weight,
    }
}

pub fn glow_spread(radius_px: f32, falloff: f32, core: f32, w: u32, h: u32) -> Vec<GlowOctave> {
    let mut rings = glow_octaves(radius_px, falloff, w, h).to_vec();
    if core <= 0.0 {
        return rings;
    }
    let cap = (2.0 * w.max(h) as f32).max(1.0);
    let widest = radius_px.max(0.0) * GLOW_CORE;
    let floor = GLOW_CORE_FLOOR.min(widest);
    let (mut share, mut lambda) = (rings[0].weight, widest);
    let mut total = 1.0f32;
    for _ in 0..GLOW_CORES {
        share *= core.min(1.0);
        total += share;
        let narrower = (0.5 * lambda).max(floor);
        if narrower < lambda {
            rings.insert(0, glow_octave(narrower, 0.0, cap));
            lambda = narrower;
        }
        rings[0].weight += share;
    }
    rings.retain(|o| o.weight > 0.0);
    let last = rings.len().saturating_sub(1);
    for (i, o) in rings.iter_mut().enumerate() {
        o.weight /= total;
        if i < last {
            o.reach = GLOW_CORE_REACH * o.lambda;
            o.taps = o.taps.min(o.reach.ceil() as i32);
        }
    }
    rings
}

fn b_spline(t: f32) -> f32 {
    let a = t.abs();
    if a < 1.0 {
        (0.5 * a - 1.0) * a * a + 2.0 / 3.0
    } else if a < 2.0 {
        (2.0 - a) * (2.0 - a) * (2.0 - a) / 6.0
    } else {
        0.0
    }
}

pub fn glow_grid(n: u32, step: f32) -> u32 {
    ((n as f32 / step).ceil() as u32).max(1) + 2 * glow_margin(step) as u32
}

pub fn glow_margin(step: f32) -> f32 {
    if step > 1.0 {
        2.0
    } else {
        0.0
    }
}

pub fn glow_grid_from(n: u32, step: f32, corner: u32) -> (u32, f32) {
    if step <= 1.0 {
        return (glow_grid(n, step), 0.0);
    }
    let start = (f64::from(corner) / f64::from(step)).fract() as f32;
    let across = (n as f32 / step + start).ceil() as u32;
    (across.max(1) + 2 * glow_margin(step) as u32, start)
}

/// The halo for a Falloff or Core above 0 (docs/08 §3.3). Each exponential is
/// tent-sampled onto its own grid, convolved there with a round exponential,
/// and added to the next finer one through a Catmull-Rom filter. The WGSL twin
/// is `fx_glow_exp.wgsl`, pass for pass.
pub fn glow_exponential(seed: &[f32], w: u32, h: u32, octaves: &[GlowOctave]) -> Vec<f32> {
    let full = (w as usize, h as usize);
    let size = |o: &GlowOctave| {
        let side = |n: u32| glow_grid(n, o.step) as usize;
        (side(w), side(h))
    };
    let mut grids: Vec<(f32, (usize, usize), Vec<f32>)> = Vec::new();
    let mut lit: Vec<Vec<f32>> = Vec::new();
    for o in octaves {
        let (cw, ch) = size(o);
        if o.step <= 1.0 {
            lit.push(glow_exp_conv(seed, cw, ch, o));
            continue;
        }
        let near = |(step, ..): &&(f32, (usize, usize), Vec<f32>)| o.step >= step * GLOW_LEAP;
        let coarse = {
            let (step, from, grid) = grids
                .iter()
                .rev()
                .find(near)
                .map_or((1.0, full, seed), |(step, from, grid)| {
                    (*step, *from, grid.as_slice())
                });
            let margins = [glow_margin(step), glow_margin(o.step)];
            let across = glow_tent(grid, from, (cw, from.1), o.step / step, margins, true);
            glow_tent(
                &across,
                (cw, from.1),
                (cw, ch),
                o.step / step,
                margins,
                false,
            )
        };
        lit.push(glow_exp_conv(&coarse, cw, ch, o));
        grids.push((o.step, (cw, ch), coarse));
    }
    let mut halo = vec![0.0f32; seed.len()];
    for at in (1..octaves.len()).rev() {
        let (fine, wide) = (octaves[at - 1], octaves[at]);
        let step = wide.step / fine.step;
        let (finer, wider) = lit.split_at_mut(at);
        glow_up_add(
            &mut finer[at - 1],
            size(&fine),
            &wider[0],
            size(&wide),
            step,
            [wide.step, fine.step].map(glow_margin),
            catmull_rom,
        );
    }
    let first = octaves[0];
    glow_up_add(
        &mut halo,
        full,
        &lit[0],
        size(&first),
        first.step,
        [glow_margin(first.step), 0.0],
        catmull_rom,
    );
    halo
}

pub(super) fn glow_tent(
    src: &[f32],
    (sw, sh): (usize, usize),
    (dw, dh): (usize, usize),
    step: f32,
    [from, to]: [f32; 2],
    across: bool,
) -> Vec<f32> {
    let mut out = vec![0.0f32; dw * dh * 4];
    let len = (if across { sw } else { sh }) as i32;
    for y in 0..dh {
        for x in 0..dw {
            let j = if across { x } else { y };
            let c = (j as f32 - to + 0.5) * step - 0.5 + from;
            let lo = (c - step).floor() as i32 + 1;
            let hi = (c + step).ceil() as i32 - 1;
            let (mut acc, mut ws) = ([0.0f32; 4], 0.0f32);
            for i in lo..=hi {
                let wt = 1.0 - (i as f32 - c).abs() / step;
                if wt > 0.0 {
                    let k = i.clamp(0, len - 1) as usize;
                    let s = if across {
                        (y * sw + k) * 4
                    } else {
                        (k * sw + x) * 4
                    };
                    for ch in 0..4 {
                        acc[ch] += wt * src[s + ch];
                    }
                    ws += wt;
                }
            }
            let d = (y * dw + x) * 4;
            for ch in 0..4 {
                out[d + ch] = acc[ch] / ws;
            }
        }
    }
    out
}

/// The round exponential on one grid, edges repeated like the gaussian's.
fn glow_exp_conv(src: &[f32], w: usize, h: usize, o: &GlowOctave) -> Vec<f32> {
    // The weights don't depend on the pixel, so they are worked out once, in
    // the order the WGSL loop adds them up.
    let mut taps = Vec::new();
    let mut ws = 0.0f32;
    for dy in -o.taps..=o.taps {
        for dx in -o.taps..=o.taps {
            let r = ((dx * dx + dy * dy) as f32).sqrt();
            let q = r / o.reach;
            if q < 1.0 {
                let s = (q * 3.0 - 2.0).clamp(0.0, 1.0);
                let wt = (-r / o.lambda).exp() * (1.0 - s * s * (3.0 - 2.0 * s));
                taps.push((dx, dy, wt));
                ws += wt;
            }
        }
    }
    let mut out = vec![0.0f32; src.len()];
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let mut acc = [0.0f32; 4];
            for &(dx, dy, wt) in &taps {
                let sx = (x + dx).clamp(0, w as i32 - 1) as usize;
                let sy = (y + dy).clamp(0, h as i32 - 1) as usize;
                let s = (sy * w + sx) * 4;
                for ch in 0..4 {
                    acc[ch] += wt * src[s + ch];
                }
            }
            let d = (y as usize * w + x as usize) * 4;
            for ch in 0..4 {
                out[d + ch] = acc[ch] / ws * o.weight;
            }
        }
    }
    out
}

/// The Catmull-Rom weight at `t` texels. Sharper than bilinear, so the grid
/// doesn't soften the exponential's shape on the way back up.
pub(super) fn catmull_rom(t: f32) -> f32 {
    let a = t.abs();
    if a < 1.0 {
        (1.5 * a - 2.5) * a * a + 1.0
    } else if a < 2.0 {
        ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0
    } else {
        0.0
    }
}

/// Scales one grid back up to full size and adds its share onto the halo.
/// Catmull-Rom can dip below zero next to a sharp change, and a halo never
/// takes light away, so that is clipped.
pub(super) fn glow_up_add(
    halo: &mut [f32],
    (w, h): (usize, usize),
    src: &[f32],
    (cw, ch): (usize, usize),
    step: f32,
    [from, to]: [f32; 2],
    filter: fn(f32) -> f32,
) {
    for y in 0..h {
        let v = (y as f32 - to + 0.5) / step - 0.5 + from;
        let jy = v.floor();
        let fy = v - jy;
        for x in 0..w {
            let u = (x as f32 - to + 0.5) / step - 0.5 + from;
            let jx = u.floor();
            let fx = u - jx;
            let mut acc = [0.0f32; 4];
            for ky in 0..4i32 {
                let wy = filter(fy - (ky - 1) as f32);
                for kx in 0..4i32 {
                    let wx = filter(fx - (kx - 1) as f32);
                    let sx = (jx as i32 + kx - 1).clamp(0, cw as i32 - 1) as usize;
                    let sy = (jy as i32 + ky - 1).clamp(0, ch as i32 - 1) as usize;
                    let s = (sy * cw + sx) * 4;
                    for c in 0..4 {
                        acc[c] += (wx * wy) * src[s + c];
                    }
                }
            }
            let d = (y * w + x) * 4;
            for c in 0..4 {
                halo[d + c] += acc[c].max(0.0);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_glow_keeps_its_look_and_a_new_one_keeps_each_colour() {
        use crate::fx::builtins::{backfill_builtin_params, instantiate};
        use crate::model::EffectValue;
        let fresh = instantiate("glow").expect("glow");
        assert_eq!(fresh.param("threshold_on"), Some(&EffectValue::Choice(0)));
        let mut saved = fresh;
        let grown = ["threshold_on", "falloff", "core", "rolloff"];
        saved.params.retain(|p| !grown.contains(&p.id.as_str()));
        backfill_builtin_params(std::slice::from_mut(&mut saved));
        assert_eq!(saved.param("threshold_on"), Some(&EffectValue::Choice(1)));
        for id in ["falloff", "core", "rolloff"] {
            let Some(EffectValue::Float(row)) = saved.param(id) else {
                panic!("{id} is missing");
            };
            assert_eq!(row.value_at(0.0), 0.0, "{id}");
        }

        let orange = [1.0f32, 0.3, 0.02, 1.0];
        assert_eq!(glow_seed(&orange, true, 0.8, 0.25, &[]), orange);
        assert_eq!(glow_seed(&orange, false, 0.8, 0.0, &[])[1], 0.0);
        let dim = [0.5f32, 0.3, 0.02, 1.0];
        assert_eq!(glow_seed(&dim, true, 0.8, 0.25, &[]), [0.0; 4]);

        for (falloff, core) in [(0.0, 0.5), (1.0, 1.0), (3.0, 0.2)] {
            let rings = glow_spread(24.0, falloff, core, 1920, 1080);
            let light: f32 = rings.iter().map(|o| o.weight).sum();
            assert!((light - 1.0).abs() < 1e-5, "{falloff} {core}: {light}");
        }
    }

    #[test]
    fn a_wide_glow_repeats_the_frames_own_edge_at_every_radius() {
        let (w, h) = (320u32, 2u32);
        let lit = |x: i32| if x >= 317 { 1.0f32 } else { 0.0 };
        let seed: Vec<f32> = (0..w * h).flat_map(|i| [lit((i % w) as i32); 4]).collect();
        for radius in [24.0f32, 40.0, 60.0, 80.0, 100.0, 129.6, 160.0] {
            let sigma = radius * 0.5;
            let reach = (6.0 * sigma) as i32;
            let (mut want, mut total) = (0.0f32, 0.0f32);
            for d in -reach..=reach {
                let weight = (-0.5 * (d as f32 / sigma).powi(2)).exp();
                want += weight * lit((w as i32 - 1 + d).clamp(0, w as i32 - 1));
                total += weight;
            }
            let plan = glow_gaussian_plan(radius, w, h);
            let halo = glow_gaussian(&seed, w, h, &plan);
            let got = halo[(w as usize - 1) * 4];
            assert!(
                (got - want / total).abs() < 2e-3,
                "{radius}: {got} for {}",
                want / total
            );
        }
    }
}

use super::bake::{ghost_fresnel_number, ghost_mask, FlareBaked};
use super::barrel::{barrel_grid, frame_walls, BARREL};
use super::coating::fstop_scale;
use super::deposit::{ray_axes, splat_ray, Corner, DepositLevels};
use super::grid::{
    detail_base, detail_lambda, effective_roundness, flare_pad_dims, frame_grid_needs, pair_grid,
    plan_frame_grids,
};
use super::params::{
    flare_blend, focus_shift_mm, quality_ladder, source_jitter, starburst_stamp_grid,
    starburst_stamp_offset, FlareLight, LensFlareParams, STARBURST_FIELDS, STARBURST_RES,
};
use super::spectral::{screen_transform, spectral_bands};
use super::trace::{light_direction, starburst_field, trace_splat_spectral};
use crate::fx::optics::sensor::{dust as sensor_dust, dust_at};

/// Render the ghost train alone into an RGB flare buffer (`w × h × 3`),
/// mirroring the GPU chain: a REGULAR grid of rays over the pupil
/// square is traced through each ranked pair per wavelength (the same
/// optics), and each live grid cell draws as two triangles whose density is
/// the energy-conservation ratio `launch cell area ÷ landed area` — smooth
/// noise-free ghosts, with sub-pixel fold quads inflated so caustic flux
/// survives. The iris mask (blades, roundness, softness) weights each
/// corner, which is what shapes the ghosts. Used by tests and small enough
/// to read as the spec of the GPU path.
pub fn cpu_flare(
    p: &LensFlareParams,
    baked: &FlareBaked,
    w: u32,
    h: u32,
    lights: &[FlareLight],
) -> Vec<f32> {
    // The rendered raster is the PADDED buffer: larger than the
    // base `w × h` when Squeeze/Scale under 1 will sample past it, with the
    // optics centred in it. The screen transform and the light direction's
    // aspect stay derived from the base dims — padding adds border, it
    // never rescales the image.
    let (rw, rh) = flare_pad_dims(w, h, p.anamorphic, p.scale);
    let mut out = vec![0.0_f32; (rw * rh * 3) as usize];
    if w == 0 || h == 0 || p.ghost_intensity <= 0.0 {
        return out;
    }
    let mut deposit = DepositLevels::new(rw, rh);
    let (tier_base, tier_lambda, _) = quality_ladder(p.quality);
    // The Detail dial scales the tier's base AND its wavelength count
    // before the per-pair budget; both the CPU reference and the
    // GPU dispatch derive the same numbers, so the oracle holds at any
    // setting.
    let base_side = detail_base(tier_base, p.detail);
    let lambda_count = detail_lambda(tier_lambda, p.detail);
    let bands = spectral_bands(lambda_count, p.dispersion);
    let round = super::grid::round_to(baked.native_fstop, p.extras.round_stops);
    let roundness = effective_roundness(p.roundness, p.fstop, round);
    let rot = p.aperture_rotation_deg.to_radians();
    let stop_scale = fstop_scale(baked.native_fstop, p.fstop);
    let sensor_shift = focus_shift_mm(p.focus_m, baked.focal_mm);
    let aspect = h as f32 / w.max(1) as f32;
    let st = screen_transform(w, p.extras.sensor_w_mm);
    let gain = p.ghost_intensity * baked.energy_gain;
    let pair_count = baked.pairs.len().min(p.max_ghosts as usize);
    // Manual mode's frame-time grid probe: the bake spreads are a
    // floor, and a pair folded tight by this frame's light earns more grid
    // under the frame's bounded ray headroom. Matte lights exist GPU-side
    // only, so Matte mode keeps the bake grids on both twins and parity
    // holds.
    let frame_grids: Vec<u32> = if p.source != 1 {
        lights
            .first()
            .map(|l| {
                let needs = frame_grid_needs(
                    baked,
                    pair_count,
                    light_direction(l.pos, aspect, baked.focal_mm, p.extras.sensor_w_mm),
                    p.coating,
                    stop_scale,
                    sensor_shift,
                    p.extras.sensor_w_mm,
                );
                plan_frame_grids(base_side, &baked.spreads, &needs)
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let walls = frame_walls(baked, p, lights, w, h);
    let front_mm = baked.surfaces.first().map_or(0.0, |s| s.semi_ap_mm);
    let ratio = front_mm / (baked.pupil_mm * stop_scale);
    let wall_gain = p.extras.barrel * ratio * ratio;

    // Per-corner trace results for one (pair, band): landing px, geometric
    // weight (housing feather × iris mask) and band-integrated rgb;
    // None = dead. Sized for the widest grid in play.
    let mut corners: Vec<Option<Corner>> = Vec::new();
    // The pair's iris mask per pupil corner — wavelength-independent, so it
    // is computed once a pair and read by every wavelength.
    let mut masks: Vec<f32> = Vec::new();
    for light in lights {
        if light.rgb[0] <= 0.0 && light.rgb[1] <= 0.0 && light.rgb[2] <= 0.0 {
            continue;
        }
        for (pi, pair) in baked
            .pairs
            .iter()
            .take(pair_count)
            .chain(&walls)
            .enumerate()
        {
            let is_barrel = pair[1] == BARREL;
            // The pair's own grid, by its measured image spread,
            // raised — never lowered — by this frame's budgeted probe.
            let rung = pair_grid(base_side, baked.spreads.get(pi).copied().unwrap_or(1.0));
            let side = if is_barrel {
                barrel_grid(base_side)
            } else {
                frame_grids.get(pi).copied().unwrap_or(rung)
            }
            .max(2) as usize;
            let unit = |i: usize| (i as f32 / (side - 1) as f32) * 2.0 - 1.0;
            let cell_mm = 2.0 * baked.pupil_mm * stop_scale / (side - 1) as f32;
            let cell_area_px = cell_mm * cell_mm * st * st;
            corners.clear();
            corners.resize(side * side, None);
            // The iris mask per pupil corner, computed ONCE for the pair. It
            // does not depend on the wavelength — it is the shape of the hole
            // the light comes through — but it used to be recomputed inside
            // the wavelength loop, so every corner paid for an `atan2` and a
            // `cos` three to thirty-two times over depending on the Quality
            // tier. Same numbers, computed once.
            //
            // The shape is not quite the analytic polygon either: the ghost's
            // own edge diffraction rings the rim. Its Fresnel number is worked
            // out here rather than baked because it moves with the working
            // stop — a stopped-down iris makes both a smaller ghost and a
            // coarser fringe.
            let fresnel = ghost_fresnel_number(
                baked.spreads.get(pi).copied().unwrap_or(1.0) * stop_scale,
                p.fstop,
                p.extras.sensor_w_mm,
            );
            // The ray grid's own step, which is what decides whether fringes
            // this fine can be drawn at all rather than aliased.
            let grid_step = 2.0 / (side - 1) as f32;
            masks.clear();
            masks.resize(side * side, 0.0);
            for j in 0..side {
                for i in 0..side {
                    let (u, v) = (unit(i), unit(j));
                    masks[j * side + i] = if is_barrel {
                        wall_gain
                    } else if baked.pupil.is_empty() {
                        ghost_mask(
                            u,
                            v,
                            p.blades,
                            rot,
                            roundness,
                            p.aperture_softness,
                            fresnel,
                            grid_step,
                        )
                    } else {
                        super::iris::pupil_at(&baked.pupil, u, v)
                    };
                }
            }
            for (bi, band) in bands.iter().enumerate() {
                // The corner traces in parallel — this is where the bake's
                // time actually went (the auto-exposure thumbnail traces
                // tens of thousands of rays through the whole prescription,
                // one core at a time). Each corner is independent and the
                // results land at their own indices, so the splat below
                // reads exactly the numbers the serial loop produced, in
                // exactly the order it read them — the output is
                // bit-identical, only sooner (docs/14 determinism).
                use rayon::prelude::*;
                corners
                    .par_iter_mut()
                    .enumerate()
                    .for_each(|(idx, corner)| {
                        let (j, i) = (idx / side, idx % side);
                        let (u, v) = (unit(i), unit(j));
                        // …unless it is so far outside the iris that no
                        // cell touching it can hold ANY lit corner: the
                        // mask is zero beyond radius 1, so corners past
                        // one cell-diagonal beyond that never share a cell
                        // with light, and tracing them would spend a fifth
                        // of the frame's rays on the pupil square's dark
                        // corners for bit-identical output.
                        let spacing = 2.0 / (side - 1) as f32;
                        if u * u + v * v > (1.0 + 1.5 * spacing).powi(2) {
                            *corner = None;
                            return;
                        }
                        // A masked-out corner still TRACES: its
                        // weight is zero but its geometry is real, so the
                        // cell it belongs to draws and the iris edge fades
                        // INSIDE the cell. Killing the ray instead killed
                        // the whole cell, and every iris-shaped ghost edge
                        // was quantised to the pupil grid.
                        let mask = masks[idx];
                        let reach = if is_barrel {
                            front_mm
                        } else {
                            baked.pupil_mm * stop_scale
                        };
                        let origin = [u * reach, v * reach, baked.start_z_mm];
                        // **Each ray integrates the source itself**.
                        // The ray takes its light from its own point of the
                        // source's ±extent rectangle, so the source integral
                        // is absorbed into the pupil quadrature rather than
                        // replicating the whole pipeline per sample. A point
                        // source offsets by zero and this is a no-op.
                        let jit = source_jitter(i, j, bi, light.extent);
                        let dir = light_direction(
                            [light.pos[0] + jit[0], light.pos[1] + jit[1]],
                            aspect,
                            baked.focal_mm,
                            p.extras.sensor_w_mm,
                        );
                        *corner = trace_splat_spectral(
                            baked,
                            *pair,
                            band,
                            origin,
                            dir,
                            p.coating,
                            stop_scale,
                            sensor_shift,
                        )
                        .map(|(pos, wt, rgb)| {
                            (
                                [pos[0] * st + rw as f32 / 2.0, rh as f32 / 2.0 - pos[1] * st],
                                wt * mask,
                                rgb,
                            )
                        });
                    });
                // Per-ray splatting. Each traced ray deposits its
                // pupil cell's flux over its own local footprint — the image
                // of the launch cell under this ghost's map, read off the
                // neighbouring rays as a 2×2 Jacobian. Rays are never
                // connected across a fold the way the old quads were, so a
                // caustic is just splats piling up (the correct integral) and
                // the whole sliver/inflate/pull-in rescue machinery has
                // nothing left to rescue.
                for j in 0..side {
                    for i in 0..side {
                        let Some((pos, wgt, rgb)) = corners[j * side + i] else {
                            continue;
                        };
                        if wgt <= 0.0 {
                            continue;
                        }
                        let (a1, a2) = ray_axes(&corners, side, i, j);
                        let flux = wgt * gain * cell_area_px;
                        splat_ray(
                            &mut deposit,
                            pos,
                            a1,
                            a2,
                            [
                                flux * rgb[0] * light.rgb[0],
                                flux * rgb[1] * light.rgb[1],
                                flux * rgb[2] * light.rgb[2],
                            ],
                            cell_area_px,
                        );
                    }
                }
            }
        }
    }
    deposit.resolve(&mut out);
    // The radius is a distance the padding does not change, applied
    // over the padded raster; the flare buffer's own divisor is what it is
    // measured in.
    blur_flare(
        &mut out,
        rw,
        rh,
        ghost_blur_radius(p.ghost_softness, quality_ladder(p.quality).2),
        3,
    );
    out
}

/// Separable box blur over an RGB buffer, `passes` times (3 passes
/// approximate a Gaussian) — the ghost blur, shared by the
/// CPU reference and mirrored by the WGSL blur kernel. `radius_px` 0 is a
/// no-op.
pub(crate) fn blur_flare(buf: &mut [f32], w: u32, h: u32, radius_px: u32, passes: u32) {
    if radius_px == 0 || w == 0 || h == 0 {
        return;
    }
    let (w, h, r) = (w as usize, h as usize, radius_px as usize);
    let norm = 1.0 / (2 * r + 1) as f32;
    let mut tmp = vec![0.0_f32; buf.len()];
    for _ in 0..passes.max(1) {
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for dx in -(r as i64)..=(r as i64) {
                    let sx = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
                    let i = (y * w + sx) * 3;
                    acc[0] += buf[i];
                    acc[1] += buf[i + 1];
                    acc[2] += buf[i + 2];
                }
                let o = (y * w + x) * 3;
                tmp[o] = acc[0] * norm;
                tmp[o + 1] = acc[1] * norm;
                tmp[o + 2] = acc[2] * norm;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0_f32; 3];
                for dy in -(r as i64)..=(r as i64) {
                    let sy = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
                    let i = (sy * w + x) * 3;
                    acc[0] += tmp[i];
                    acc[1] += tmp[i + 1];
                    acc[2] += tmp[i + 2];
                }
                let o = (y * w + x) * 3;
                buf[o] = acc[0] * norm;
                buf[o + 1] = acc[1] * norm;
                buf[o + 2] = acc[2] * norm;
            }
        }
    }
}

/// The Ghost-softness blur radius, whole pixels of the flare buffer.
///
/// The dial is px@comp — a blur radius is a distance, so it is
/// pixels — and by the time it is here it is already raster pixels, the preview
/// factor included. `flare_div` is the flare buffer's own divisor (2 on Draft,
/// else 1): the buffer is that much smaller than the raster, so the radius over
/// it is that much smaller too, and Draft softens by the same distance as the
/// tier above it rather than twice as much.
///
/// Capped at [`MAX_BLUR_RADIUS_PX`]: the box blur is a naive
/// `2r+1`-tap loop run six times, so an uncapped radius of a couple of hundred
/// pixels submits ~1000 taps per pixel — firmly in GPU-timeout territory. Three
/// passes of an 80 px box already read as a heavy defocus, so the cap
/// costs nothing anyone can see.
pub fn ghost_blur_radius(softness_px: f32, flare_div: u32) -> u32 {
    let r = softness_px.max(0.0) / flare_div.max(1) as f32;
    (r.round() as u32).min(MAX_BLUR_RADIUS_PX)
}

pub const MAX_BLUR_RADIUS_PX: u32 = 80;

pub const SENSOR_DUST_SEED: u32 = 0;

pub const GLARE_CORE_RAD: f32 = 0.02;
pub const RING_ZERO: f32 = 3.831_706;
pub const RING_REACH: f32 = 10.0;
pub const RING_LAMBDA: [f32; 3] = [1.109, 1.0, 0.845];
pub const BLOOM_BAND: f32 = 0.1;

pub fn airy(x: f32) -> f32 {
    let a = x.abs();
    let j = if a <= 3.0 {
        let y = (a / 3.0) * (a / 3.0);
        2.0 * (0.5
            + y * (-0.562_499_8
                + y * (0.210_935_73
                    + y * (-0.039_542_89
                        + y * (0.004_433_19 + y * (-0.000_317_61 + y * 0.000_011_09))))))
    } else {
        let y = 3.0 / a;
        let f = 0.797_884_6
            + y * (0.000_001_56
                + y * (0.016_596_67
                    + y * (0.000_171_05
                        + y * (-0.002_495_11 + y * (0.001_136_53 - y * 0.000_200_33)))));
        let t = a - 2.356_194_5
            + y * (0.124_996_12
                + y * (0.000_056_5
                    + y * (-0.006_378_79
                        + y * (0.000_743_48 + y * (0.000_798_24 - y * 0.000_291_66)))));
        2.0 * f * t.cos() / (a * a.sqrt())
    };
    j * j
}

struct Veil {
    glare: f32,
    rings: f32,
    ring_rad: f32,
    bloom: f32,
    barrel: [f32; 3],
    edges: u32,
    focal_px: f32,
    squeeze: f32,
    fscale: f32,
    w: f32,
    h: f32,
}

impl Veil {
    fn at(&self, px: f32, py: f32, l: &FlareLight) -> [f32; 3] {
        let (lx, ly) = (l.pos[0] * self.w, l.pos[1] * self.h);
        let rx = (px - lx) / self.squeeze;
        let ry = py - ly;
        let theta = (rx * rx + ry * ry).sqrt() / self.fscale / self.focal_px;
        let g = GLARE_CORE_RAD / (theta + GLARE_CORE_RAD);
        let mut base = self.glare * g * g;
        if self.bloom > 0.0 {
            let s = BLOOM_BAND * self.w.min(self.h);
            let mut b = 0.0;
            for e in 0..4u32 {
                if self.edges & (1 << e) == 0 {
                    continue;
                }
                let (out, inward, along) = match e {
                    0 => (-lx, px, py - ly),
                    1 => (lx - self.w, self.w - px, py - ly),
                    2 => (-ly, py, px - lx),
                    _ => (ly - self.h, self.h - py, px - lx),
                };
                let (o, t) = (out / s, along / (2.0 * s));
                b += (-(o * o) - t * t - inward.max(0.0) / (0.5 * s)).exp();
            }
            base += self.bloom * b;
        }
        let mut v = [base; 3];
        if self.barrel.iter().any(|&b| b > 0.0) {
            let b = super::barrel::barrel_at(px, py, lx, ly, self.w, self.h, self.squeeze);
            for ((o, k), b) in v.iter_mut().zip(self.barrel).zip(b) {
                *o += k * b;
            }
        }
        if self.rings > 0.0 && theta < RING_REACH * self.ring_rad {
            for (c, out) in v.iter_mut().enumerate() {
                let k = RING_ZERO * theta / (self.ring_rad * RING_LAMBDA[c]);
                let a = airy(k * 0.9) + airy(k) + airy(k * 1.1);
                *out += self.rings * a / 3.0;
            }
        }
        [v[0] * l.rgb[0], v[1] * l.rgb[1], v[2] * l.rgb[2]]
    }
}

/// The combine stage, mirrored by the WGSL combine kernel: `out = orig +
/// intensity · (flare(scaled · squeezed) + starbursts)`, alpha saturating
/// toward 1, Mix lerping against the untouched input. The Scale parameter
/// scales the WHOLE flare about the optical centre — the ghost buffer is
/// sampled through it, and each light's starburst sprite grows by it while
/// staying anchored on its light. `flare` is the ghost buffer at `fw × fh`
/// (Draft renders it at half size; sampling is resolution-relative so both
/// agree). Operates on the premultiplied working buffer in place.
/// One starburst deposit in [`cpu_combine`]: where the sprite is
/// centred (raster fraction), the colour it carries — the light's, times its
/// share of the stamp grid — and the field terms for that position.
struct SbStamp {
    pos: [f32; 2],
    rgb: [f32; 3],
    ca: f32,
    sa: f32,
    s0: usize,
    s1: usize,
    ts: f32,
}

#[allow(clippy::too_many_arguments)]
pub fn cpu_combine(
    rgba: &mut [f32],
    w: u32,
    h: u32,
    p: &LensFlareParams,
    baked: &FlareBaked,
    flare: &[f32],
    fw: u32,
    fh: u32,
    lights: &[FlareLight],
) {
    if p.intensity <= 0.0 || p.mix <= 0.0 {
        return;
    }
    let squeeze = p.anamorphic.clamp(0.25, 4.0);
    let fscale = p.scale.clamp(0.05, 20.0);
    let sb_res = STARBURST_RES as usize;
    let sb_half = 0.6 * fscale * w.min(h) as f32;
    let aspect = h as f32 / w.max(1) as f32;
    // A bake always carries every slice; a hand-built one need not, and the
    // sampler below indexes by slice. No slices, no starburst — the same
    // labelled no-op an intensity of zero gives.
    let sb_ready = baked.starburst.len() >= STARBURST_FIELDS * sb_res * sb_res * 3;
    // The frame's starburst stamps: one per light for a point, a 3×3
    // grid across the source for an area light — the shift-invariant
    // convolution of the sprite with the source, in quadrature form (see
    // [`starburst_stamp_grid`]). Each stamp's cat's-eye slice pair and sprite
    // rotation belong to the STAMP, not to the light: a smeared
    // starburst near the frame edge leans a little differently at each end of
    // itself, which is the physical picture. All of it is a property of where
    // the stamp is rather than of the pixel, so it is worked out once here
    // where the shader must redo it per pixel.
    let mut stamps: Vec<SbStamp> = Vec::new();
    for l in lights {
        if l.rgb[0] <= 0.0 && l.rgb[1] <= 0.0 && l.rgb[2] <= 0.0 {
            continue;
        }
        let (nx, ny) = starburst_stamp_grid(l.extent);
        let share = 1.0 / (nx * ny) as f32;
        for iy in 0..ny {
            for ix in 0..nx {
                let pos = [
                    l.pos[0] + starburst_stamp_offset(ix, nx) * l.extent[0],
                    l.pos[1] + starburst_stamp_offset(iy, ny) * l.extent[1],
                ];
                let (fld, az) = starburst_field(pos, aspect);
                let s = fld * (STARBURST_FIELDS - 1) as f32;
                let s0 = (s.floor() as usize).min(STARBURST_FIELDS - 1);
                stamps.push(SbStamp {
                    pos,
                    rgb: [l.rgb[0] * share, l.rgb[1] * share, l.rgb[2] * share],
                    ca: az.cos(),
                    sa: az.sin(),
                    s0,
                    s1: (s0 + 1).min(STARBURST_FIELDS - 1),
                    ts: s - s0 as f32,
                });
            }
        }
    }
    // The flare buffer arrives PADDED: `cpu_flare` renders it at
    // `flare_pad_dims`, geometry centred, so the resolution-relative tap
    // only shifts by the border. Unpadded, the constant is zero and the
    // maths is unchanged.
    let (rw, rh) = flare_pad_dims(fw, fh, p.anamorphic, p.scale);
    let ex = &p.extras;
    let drawn_barrel = super::barrel::drawn_amount(ex);
    let veil = Veil {
        glare: ex.glare,
        rings: ex.rings,
        ring_rad: ex.ring_size_deg.to_radians(),
        bloom: ex.edge_bloom,
        barrel: super::barrel::barrel_rgb(drawn_barrel, p.coating),
        edges: ex.edge_mask(),
        focal_px: baked.focal_mm * screen_transform(w, ex.sensor_w_mm),
        squeeze,
        fscale,
        w: w as f32,
        h: h as f32,
    };
    let veil_on = (ex.glare > 0.0 || ex.rings > 0.0 || ex.edge_bloom > 0.0 || drawn_barrel > 0.0)
        && veil.focal_px > 0.0;
    let (dust, dust_depth) = sensor_dust(
        SENSOR_DUST_SEED,
        ex.sensor_dust * ex.dust_strength,
        p.fstop,
        w,
        h,
    );
    let sample_flare = |x: f32, y: f32| -> [f32; 3] {
        // Resolution-relative bilinear tap of the flare buffer. OUTSIDE it
        // there is no flare: a squeeze or scale below 1 asks for
        // coordinates past the buffer, and clamp-addressing repeated the
        // edge row outward — the owner's "dreadful" anamorphic smear. Half
        // a texel of grace keeps the true border texels filtered.
        let u = (x / w as f32) * fw as f32 - 0.5 + (rw - fw) as f32 / 2.0;
        let v = (y / h as f32) * fh as f32 - 0.5 + (rh - fh) as f32 / 2.0;
        if u < -0.5 || v < -0.5 || u > rw as f32 - 0.5 || v > rh as f32 - 0.5 {
            return [0.0; 3];
        }
        let x0 = u.floor().max(0.0) as usize;
        let y0 = v.floor().max(0.0) as usize;
        let x1 = (x0 + 1).min(rw as usize - 1);
        let y1 = (y0 + 1).min(rh as usize - 1);
        let x0 = x0.min(rw as usize - 1);
        let y0 = y0.min(rh as usize - 1);
        let (tx, ty) = (
            (u - u.floor()).clamp(0.0, 1.0),
            (v - v.floor()).clamp(0.0, 1.0),
        );
        let mut rgb = [0.0_f32; 3];
        for (c, out_c) in rgb.iter_mut().enumerate() {
            let a = flare[(y0 * rw as usize + x0) * 3 + c] * (1.0 - tx)
                + flare[(y0 * rw as usize + x1) * 3 + c] * tx;
            let b = flare[(y1 * rw as usize + x0) * 3 + c] * (1.0 - tx)
                + flare[(y1 * rw as usize + x1) * 3 + c] * tx;
            *out_c = a * (1.0 - ty) + b * ty;
        }
        rgb
    };
    for y in 0..h {
        for x in 0..w {
            // Whole-flare scale plus the anamorphic squeeze (x only), both
            // about the frame centre.
            let cx = w as f32 / 2.0;
            let cyc = h as f32 / 2.0;
            let sx = cx + (x as f32 + 0.5 - cx) / (squeeze * fscale);
            let sy = cyc + (y as f32 + 0.5 - cyc) / fscale;
            let f = sample_flare(sx, sy);
            // One starburst sprite per stamp, anchored on the stamp, sized by
            // Scale, stretched by the squeeze, tinted by its share of the
            // light. A point source has exactly one stamp at its own position
            // carrying its whole colour, so it lands where it always did.
            let mut sb = [0.0_f32; 3];
            if p.starburst_intensity > 0.0 && sb_half > 0.0 && sb_ready {
                for stamp in &stamps {
                    let light_px = [stamp.pos[0] * w as f32, stamp.pos[1] * h as f32];
                    let rel_x = x as f32 + 0.5 - light_px[0];
                    let rel_y = y as f32 + 0.5 - light_px[1];
                    // The cat's-eye: the sprite is turned so the
                    // baked +x lean points along the stamp's own radial
                    // direction, and read from the two field slices
                    // bracketing the stamp's field fraction. On-axis the
                    // fraction is 0 and the azimuth arbitrary — but slice 0
                    // is very nearly round, so turning it changes nothing
                    // and the picture stays continuous through the centre.
                    let (ca, sa, s0, s1, ts) = (stamp.ca, stamp.sa, stamp.s0, stamp.s1, stamp.ts);
                    let taken_x = rel_x / squeeze;
                    let rot_x = taken_x * ca + rel_y * sa;
                    let rot_y = -taken_x * sa + rel_y * ca;
                    let u = rot_x / sb_half * 0.5 + 0.5;
                    let v = rot_y / sb_half * 0.5 + 0.5;
                    if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                        continue;
                    }
                    let fx = u * (sb_res - 1) as f32;
                    let fy = v * (sb_res - 1) as f32;
                    let x0 = fx.floor() as usize;
                    let y0 = fy.floor() as usize;
                    let x1 = (x0 + 1).min(sb_res - 1);
                    let y1 = (y0 + 1).min(sb_res - 1);
                    let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
                    // Slice-major, so a slice is one contiguous sprite: the
                    // bilinear taps can never bleed into its neighbour.
                    let tap = |slice: usize, c: usize| -> f32 {
                        let base = slice * sb_res * sb_res * 3;
                        let a = baked.starburst[base + (y0 * sb_res + x0) * 3 + c] * (1.0 - tx)
                            + baked.starburst[base + (y0 * sb_res + x1) * 3 + c] * tx;
                        let b = baked.starburst[base + (y1 * sb_res + x0) * 3 + c] * (1.0 - tx)
                            + baked.starburst[base + (y1 * sb_res + x1) * 3 + c] * tx;
                        a * (1.0 - ty) + b * ty
                    };
                    for (c, out_c) in sb.iter_mut().enumerate() {
                        let val = tap(s0, c) * (1.0 - ts) + tap(s1, c) * ts;
                        *out_c += val * p.starburst_intensity * stamp.rgb[c];
                    }
                }
            }
            let mut vl = [0.0_f32; 3];
            if veil_on {
                for l in lights {
                    if l.rgb[0] <= 0.0 && l.rgb[1] <= 0.0 && l.rgb[2] <= 0.0 {
                        continue;
                    }
                    let v = veil.at(x as f32 + 0.5, y as f32 + 0.5, l);
                    vl = [vl[0] + v[0], vl[1] + v[1], vl[2] + v[2]];
                }
            }
            let d = dust_at(&dust, &dust_depth, x, y);
            let tint = ex.ghost_tint.map(|c| c * d);
            let add = [
                (f[0] * tint[0] + sb[0] + vl[0]) * p.intensity,
                (f[1] * tint[1] + sb[1] + vl[1]) * p.intensity,
                (f[2] * tint[2] + sb[2] + vl[2]) * p.intensity,
            ];
            let i = ((y * w + x) * 4) as usize;
            let o = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
            let luma = crate::fx::cpu::LUMA[0] * add[0]
                + crate::fx::cpu::LUMA[1] * add[1]
                + crate::fx::cpu::LUMA[2] * add[2];
            // The flare element: the light this frame drew, with the
            // coverage that light implies as its alpha — a premultiplied
            // black-backed overlay. Blend it with the layer, then saturate
            // alpha at 1. Add reduces to `o + add` with alpha `min(o.a +
            // luma, 1)`, which is exactly what the effect did before the
            // menu existed. Only reached while live: the Intensity-0/Mix-0
            // early return above keeps the passthroughs bit-exact.
            let e = [add[0], add[1], add[2], luma];
            let mut flared = flare_blend(p.blend, o, e);
            flared[3] = flared[3].min(1.0);
            rgba[i] = o[0] * (1.0 - p.mix) + flared[0] * p.mix;
            rgba[i + 1] = o[1] * (1.0 - p.mix) + flared[1] * p.mix;
            rgba[i + 2] = o[2] * (1.0 - p.mix) + flared[2] * p.mix;
            rgba[i + 3] = o[3] * (1.0 - p.mix) + flared[3] * p.mix;
        }
    }
}

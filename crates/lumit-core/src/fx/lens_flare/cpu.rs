use super::bake::{ghost_fresnel_number, ghost_mask, FlareBaked};
use super::barrel::{barrel_grid, frame_walls, BARREL, BARREL_CELLS};
use super::coating::fstop_scale;
use super::deposit::{band_drift, ray_axes, rim_steps, splat_ray, Corner, DepositLevels, Rim};
use super::glow::{Glow, Star, Veil};
use super::grid::{detail_base, detail_lambda, effective_roundness, flare_pad_dims};
use super::params::{flare_blend, focus_shift_mm, quality_ladder, FlareLight, LensFlareParams};
use super::shape::ShapedLight;
use super::spectral::{screen_transform, spectral_bands};
use super::trace::{
    light_direction, pupil_mask, pupil_room, trace_leans, trace_soft, trace_splat, Lean,
    HOUSING_FADE,
};
use super::window::{ghost_grid, ghost_window, slide, soft_window, target_px, Probe, PupilWindow};
use crate::fx::optics::sensor::{dust as sensor_dust, dust_at};

/// What a soft light adds to a ray, in every band alike: how its cell's spread
/// lands, px, and how the housing closes across it.
#[derive(Clone, Copy, Debug, Default)]
struct Soft {
    smear: [[f32; 2]; 2],
    closing: [f32; 2],
}

/// How far inside the iris a ray sits and how that moves across its cell's
/// light, in the housing's own units so the tighter of the two can be kept.
#[derive(Clone, Copy, Debug)]
struct Iris {
    room: f32,
    closing: [f32; 2],
}

impl Default for Iris {
    fn default() -> Self {
        Self {
            room: 1e6,
            closing: [0.0; 2],
        }
    }
}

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
    lights: &[impl Clone + Into<ShapedLight>],
) -> Vec<f32> {
    let shaped: Vec<ShapedLight> = lights.iter().cloned().map(Into::into).collect();
    let lights: Vec<FlareLight> = shaped.iter().map(|s| s.light).collect();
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
    let pupil_mm = baked.pupil_mm * stop_scale;
    let to_px = |pos: [f32; 2]| [pos[0] * st + rw as f32 / 2.0, rh as f32 / 2.0 - pos[1] * st];
    let walls = frame_walls(baked, p, &lights, w, h);
    let front_mm = baked.surfaces.first().map_or(0.0, |s| s.semi_ap_mm);
    let ratio = front_mm / pupil_mm;
    let wall_gain = p.extras.barrel * ratio * ratio;

    // Per-corner trace results for one (pair, band): landing px, geometric
    // weight (housing feather × iris mask) and band-integrated rgb;
    // None = dead. Every band of the pair is held at once: a splat reaches
    // across to where the next band put the same ray.
    let mut traced: Vec<Vec<Option<Corner>>> = vec![Vec::new(); bands.len()];
    // The pair's iris mask per pupil corner — wavelength-independent, so it
    // is computed once a pair and read by every wavelength.
    let mut masks: Vec<f32> = Vec::new();
    let mut insides: Vec<Vec<f32>> = vec![Vec::new(); bands.len()];
    let mut rooms: Vec<[f32; 2]> = Vec::new();
    let mut irises: Vec<Iris> = Vec::new();
    for ShapedLight { light, shape } in &shaped {
        if light.rgb[0] <= 0.0 && light.rgb[1] <= 0.0 && light.rgb[2] <= 0.0 {
            continue;
        }
        let point = shape.is_point();
        let leans_at = |pos: [f32; 2], shear: [[f32; 2]; 2]| {
            [0, 1].map(|k| {
                let mut by = [0.0; 2];
                by[k] = shape.half[k];
                let lean = Lean::of_light(pos, by, aspect, baked.focal_mm, p.extras.sensor_w_mm);
                Lean {
                    pos: Lean::of_pupil(shear[k].map(|v| v * pupil_mm)).pos,
                    ..lean
                }
            })
        };
        for (pi, pair) in baked
            .pairs
            .iter()
            .take(pair_count)
            .chain(&walls)
            .enumerate()
        {
            let is_barrel = pair[1] == BARREL;
            let window = if is_barrel {
                let mut full = PupilWindow::full(barrel_grid(base_side));
                if !point {
                    full.cells = [BARREL_CELLS; 2];
                    full.origin = [-1.0; 2];
                    full.step = [2.0 * BARREL_CELLS as f32 / full.side as f32; 2];
                }
                full
            } else {
                let traced_nm = bands.get(bands.len() / 2).map_or(550.0, |b| b.traced_nm);
                let probe = |u: [f32; 2], at: [f32; 2], shear| {
                    let at = shape.pos(at);
                    let [lx, ly] = leans_at(at, shear);
                    let (pos, _, leans, fill) = trace_leans(
                        baked,
                        *pair,
                        traced_nm,
                        [u[0] * pupil_mm, u[1] * pupil_mm, baked.start_z_mm],
                        light_direction(at, aspect, baked.focal_mm, p.extras.sensor_w_mm),
                        [lx, ly, Lean::of_pupil([pupil_mm, 0.0])],
                        p.coating,
                        stop_scale,
                        sensor_shift,
                    )?;
                    Some(Probe {
                        at: to_px(pos),
                        fill,
                        reach: leans.map(|l| l[0].hypot(l[1]) * st),
                    })
                };
                let land = |u: f32, v: f32| {
                    let (pos, weight) = trace_splat(
                        baked,
                        *pair,
                        traced_nm,
                        [u * pupil_mm, v * pupil_mm, baked.start_z_mm],
                        light_direction(light.pos, aspect, baked.focal_mm, p.extras.sensor_w_mm),
                        p.coating,
                        stop_scale,
                        sensor_shift,
                    )?;
                    (weight > 0.0).then(|| to_px(pos))
                };
                let target = target_px(base_side, w, h);
                let grid = ghost_grid(base_side);
                let found = if point {
                    ghost_window(land, (rw, rh), target, grid)
                } else {
                    soft_window(probe, (rw, rh), target, grid)
                };
                let Some(window) = found else {
                    continue;
                };
                window
            };
            let side = window.side as usize;
            let to_buffer = pupil_mm * st;
            let cell_area_px = window.step[0] * window.step[1] * to_buffer * to_buffer;
            let cells = window.cells.map(|n| n as usize);
            let rays = window.rays();
            let cap_area_px = cell_area_px * window.cap_share();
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
            let grid_step = window.spacing();
            masks.clear();
            masks.resize(side * side, 0.0);
            irises.clear();
            irises.resize(side * side, Iris::default());
            for j in 0..side {
                for i in 0..side {
                    let cell = shape.cell(cells, i / rays[0], j / rays[1]);
                    let (u, v) = window.at(i, j, cell.at);
                    let mask_at = |u: f32, v: f32| {
                        if baked.pupil.is_empty() {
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
                        }
                    };
                    masks[j * side + i] = if is_barrel {
                        wall_gain
                    } else if point {
                        mask_at(u, v)
                    } else {
                        // The cell's light crosses a stretch of the iris, so
                        // it is read either side of the middle each way: as
                        // an edge the splat carries when the iris is a shape,
                        // and as an average when it is a picture.
                        let [xx, xy, yy] = cell.blur.map(|b| b * std::f32::consts::SQRT_2);
                        let ways = [[xx, xy], [xy, yy]].map(|w| slide(window.shear, w));
                        if baked.pupil.is_empty() {
                            let room = |u: f32, v: f32| {
                                HOUSING_FADE
                                    * pupil_room(
                                        u,
                                        v,
                                        p.blades,
                                        rot,
                                        roundness,
                                        p.aperture_softness,
                                    )
                            };
                            irises[j * side + i] = Iris {
                                room: room(u, v),
                                closing: ways.map(|w| {
                                    (room(u + w[0], v + w[1]) - room(u - w[0], v - w[1]))
                                        * std::f32::consts::FRAC_1_SQRT_2
                                        * 0.5
                                }),
                            };
                            let edge =
                                pupil_mask(u, v, p.blades, rot, roundness, p.aperture_softness);
                            1.0 + mask_at(u, v) - edge
                        } else {
                            0.25 * ways
                                .iter()
                                .map(|w| mask_at(u + w[0], v + w[1]) + mask_at(u - w[0], v - w[1]))
                                .sum::<f32>()
                        }
                    };
                }
            }
            let ray = |i: usize, j: usize| {
                let cell = shape.cell(cells, i / rays[0], j / rays[1]);
                let (u, v) = window.at(i, j, cell.at);
                let reach = if is_barrel { front_mm } else { pupil_mm };
                let origin = [u * reach, v * reach, baked.start_z_mm];
                let near = u * u + v * v <= (1.0 + 1.5 * grid_step).powi(2);
                (cell.lit() && near).then_some((cell, origin, shape.pos(cell.at)))
            };
            let trace = |band, origin, at, leans| {
                trace_soft(
                    baked,
                    *pair,
                    band,
                    origin,
                    light_direction(at, aspect, baked.focal_mm, p.extras.sensor_w_mm),
                    leans,
                    !point && !is_barrel,
                    p.coating,
                    stop_scale,
                    sensor_shift,
                )
            };
            let softs: Vec<Option<Soft>> = if point {
                Vec::new()
            } else {
                use rayon::prelude::*;
                (0..side * side)
                    .into_par_iter()
                    .map(|idx| {
                        let (cell, origin, at) = ray(idx % side, idx / side)?;
                        let leans = leans_at(at, window.shear);
                        let l = trace(&bands[bands.len() / 2], origin, at, Some(leans))?;
                        let [x, y] = l.leans.map(|v| [v[0] * st, -v[1] * st]);
                        let [xx, xy, yy] = cell.blur;
                        let [cx, cy] = l.closing;
                        Some(Soft {
                            smear: [
                                [x[0] * xx + y[0] * xy, x[1] * xx + y[1] * xy],
                                [x[0] * xy + y[0] * yy, x[1] * xy + y[1] * yy],
                            ],
                            closing: [cx * xx + cy * xy, cx * xy + cy * yy],
                        })
                    })
                    .collect()
            };
            for ((band, corners), inside) in bands.iter().zip(&mut traced).zip(&mut insides) {
                corners.clear();
                corners.resize(side * side, None);
                inside.clear();
                inside.resize(side * side, 0.0);
                // The corner traces in parallel — this is where the bake's
                // time actually went (the auto-exposure thumbnail traces
                // tens of thousands of rays through the whole prescription,
                // one core at a time). Each corner is independent and the
                // results land at their own indices, so the splat below
                // reads exactly the numbers the serial loop produced, in
                // exactly the order it read them — the output is
                // bit-identical, only sooner (docs/14 determinism).
                use rayon::prelude::*;
                corners.par_iter_mut().zip(inside).enumerate().for_each(
                    |(idx, (corner, inside))| {
                        // A masked-out corner still TRACES: its
                        // weight is zero but its geometry is real, so the
                        // cell it belongs to draws and the iris edge fades
                        // INSIDE the cell. Killing the ray instead killed
                        // the whole cell, and every iris-shaped ghost edge
                        // was quantised to the pupil grid.
                        let Some((_, origin, at)) = ray(idx % side, idx / side) else {
                            return;
                        };
                        if !point && softs[idx].is_none() {
                            return;
                        }
                        if let Some(l) = trace(band, origin, at, None) {
                            *inside = l.room;
                            let passed = if point { l.weight } else { 1.0 };
                            *corner = Some((to_px(l.pos), passed * masks[idx], l.rgb));
                        }
                    },
                );
            }
            for (bi, corners) in traced.iter().enumerate() {
                rooms.clear();
                rooms.extend(insides[bi].iter().zip(&irises).map(|(&r, i)| [r, i.room]));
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
                        let (a1, a2) = ray_axes(corners, side, rays, i, j);
                        let share = shape.cell(cells, i / rays[0], j / rays[1]).rgb;
                        let flux = wgt * gain * cell_area_px;
                        let soft = softs
                            .get(j * side + i)
                            .copied()
                            .flatten()
                            .unwrap_or_default();
                        let iris = &irises[j * side + i];
                        let rims = (!point).then(|| {
                            [
                                (0, insides[bi][j * side + i], soft.closing),
                                (1, iris.room, iris.closing),
                            ]
                            .map(|(which, room, light)| Rim {
                                room,
                                grid: rim_steps(corners, &rooms, which, side, rays, i, j),
                                light,
                            })
                        });
                        splat_ray(
                            &mut deposit,
                            pos,
                            a1,
                            a2,
                            band_drift(&traced, bi, j * side + i),
                            soft.smear,
                            [0, 1, 2].map(|c| flux * rgb[c] * light.rgb[c] * share[c]),
                            cap_area_px,
                            rims,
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

/// The combine stage, mirrored by the WGSL combine kernel: `out = orig +
/// intensity · (flare(scaled · squeezed) + starbursts)`, alpha saturating
/// toward 1, Mix lerping against the untouched input. The Scale parameter
/// scales the WHOLE flare about the optical centre — the ghost buffer is
/// sampled through it, and each light's starburst sprite grows by it while
/// staying anchored on its light. `flare` is the ghost buffer at `fw × fh`
/// (Draft renders it at half size; sampling is resolution-relative so both
/// agree). Operates on the premultiplied working buffer in place.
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
    lights: &[impl Clone + Into<ShapedLight>],
) {
    if p.intensity <= 0.0 || p.mix <= 0.0 {
        return;
    }
    let squeeze = p.anamorphic.clamp(0.25, 4.0);
    let fscale = p.scale.clamp(0.05, 20.0);
    let aspect = h as f32 / w.max(1) as f32;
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
    let star = Star::new(
        &baked.starburst,
        p.starburst_intensity,
        0.6 * fscale * w.min(h) as f32,
        squeeze,
        aspect,
    );
    let shaped: Vec<ShapedLight> = lights.iter().cloned().map(Into::into).collect();
    let glow = Glow::new(&star, &veil, &shaped, w, h);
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
            let gl = glow.at(x as f32 + 0.5, y as f32 + 0.5);
            let d = dust_at(&dust, &dust_depth, x, y);
            let tint = ex.ghost_tint.map(|c| c * d);
            let add = [
                (f[0] * tint[0] + gl[0]) * p.intensity,
                (f[1] * tint[1] + gl[1]) * p.intensity,
                (f[2] * tint[2] + gl[2]) * p.intensity,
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

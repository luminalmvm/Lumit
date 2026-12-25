use super::bake::FlareBaked;
use super::coating::fstop_scale;
use super::coating::{coating_reflectance, FlareSurface, COATING_DESIGN_NM, MGF2_N};
use super::params::{focus_shift_mm, FlareExtras, FlareLight, LensFlareParams, NO_BOUNCE};
use super::spectral::{SpectralBand, SPECTRAL_SUB};
use super::trace::{light_direction, reflect3, trace_splat_spectral, Lean};

pub const BARREL_TRACED: u32 = 1;
pub const BARREL: u32 = u32::MAX - 1;
pub const BARREL_CELLS: u32 = 8;
const WALL_R0: f32 = 0.04;
const WALL_FADE: f32 = 0.1;
const WALL_BLACK: f32 = 0.1;
const PROBE_SIDE: usize = 24;

pub fn drawn_amount(ex: &FlareExtras) -> f32 {
    if ex.barrel_type == BARREL_TRACED {
        0.0
    } else {
        ex.barrel
    }
}

pub fn traced_amount(ex: &FlareExtras) -> f32 {
    if ex.barrel_type == BARREL_TRACED {
        ex.barrel
    } else {
        0.0
    }
}

pub fn barrel_grid(base: u32) -> u32 {
    base.saturating_mul(4).clamp(8, 512)
}

fn bore(s: &FlareSurface) -> f32 {
    let r = s.semi_ap_mm.max(1e-6);
    if s.radius_mm.abs() < 1e-6 {
        r
    } else {
        r.min(s.radius_mm.abs()).max(1e-6)
    }
}

fn rim_z(s: &FlareSurface, r: f32) -> f32 {
    if s.radius_mm.abs() < 1e-6 {
        return s.z_mm;
    }
    let rr = s.radius_mm * s.radius_mm - r * r;
    s.z_mm + s.radius_mm - s.radius_mm.signum() * rr.max(0.0).sqrt()
}

#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub(super) fn bounce(
    next: &FlareSurface,
    pos: &mut [f32; 3],
    dir: &mut [f32; 3],
    leans: Option<&mut [Lean; 2]>,
) -> Option<f32> {
    let w = bore(next);
    let a = dir[0] * dir[0] + dir[1] * dir[1];
    let b = pos[0] * dir[0] + pos[1] * dir[1];
    let c = pos[0] * pos[0] + pos[1] * pos[1] - w * w;
    if !(c < 0.0) || !(a > 1e-12) {
        return None;
    }
    let t = (-b + (b * b - a * c).sqrt()) / a;
    let hit = [
        pos[0] + dir[0] * t,
        pos[1] + dir[1] * t,
        pos[2] + dir[2] * t,
    ];
    let s = (hit[2] - pos[2]) / (rim_z(next, w) - pos[2]);
    if !(0.0..1.0).contains(&s) {
        return None;
    }
    let n = [-hit[0] / w, -hit[1] / w, 0.0];
    let m = 1.0 - (dir[0] * n[0] + dir[1] * n[1]).abs();
    for lean in leans.into_iter().flatten() {
        lean.bounce_wall(t, *dir, n, w);
    }
    *pos = hit;
    *dir = reflect3(*dir, n);
    let fade = smoothstep(0.0, WALL_FADE, s) * smoothstep(0.0, WALL_FADE, 1.0 - s);
    Some(fade * WALL_BLACK * (WALL_R0 + (1.0 - WALL_R0) * m * m * m * m * m))
}

pub fn wall_paths(surfaces: &[FlareSurface]) -> Vec<[u32; 4]> {
    (0..surfaces.len())
        .filter(|&k| surfaces[k].is_stop < 0.5)
        .map(|k| [k as u32, BARREL, NO_BOUNCE, NO_BOUNCE])
        .collect()
}

pub fn frame_walls(
    baked: &FlareBaked,
    p: &LensFlareParams,
    lights: &[FlareLight],
    w: u32,
    h: u32,
) -> Vec<[u32; 4]> {
    if traced_amount(&p.extras) <= 0.0 {
        return Vec::new();
    }
    if p.source == 1 {
        return wall_paths(&baked.surfaces);
    }
    let aspect = h as f32 / w.max(1) as f32;
    let half = p.extras.sensor_w_mm / 2.0;
    let dirs: Vec<[f32; 3]> = lights
        .iter()
        .map(|l| light_direction(l.pos, aspect, baked.focal_mm, p.extras.sensor_w_mm))
        .collect();
    live_walls(
        baked,
        &dirs,
        fstop_scale(baked.native_fstop, p.fstop),
        focus_shift_mm(p.focus_m, baked.focal_mm),
        [half, half * aspect],
    )
}

fn live_walls(
    baked: &FlareBaked,
    dirs: &[[f32; 3]],
    stop_scale: f32,
    sensor_shift_mm: f32,
    half_mm: [f32; 2],
) -> Vec<[u32; 4]> {
    use rayon::prelude::*;
    let band = SpectralBand {
        traced_nm: 550.0,
        sub_idx: [0; SPECTRAL_SUB],
        sub_rgb: [[0.0; 3]; SPECTRAL_SUB],
    };
    let front = baked.surfaces.first().map_or(0.0, |s| s.semi_ap_mm);
    let unit = |i: usize| (i as f32 / (PROBE_SIDE - 1) as f32) * 2.0 - 1.0;
    wall_paths(&baked.surfaces)
        .into_par_iter()
        .filter(|&path| {
            dirs.iter().any(|&dir| {
                (0..PROBE_SIDE * PROBE_SIDE).any(|idx| {
                    let (u, v) = (unit(idx % PROBE_SIDE), unit(idx / PROBE_SIDE));
                    if u * u + v * v > 1.0 {
                        return false;
                    }
                    let origin = [u * front, v * front, baked.start_z_mm];
                    trace_splat_spectral(
                        baked,
                        path,
                        &band,
                        origin,
                        dir,
                        0.0,
                        stop_scale,
                        sensor_shift_mm,
                    )
                    .is_some_and(|(p, wt, _)| {
                        wt > 0.0 && p[0].abs() < 2.0 * half_mm[0] && p[1].abs() < 2.0 * half_mm[1]
                    })
                })
            })
        })
        .collect()
}

pub const BARREL_ARCS: [[f32; 4]; 3] = [
    [1.0, 1.3, 1.0, 1.0],
    [0.95, 1.45, 1.6, 0.35],
    [0.87, 1.65, 2.4, 0.15],
];
pub const BARREL_WIDTH: f32 = 0.0045;
pub const BARREL_FRINGE: [f32; 3] = [0.5, 0.0, -0.7];
pub const BARREL_ARC_COS: f32 = 0.94;
pub const BARREL_GAIN: f32 = 0.08;
pub const BARREL_TINT: f32 = 0.3;

pub fn barrel_rgb(amount: f32, coating: f32) -> [f32; 3] {
    if amount <= 0.0 {
        return [0.0; 3];
    }
    let d_nm = COATING_DESIGN_NM / (4.0 * MGF2_N);
    let r = [610.0, 550.0, 465.0].map(|nm| coating_reflectance(0.6, 1.0, 1.52, MGF2_N, d_nm, nm));
    let mean = ((r[0] + r[1] + r[2]) / 3.0).max(1e-6);
    r.map(|v| amount * BARREL_GAIN * (1.0 + coating * BARREL_TINT * ((v / mean).min(2.0) - 1.0)))
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn barrel_strength(q: f32) -> f32 {
    smoothstep(0.6, 1.05, q) * (1.0 - smoothstep(1.05, 1.7, q))
}

#[allow(clippy::too_many_arguments)]
pub fn barrel_at(
    px: f32,
    py: f32,
    lx: f32,
    ly: f32,
    w: f32,
    h: f32,
    squeeze: f32,
    soft: f32,
) -> [f32; 3] {
    let (cx, cy) = (w * 0.5, h * 0.5);
    let (hw, hh) = (cx / squeeze, cy);
    let (lxs, lys) = ((lx - cx) / squeeze, ly - cy);
    let r_l = (lxs * lxs + lys * lys).sqrt();
    let mut out = [0.0; 3];
    if r_l < 1e-3 {
        return out;
    }
    let (ux, uy) = (lxs / r_l, lys / r_l);
    let edge = (hw / ux.abs().max(1e-6)).min(hh / uy.abs().max(1e-6));
    let q = r_l / edge;
    let fade = barrel_strength(q);
    if fade <= 0.0 {
        return out;
    }
    let (qx, qy) = ((px - cx) / squeeze, py - cy);
    let s = 2.0 * hw.min(hh) * BARREL_WIDTH;
    for [mirror, rho, width, amp] in BARREL_ARCS {
        let r = edge * rho;
        let back = edge * (mirror - 0.6 * (q - 1.0)) - r;
        let (ox, oy) = (qx - ux * back, qy - uy * back);
        let dist = (ox * ox + oy * oy).sqrt().max(1e-3);
        let span = smoothstep(BARREL_ARC_COS, 1.0, (ox * ux + oy * uy) / dist);
        if span <= 0.0 {
            continue;
        }
        let sigma = s * width;
        let wide = [sigma, 3.0 * sigma].map(|k| (k * k + 0.72 * soft * soft).sqrt());
        let dim = 4.0 * sigma / (wide[0] + wide[1]);
        for (c, o) in out.iter_mut().enumerate() {
            let d = dist - r - sigma * BARREL_FRINGE[c];
            let k = if d > 0.0 { d / wide[0] } else { d / wide[1] };
            *o += fade * amp * span * dim * (-k * k).exp();
        }
    }
    out
}

use super::prepared::Prepared;
use super::settings::Settings;
use super::twin::{self, Turbulence, Vec3};
use bytemuck::{Pod, Zeroable};
use std::f32::consts::LOG2_E;

pub const FORCE_TABLE: usize = std::mem::offset_of!(Prepared, box_extent);

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct Air {
    pub wind: [f32; 3],
    pub gust: f32,
    pub up: [f32; 3],
    pub gust_hz: f32,
    pub churn: f32,
    pub churn_size: f32,
    pub churn_evolve: f32,
    pub churn_curl: f32,
    pub churn_roughness: f32,
    pub churn_vertical: f32,
    pub churn_detail: u32,
    pub seed: u32,
    pub rise_speed: f32,
    pub rise_width: f32,
    pub emitter_swirl: f32,
    pub circle_radius: f32,
    pub age_ramp: f32,
    pub settle_secs: f32,
    pub start_agitation: f32,
    pub emit_on: f32,
}

const _: () = assert!(size_of::<Air>() == 96);

impl Air {
    #[must_use]
    pub fn new(s: &Settings, d: &Prepared) -> Self {
        Self {
            wind: three(d.wind),
            gust: s.gusts,
            up: three(d.up),
            gust_hz: s.gust_rate,
            churn: s.churn,
            churn_size: s.churn_size,
            churn_evolve: s.churn_evolve,
            churn_curl: s.churn_curl,
            churn_roughness: s.churn_roughness,
            churn_vertical: s.churn_vertical,
            churn_detail: s.churn_detail.clamp(0, 6) as u32,
            seed: d.seed_hash,
            rise_speed: s.rise_speed,
            rise_width: s.rise_width,
            emitter_swirl: s.emitter_swirl,
            circle_radius: s.circle_radius,
            age_ramp: s.churn_ramp,
            settle_secs: s.settle_secs,
            start_agitation: s.start_agitation,
            emit_on: d.emit_on,
        }
    }

    fn turbulence(&self) -> Turbulence {
        Turbulence {
            wind: self.wind,
            up: self.up,
            strength: self.churn,
            scale: self.churn_size,
            evolve: self.churn_evolve,
            warp: self.churn_curl,
            roughness: self.churn_roughness,
            vertical: self.churn_vertical,
            octaves: self.churn_detail,
            seed: self.seed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Slot {
    kind: u32,
    salt: u32,
    centre: Vec3,
    axis: Vec3,
    strength: f32,
    reach: f32,
    half_length: f32,
    feather_start: f32,
    feather_inv: f32,
    grip_rate: f32,
    chaos: f32,
    core: f32,
    p1: f32,
    p2: f32,
}

struct Zone {
    w: f32,
    dist: f32,
    along: f32,
    rc: Vec3,
    d: Vec3,
}

fn three(v: [f32; 4]) -> Vec3 {
    [v[0], v[1], v[2]]
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[2] * b[2] + (a[0] * b[0] + a[1] * b[1])
}

fn len(v: Vec3) -> f32 {
    dot(v, v).sqrt()
}

fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn mul(v: Vec3, k: f32) -> Vec3 {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn mad(v: Vec3, k: f32, c: Vec3) -> Vec3 {
    [v[0] * k + c[0], v[1] * k + c[1], v[2] * k + c[2]]
}

fn off_axis(d: Vec3, a: Vec3, along: f32) -> Vec3 {
    [
        d[0] - a[0] * along,
        d[1] - a[1] * along,
        d[2] - a[2] * along,
    ]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn exp(x: f32) -> f32 {
    (x * LOG2_E).exp2()
}

fn rankine(x: f32, c: f32) -> f32 {
    if x >= c {
        c / x
    } else {
        x / c
    }
}

fn falloff(x: f32, l: f32) -> f32 {
    if x >= l {
        return 0.0;
    }
    let q = 1.0 - (x * x) / (l * l);
    q * q
}

fn first_side(a: Vec3) -> Vec3 {
    let r = if a[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let v = cross(a, r);
    let l = len(v);
    if l <= 0.0 {
        [0.0; 3]
    } else {
        mul(v, 1.0 / l)
    }
}

fn slot(d: &Prepared, i: usize) -> Option<Slot> {
    let at = |a: &[f32; 8]| a.get(i).copied();
    Some(Slot {
        kind: *d.kind.get(i)?,
        salt: i as u32 + 1,
        centre: three(*d.pos.get(i)?),
        axis: three(*d.axis.get(i)?),
        strength: at(&d.power)?,
        reach: at(&d.reach)?,
        half_length: at(&d.half_span)?,
        feather_start: at(&d.fade_start)?,
        feather_inv: at(&d.fade_inv)?,
        grip_rate: at(&d.hold_rate)?,
        chaos: at(&d.jitter)?,
        core: at(&d.centre)?,
        p1: at(&d.first)?,
        p2: at(&d.second)?,
    })
}

fn slots(d: &Prepared) -> impl Iterator<Item = Slot> + '_ {
    (0..d.force_count.min(8) as usize).filter_map(|i| slot(d, i))
}

fn zone(s: &Slot, p: Vec3) -> Option<Zone> {
    let d = sub(p, s.centre);
    let along = dot(d, s.axis);
    let held = along.max(-s.half_length).min(s.half_length);
    let rc = off_axis(d, s.axis, held);
    let dist = len(rc);
    if dist >= s.reach {
        return None;
    }
    let w = if s.feather_start > 0.0 {
        let x = (dist / s.reach - s.feather_start) * s.feather_inv;
        if x <= 0.0 {
            1.0
        } else {
            let q = 1.0 - x * x;
            q * q
        }
    } else {
        let q = 1.0 - (dist * dist) / (s.reach * s.reach);
        q * q
    };
    (w > 0.0).then_some(Zone {
        w,
        dist,
        along,
        rc,
        d,
    })
}

fn chaos(s: &Slot, d: Vec3, t: f32, seed: u32, v: Vec3) -> Vec3 {
    let c = twin::curl_field(
        mul(d, 3.0 / s.reach),
        t * ((s.strength.abs() * 0.5) / s.reach),
        seed ^ 0x3C6E_F372_u32.wrapping_mul(s.salt),
    );
    mad(c, len(v) * s.chaos, v)
}

fn zone_air(s: &Slot, z: &Zone, t: f32, evolve: f32, seed: u32) -> Vec3 {
    let (mut dir, spd) = match s.kind {
        3 => {
            let r = off_axis(z.d, s.axis, z.along);
            let rl = len(r);
            let c0 = s.core;
            let mut dir = [0.0; 3];
            let mut spd = 0.0;
            if rl > 1e-5 {
                dir = cross(s.axis, r);
                if s.p1 != 0.0 {
                    dir = [
                        dir[0] - r[0] * s.p1,
                        dir[1] - r[1] * s.p1,
                        dir[2] - r[2] * s.p1,
                    ];
                }
                spd = (s.strength * rankine(rl, c0)) / rl;
            }
            if s.p2 != 0.0 {
                let lift = (c0 * (c0 * (s.strength * s.p2))) / (rl * rl + c0 * c0);
                if spd == 0.0 {
                    dir = s.axis;
                    spd = lift;
                } else {
                    dir = mad(s.axis, lift / spd, dir);
                }
            }
            (dir, spd)
        }
        4 => (
            twin::curl_field(
                mul(z.d, s.p1),
                t * evolve,
                seed ^ 0x7F4A_7C15_u32.wrapping_mul(s.salt),
            ),
            s.strength,
        ),
        5 => {
            let mut dir = s.axis;
            if s.p1 != 0.0 {
                let v = mad(off_axis(z.d, s.axis, z.along), s.p1 / s.reach, s.axis);
                dir = mul(v, 1.0 / dot(v, v).sqrt());
            }
            (dir, s.strength)
        }
        _ => {
            let soft = s.reach * 0.12;
            let inv = 1.0 / (soft * soft + z.dist * z.dist).sqrt();
            let sign = if s.kind == 1 { -s.strength } else { s.strength };
            (mul(z.rc, inv), sign * s.p2)
        }
    };
    if s.kind != 4 && s.chaos > 0.0 {
        dir = chaos(s, z.d, t, seed, dir);
    }
    mul(dir, z.w * spd)
}

fn ring(s: &Slot, p: Vec3, t: f32, seed: u32) -> Option<(Vec3, f32)> {
    let d = sub(p, s.centre);
    let r = off_axis(d, s.axis, dot(d, s.axis));
    let rl = len(r);
    let rh = if rl > 1e-5 {
        mul(r, 1.0 / rl)
    } else {
        first_side(s.axis)
    };
    let q = sub(p, mad(rh, s.reach, s.centre));
    let ql = len(q);
    let reach = s.reach * 3.0;
    if ql <= 1e-5 || ql >= reach {
        return None;
    }
    let b = cross(s.axis, rh);
    let w = falloff(ql, reach);
    let qh = mul(q, 1.0 / ql);
    let mut v = mul(cross(b, qh), w * (s.strength * rankine(ql, s.reach * 0.33)));
    if s.chaos > 0.0 {
        v = chaos(s, d, t, seed, v);
    }
    Some((v, w))
}

fn wave_noise2(x: f32, y: f32, s: u32) -> f32 {
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let sx = (fx * fx) * (3.0 - (fx + fx));
    let sy = (fy * fy) * (3.0 - (fy + fy));
    let n = (y0 as i32).wrapping_mul(16_777_619).wrapping_add(x0 as i32);
    let a = twin::hash_unit(n, s);
    let b = twin::hash_unit(n.wrapping_add(1), s);
    let c = twin::hash_unit(n.wrapping_add(16_777_619), s);
    let d = twin::hash_unit(n.wrapping_add(16_777_620), s);
    let lo = sx * (b - a) + a;
    let hi = sx * (d - c) + c;
    sy * (hi - lo) + lo
}

fn bend(h: f32, r: f32, tt: f32, s: u32) -> (f32, f32) {
    let amp = (r * 1.4) * (1.0 - exp(-h / (r * 4.0)));
    let x1 = h / (r * 5.0) - tt * 0.3;
    let x2 = h / (r * 1.8) - tt * 0.6;
    let y2 = tt * 1.9;
    let wave = |a: u32, b: u32| {
        (wave_noise2(x2, y2, s ^ b) * 2.0 - 1.0) * 0.35 + (wave_noise2(x1, tt, s ^ a) * 2.0 - 1.0)
    };
    (amp * wave(0, 0x9E37), amp * wave(0x7F4A, 0x3C6E))
}

fn funnel(s: &Slot, p: Vec3, t: f32, seed: u32) -> Option<(Vec3, f32)> {
    let a = s.axis;
    let r = s.reach;
    let d = sub(p, s.centre);
    let along = dot(d, a);
    let h = along.max(0.0);
    let e1 = first_side(a);
    let e2 = cross(a, e1);
    let key = seed ^ 0x2545_F491_u32.wrapping_mul(s.salt);
    let sa = s.strength.abs();
    let om = (sa / r.max(0.001)).sqrt() * 0.25;
    let tt = t * om;
    let (bx, by) = bend(h, r, tt, key);
    let base = off_axis(d, a, along);
    let rv = [
        (base[0] - e1[0] * bx) - e2[0] * by,
        (base[1] - e1[1] * bx) - e2[1] * by,
        (base[2] - e1[2] * bx) - e2[2] * by,
    ];
    let rl = len(rv);
    if rl <= 1e-5 {
        return None;
    }
    let wide = r * ((h * 0.15) / r + 1.0);
    let n = wave_noise2(tt * -0.8 + h / (r * 2.5), tt * 0.5, key ^ 0x51ED);
    let below = if along > r * -0.5 {
        1.0
    } else {
        falloff(-along, r + r)
    };
    let held = falloff(rl, wide * 3.0) * below;
    let rc = wide * 0.3;
    let swirl = (held * ((s.strength * ((n * 2.0 - 1.0) * 0.3 + 1.0)) * rankine(rl, rc))) / rl;
    let draw = if rl <= rc { rl / rc - 1.0 } else { rc / rl };
    let inward = ((((s.strength * 0.25) * draw) * falloff(rl, r + r)) * exp(-h / r)) / rl;
    let qq = (rl - rc) / (rc * 0.6);
    let step = if along > r * -0.2 { 1.0 } else { 0.0 };
    let lift =
        step * (((s.strength * 0.5) * (exp(qq * -qq) * 1.4 + 0.3)) * falloff(rl, wide * 0.7));
    let (bx2, by2) = bend(h, r, om * 0.01 + tt, key);
    let (dbx, dby) = (bx2 - bx, by2 - by);
    let near = falloff(rl, wide + wide);
    let sw = cross(a, rv);
    let mut v = [0, 1, 2].map(|k| {
        (e1[k] * dbx + e2[k] * dby) * (near * 100.0)
            + (a[k] * lift + (sw[k] * swirl - rv[k] * inward))
    });
    if near > 0.0 {
        let c = twin::curl_field(mul(d, 1.0 / (r * 0.45)), tt * 1.5, key ^ 0x6C8E_9CF5);
        v = mad(c, (sa * 0.1) * near, v);
    }
    let fade = if s.half_length > 0.0 && along > s.half_length + s.half_length {
        falloff(along - (s.half_length + s.half_length), r)
    } else {
        1.0
    };
    v = mul(v, fade);
    if s.chaos > 0.0 {
        v = chaos(s, d, t, seed, v);
    }
    Some((v, fade * held))
}

#[must_use]
pub fn forces_flow(d: &Prepared, p: Vec3, t: f32, evolve: f32) -> (Vec3, f32) {
    let seed = d.seed_hash;
    let mut air = [0.0; 3];
    let mut grip = 0.0;
    for s in slots(d) {
        let push = match s.kind {
            1..=5 => zone(&s, p).map(|z| (zone_air(&s, &z, t, evolve, seed), z.w)),
            8 => ring(&s, p, t, seed),
            9 => funnel(&s, p, t, seed),
            _ => None,
        };
        if let Some((v, w)) = push {
            air = add(air, v);
            grip += w * s.grip_rate;
        }
    }
    (air, grip)
}

#[must_use]
pub fn brake(d: &Prepared, p: Vec3) -> f32 {
    slots(d)
        .filter(|s| s.kind == 6)
        .filter_map(|s| zone(&s, p).map(|z| (s.strength, z.w)))
        .fold(0.0, |b, (k, w)| k * w + b)
}

#[must_use]
pub fn accel(d: &Prepared, p: Vec3) -> Vec3 {
    let mut a = [0.0; 3];
    for s in slots(d).filter(|s| s.kind == 1 || s.kind == 2) {
        if let Some(z) = zone(&s, p) {
            let soft = s.reach * 0.12;
            let sign = if s.kind == 1 { -s.p1 } else { s.p1 };
            let k = (1.0 / (z.dist * z.dist + soft * soft).sqrt()) * (z.w * sign);
            a = mad(z.rc, k, a);
        }
    }
    a
}

#[must_use]
pub fn kills(d: &Prepared, p: Vec3) -> bool {
    slots(d).any(|s| s.kind == 7 && zone(&s, p).is_some())
}

#[must_use]
pub fn turb_amp(air: &Air, age: f32, t: f32) -> f32 {
    let ramp = if air.age_ramp > 0.0 {
        (age / air.age_ramp).min(1.0)
    } else {
        1.0
    };
    let calm = if air.settle_secs.min(air.start_agitation) > 0.0 {
        air.start_agitation * exp(-(t - air.emit_on).max(0.0) / air.settle_secs)
    } else {
        0.0
    };
    ramp + calm
}

#[must_use]
pub fn air_speed(
    air: &Air,
    d: &Prepared,
    pose: (Vec3, Vec3),
    p: Vec3,
    t: f32,
    turb: f32,
) -> (Vec3, f32) {
    let (at, axis) = pose;
    let mut u = twin::gust(p, t, air.wind, air.gust, air.gust_hz, air.seed);
    u = add(twin::turbulence(p, t, &air.turbulence(), turb), u);
    if air.rise_speed != 0.0 {
        let o = sub(p, at);
        let r = off_axis(o, air.up, dot(o, air.up));
        let prof = if air.rise_width > 0.0 {
            exp(-dot(r, r) / (air.rise_width * air.rise_width))
        } else {
            1.0
        };
        u = mad(air.up, prof * air.rise_speed, u);
    }
    if air.emitter_swirl != 0.0 {
        let o = sub(p, at);
        let r = off_axis(o, axis, dot(o, axis));
        let rl = len(r);
        if rl > 1e-5 {
            u = mad(
                cross(axis, r),
                (air.emitter_swirl * rankine(rl, air.circle_radius)) / rl,
                u,
            );
        }
    }
    let (f, grip) = forces_flow(d, p, t, air.churn_evolve);
    (add(u, f), grip)
}

#[must_use]
pub fn speed_update(
    v: Vec3,
    u: Vec3,
    drag: f32,
    grip: f32,
    brake: f32,
    pull: (Vec3, Vec3),
    dt: f32,
) -> Vec3 {
    let (g, a) = pull;
    let k = grip + drag;
    let inv = 1.0 / (dt * (k + brake) + 1.0);
    [0, 1, 2].map(|i| inv * (dt * (u[i] * k + (g[i] + a[i])) + v[i]))
}

use std::f64::consts::{PI, TAU};

use super::mix::{basis, gauss3, lb, len, max0, narrow, norm, sub, u24, wide, GAMMA, GOLDEN, V3};
use super::{push, stubs, ArcSettings, Segment, SegmentKind};
use crate::fx::phys::twin::Vec3;

struct Noise {
    jump: u32,
    seed: u32,
    t: f64,
    speed: f64,
    curve: f64,
    rough: f64,
}

fn cell(ix: u32, iy: u32, key: u32) -> f64 {
    let u = lb((iy ^ ix).wrapping_add(GOLDEN)) ^ key;
    let u = (u ^ (u >> 16)).wrapping_mul(0x7FEB_352D);
    let u = (u ^ (u >> 15)).wrapping_mul(0x9C2D_0D6F);
    let u = (u ^ (u >> 15)).wrapping_mul(0x846C_A68B);
    u24(u ^ (u >> 16))
}

impl Noise {
    fn fbm(&self, x: f64, salt: u32) -> f64 {
        let mut sum = 0.0;
        let mut xs = 2.0;
        let mut ts = 2.0;
        let mut amp = 1.0;
        for o in 0..6u32 {
            let base = if o < 2 { self.jump } else { self.seed };
            let key = ((o + 1).wrapping_mul(81)) ^ base ^ salt;
            let fx0 = (xs * x).floor();
            let fx = xs * x - fx0;
            let ty = self.t * ts * self.speed;
            let fy0 = ty.floor();
            let iy = (fy0 as i64) as u32;
            let sy = ty - fy0;
            let sy = (3.0 - (sy + sy)) * sy * sy;
            let a = ((fx0 as i64) as u32).wrapping_mul(0x27D4_EB2D);
            let a1 = a.wrapping_add(0x27D4_EB2D);
            let c10 = cell(a1, iy, key);
            let c11 = cell(a1, iy.wrapping_add(1), key);
            let c00 = cell(a, iy, key);
            let c01 = cell(a, iy.wrapping_add(1), key);
            xs *= 2.2;
            ts += ts;
            let w = amp * if o < 2 { self.curve } else { self.rough };
            amp *= 0.6;
            sum += (((c01 * sy + c00 * (1.0 - sy)) - 0.5) * (1.0 - fx)
                + ((c11 * sy + c10 * (1.0 - sy)) - 0.5) * fx)
                * w;
        }
        sum
    }
}

#[allow(clippy::too_many_arguments)]
pub fn channel(
    s: &ArcSettings,
    seed: u32,
    event: i32,
    t: f64,
    age: f64,
    a: Vec3,
    b: Vec3,
    out: &mut Vec<Segment>,
) {
    let a = wide(a);
    let d = sub(wide(b), a);
    let l = len(d);
    if l.is_nan() || l < 1e-9 {
        return;
    }
    let r = 1.0 / l;
    let dir = [r * d[0], r * d[1], r * d[2]];
    let (e1, e2) = basis(dir);
    let n = s.detail.wrapping_mul(4).clamp(16, 640);
    let jump = lb(lb((event as u32)
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(0x9E37_79EC))
        ^ seed);
    let noise = Noise {
        jump,
        seed,
        t,
        speed: max0(s.speed),
        curve: max0(s.curve),
        rough: max0(s.rough),
    };
    let up = [
        0.0 - dir[1] * dir[0],
        1.0 - dir[1] * dir[1],
        0.0 - dir[2] * dir[1],
    ];
    let ul = len(up);
    let up = if ul <= 0.2 {
        [0.0; 3]
    } else {
        let k = 1.0 / ul;
        [k * up[0], k * up[1], k * up[2]]
    };
    let age = if age <= 0.0 { 0.0 } else { age };
    let rise = max0(s.lift) * age;
    let rise = if l * 1.5 <= rise { l * 1.5 } else { rise };
    let grow = ((rise * 1.5) / l + 1.0) * (l * 0.12);
    let count = n as usize + 1;
    let mut p: Vec<V3> = Vec::with_capacity(count);
    for i in 0..=n {
        let u = f64::from(i) / f64::from(n);
        let sn = (u * PI).sin();
        let lift = sn.powf(0.7) * rise;
        let fa = noise.fbm(u, 0xABCD);
        let fb = noise.fbm(u, 0x1234);
        let amp = (if 0.0 < sn { sn } else { 0.0 }).powf(0.6) * grow;
        let mut q = [0.0; 3];
        for (c, v) in q.iter_mut().enumerate() {
            *v = (fb * e1[c] + fa * e2[c]) * amp + (u * d[c] + a[c]) + lift * up[c];
        }
        p.push(q);
    }
    for w in p.windows(2) {
        if let [p0, p1] = w {
            push(
                out,
                Segment::new(narrow(*p0), narrow(*p1), 1.0, 1.0, SegmentKind::Main),
            );
        }
    }
    stubs(s, &p, l, out);
    branches(s, seed, t, l, &p, out);
}

fn branches(s: &ArcSettings, seed: u32, t: f64, l: f64, p: &[V3], out: &mut Vec<Segment>) {
    let n = p.len().saturating_sub(1);
    if n == 0 {
        return;
    }
    let nb = s.forks.clamp(0, 64);
    let angle = f64::from(s.fork_angle);
    let angle = if angle <= 0.0 { 0.0 } else { angle };
    let angle = (if 180.0 <= angle { 180.0 } else { angle } * PI) / 180.0;
    let fl = max0(s.fork_length);
    let fw = max0(s.fork_width) as f32;
    let kt = ((t / 0.012).floor() as i64) as u32;
    let width = fw * 0.67;
    for m in 0..nb {
        if fl <= 0.0 {
            break;
        }
        let hb = lb(lb(kt
            .wrapping_mul(31)
            .wrapping_add(GOLDEN)
            .wrapping_add(m as u32))
            ^ 0x77
            ^ seed);
        let g = |k: u32| u24(lb(hb ^ k));
        let j = ((((g(1) + f64::from(m)) * 0.8) / f64::from(nb) + 0.1) * n as f64) as i64;
        let j = j.min(n as i64 - 1).max(0) as usize;
        let (Some(q0), Some(q1)) = (p.get(j), p.get(j + 1)) else {
            continue;
        };
        let mut dir0 = norm(sub(*q1, *q0));
        if g(6) < 0.5 {
            dir0 = dir0.map(|v| -v);
        }
        let (f1, f2) = basis(dir0);
        let th = angle * (g(2) * 0.6 + 0.4);
        let ph = g(3) * TAU;
        let (sp, cp) = ph.sin_cos();
        let (st_, ct) = th.sin_cos();
        let mut dir = [0.0; 3];
        for (c, v) in dir.iter_mut().enumerate() {
            *v = (f1[c] * cp + f2[c] * sp) * st_ + dir0[c] * ct;
        }
        let mut dir = norm(dir);
        let step = ((g(5) * 0.28 + 0.12) * fl * l) / 6.0;
        let mut st = u64::from(hb).wrapping_mul(GAMMA);
        let mut q = *q0;
        for k in 0..6 {
            let gv = gauss3(&mut st);
            dir = norm([
                gv[0] * 0.45 + dir[0],
                gv[1] * 0.45 + dir[1],
                gv[2] * 0.45 + dir[2],
            ]);
            let q2 = [
                step * dir[0] + q[0],
                step * dir[1] + q[1],
                step * dir[2] + q[2],
            ];
            let bright = (1.0 - f64::from(k) / 6.0) as f32;
            push(
                out,
                Segment::new(narrow(q), narrow(q2), bright, width, SegmentKind::Branch),
            );
            q = q2;
        }
    }
}

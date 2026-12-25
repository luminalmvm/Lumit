use std::f64::consts::{PI, TAU};

use super::mix::{
    basis, g3, h, lb, len, max0, narrow, norm, peek, sm, sub, u53, wide, writhe_sum, GAMMA, GOLDEN,
    V3,
};
use super::{push, stubs, ArcSettings, Segment, SegmentKind, MAX_SEGMENTS};
use crate::fx::phys::twin::Vec3;

struct Shape {
    seed: u32,
    event: i64,
    writhe: f64,
    curve: f64,
    rough: f64,
}

struct Fork {
    origin: V3,
    dir: V3,
    len: f64,
    bright: f64,
    width: f64,
    depth: i32,
    gen: i32,
}

impl Shape {
    fn pick(&self, writhe: bool, level: u32, key: u32, salts: [u32; 3]) -> f64 {
        let a = salts.map(|v| key ^ v);
        if writhe && level < 3 && self.writhe < 1.0 {
            let p = self.writhe;
            writhe_sum(self.seed, self.event, a, p) / (p / (2.0 - p)).sqrt()
        } else {
            g3(self.seed, self.event, a)
        }
    }

    fn subdivide(
        &self,
        p0: V3,
        p1: V3,
        levels: i32,
        scale: f64,
        salt: u32,
        writhe: bool,
    ) -> Vec<V3> {
        let mut pts = vec![p0, p1];
        for level in 0..levels.max(0) as u32 {
            let base = if level < 2 { self.curve } else { self.rough };
            let sl = match level {
                0 => 0.6,
                1..=3 => 1.0,
                _ => 0.7f64.powf(f64::from(level - 3)),
            };
            let amp = base * scale * sl;
            let mut next = Vec::with_capacity(pts.len() * 2);
            for (j, w) in pts.windows(2).enumerate() {
                let [a, b] = [w[0], w[1]];
                let dv = sub(b, a);
                let (f1, f2) = basis(norm(dv));
                let uj = (j as u32) ^ salt;
                let key = uj.wrapping_mul(0x9E37_79B1) ^ (level << 24);
                let t = self.pick(writhe, level, key, [0x2983_2F36, 0x2983_B101, 0x2983_CE4B]);
                let t = if 1.0 <= t { 1.0 } else { t };
                let t = if t <= -1.0 { -1.0 } else { t };
                let tpos = t * 0.15 + 0.5;
                let kink = if h(self.seed, self.event, (level << 20) ^ uj ^ 0x5BD1) < 0.12 {
                    2.4
                } else {
                    1.0
                };
                next.push(a);
                let mag = len(dv) * kink * amp;
                let o1 = self.pick(writhe, level, key, [0xC657_5561, 0xC657_CB56, 0xC657_B41C]);
                let o2 = self.pick(writhe, level, key, [0x632B_7B9C, 0x632B_E5AB, 0x632B_9AE1]);
                let mut m = [0.0; 3];
                for (c, v) in m.iter_mut().enumerate() {
                    *v = (f1[c] * o2 + f2[c] * o1) * mag + tpos * dv[c] + a[c];
                }
                next.push(m);
            }
            if let Some(last) = pts.last() {
                next.push(*last);
            }
            pts = next;
        }
        pts
    }
}

fn vertex_at(pts: &[V3], f: f64) -> usize {
    let lens: Vec<f64> = pts.windows(2).map(|w| len(sub(w[1], w[0]))).collect();
    let mut rest = f * lens.iter().sum::<f64>();
    let mut j = 0;
    for l in lens.iter().take(lens.len().saturating_sub(1)) {
        if rest < *l {
            break;
        }
        rest -= *l;
        j += 1;
    }
    j
}

pub fn channel(s: &ArcSettings, seed: u32, event: i64, a: Vec3, b: Vec3, out: &mut Vec<Segment>) {
    let a = wide(a);
    let d = sub(wide(b), a);
    let l = len(d);
    if l.is_nan() || l < 1e-9 {
        return;
    }
    let inv = 1.0 / l;
    let levels = ((f64::from(s.detail.max(8)) * 4.0).log2().ceil() as i32).clamp(5, 10);
    let w = f64::from(s.writhe);
    let w = if w <= 0.05 { 0.05 } else { w };
    let shape = Shape {
        seed,
        event,
        writhe: if 1.0 <= w { 1.0 } else { w },
        curve: max0(s.curve),
        rough: max0(s.rough),
    };
    let main = shape.subdivide(a, wide(b), levels, 0.15, 0, true);
    for w in main.windows(2) {
        push(
            out,
            Segment::new(narrow(w[0]), narrow(w[1]), 1.0, 1.0, SegmentKind::Main),
        );
    }
    forks(s, &shape, &main, levels, d, inv, l, out);
    stubs(s, &main, l, out);
}

#[allow(clippy::too_many_arguments)]
fn forks(
    s: &ArcSettings,
    shape: &Shape,
    main: &[V3],
    levels: i32,
    d: V3,
    inv: f64,
    l: f64,
    out: &mut Vec<Segment>,
) {
    let nf = s.forks.clamp(0, 64);
    let nsf = s.subforks.clamp(0, 8);
    let angle = f64::from(s.fork_angle);
    let angle = if angle <= 0.0 { 0.0 } else { angle };
    let angle = (if 180.0 <= angle { 180.0 } else { angle } * PI) / 180.0;
    let fl = max0(s.fork_length);
    let k = shape.event;
    let mix = lb(lb((((k >> 32) as u32) ^ (k as u32)).wrapping_add(GOLDEN)) ^ shape.seed);
    let mut st = u64::from(mix).wrapping_mul(GAMMA).wrapping_add(11);
    let mut stack: Vec<Fork> = Vec::new();
    let n = main.len();
    for m in 0..nf {
        if fl <= 0.0 {
            break;
        }
        let f = ((peek(st, 1) + f64::from(m)) * 0.82) / f64::from(nf) + 0.04;
        let j = vertex_at(main, f);
        let jn = (j + 3).min(n.saturating_sub(1));
        let (Some(pj), Some(pn)) = (main.get(j), main.get(jn)) else {
            continue;
        };
        let e = norm(sub(*pn, *pj));
        let dir = norm([e[0] + d[0] * inv, e[1] + d[1] * inv, e[2] + d[2] * inv]);
        let flen = (peek(st, 2) * 0.8 + 0.2) * fl * l * (1.0 - f * 0.6);
        st = st.wrapping_add(GAMMA.wrapping_mul(3));
        stack.push(Fork {
            origin: *pj,
            dir,
            len: flen,
            bright: u53(sm(st)) * 0.5 + 0.5,
            width: max0(s.fork_width),
            depth: levels - 2,
            gen: 0,
        });
    }
    let mut salt = 0x10000u32;
    while let Some(fk) = stack.pop() {
        if MAX_SEGMENTS <= out.len() {
            break;
        }
        let (f1, f2) = basis(fk.dir);
        let th = (peek(st, 1) * 0.6 + 0.4) * angle;
        st = st.wrapping_add(GAMMA.wrapping_mul(2));
        let ph = u53(sm(st)) * TAU;
        let (sp, cp) = ph.sin_cos();
        let (sn, cn) = th.sin_cos();
        let mut nd = [0.0; 3];
        for (c, v) in nd.iter_mut().enumerate() {
            *v = (f1[c] * cp + f2[c] * sp) * sn + fk.dir[c] * cn;
        }
        let nd = norm(nd);
        let end = [
            nd[0] * fk.len + fk.origin[0],
            nd[1] * fk.len + fk.origin[1],
            nd[2] * fk.len + fk.origin[2],
        ];
        let pts = shape.subdivide(fk.origin, end, fk.depth.max(2), 0.13, salt, false);
        salt = salt.wrapping_add(0x10000);
        let segs = pts.len().saturating_sub(1);
        let fade = |i: usize| (1.0 - i as f64 / segs as f64).powf(0.7);
        for (i, w) in pts.windows(2).enumerate() {
            let bright = (fade(i) * fk.bright) as f32;
            let seg = Segment::new(
                narrow(w[0]),
                narrow(w[1]),
                bright,
                fk.width as f32,
                SegmentKind::Branch,
            );
            push(out, seg);
        }
        let c = match fk.gen {
            0 => nsf,
            1 => nsf / 2,
            _ => 0,
        };
        for q in 0..c {
            let f = ((peek(st, 1) + f64::from(q)) * 0.65) / f64::from(c) + 0.15;
            let jv = vertex_at(&pts, f);
            st = st.wrapping_add(GAMMA.wrapping_mul(2));
            let nl = (u53(sm(st)) * 0.5 + 0.4) * (1.0 - f) * fk.len;
            let Some(origin) = pts.get(jv) else {
                continue;
            };
            stack.push(Fork {
                origin: *origin,
                dir: nd,
                len: nl,
                bright: fade(jv) * fk.bright * 0.8,
                width: fk.width * 0.7,
                depth: fk.depth - 1,
                gen: fk.gen + 1,
            });
        }
    }
}

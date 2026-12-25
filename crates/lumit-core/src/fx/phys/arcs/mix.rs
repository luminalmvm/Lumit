use std::f64::consts::TAU;

use super::super::twin::unit_float;

pub type V3 = [f64; 3];

pub const GOLDEN: u32 = 0x9E37_79B9;
pub const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

const TWO_POW_M53: f64 = 1.0 / 9_007_199_254_740_992.0;

#[must_use]
pub fn lb(x: u32) -> u32 {
    let x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    let x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

#[must_use]
pub fn u24(x: u32) -> f64 {
    f64::from(unit_float(x))
}

#[must_use]
pub fn h(s: u32, i: i64, a: u32) -> f64 {
    let u = lb((((i >> 32) as u32) ^ (i as u32)).wrapping_add(GOLDEN)) ^ s;
    let v = (u ^ (u >> 16)).wrapping_mul(0x7FEB_352D);
    let v = (v ^ (v >> 15)).wrapping_mul(0x846C_A68B);
    let w = a.wrapping_add(GOLDEN);
    let w = (w ^ (w >> 16)).wrapping_mul(0x7FEB_352D);
    let w = (w ^ (w >> 15)).wrapping_mul(0x846C_A68B);
    let x = w ^ v;
    let x = x ^ (x >> 16);
    let x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    let x = (x ^ (x >> 15)).wrapping_mul(0x9C2D_0D6F);
    let x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    u24(x ^ (x >> 16))
}

#[must_use]
pub fn h2(s: u32, k: u32) -> u32 {
    lb(lb(k.wrapping_add(GOLDEN)) ^ s)
}

#[must_use]
pub fn g3(s: u32, i: i64, a: [u32; 3]) -> f64 {
    let v = ((h(s, i, a[0]) + h(s, i, a[1])) + h(s, i, a[2])) - 1.5;
    v + v
}

#[must_use]
pub fn writhe_sum(s: u32, i: i64, a: [u32; 3], p: f64) -> f64 {
    let mut sum = 0.0;
    let mut w = p;
    for o in 0..40i64 {
        if w <= 0.001 {
            break;
        }
        sum += g3(s, i.wrapping_sub(o), a) * w;
        if p >= 1.0 {
            break;
        }
        w *= 1.0 - p;
    }
    sum
}

#[must_use]
pub fn sm(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB)
}

#[must_use]
pub fn u53(z: u64) -> f64 {
    ((z ^ (z >> 31)) >> 11) as f64 * TWO_POW_M53
}

#[must_use]
pub fn peek(st: u64, n: u64) -> f64 {
    u53(sm(st.wrapping_add(GAMMA.wrapping_mul(n))))
}

pub fn next(st: &mut u64) -> f64 {
    *st = st.wrapping_add(GAMMA);
    u53(sm(*st))
}

pub fn normal_draw(st: &mut u64) -> f64 {
    let u1 = peek(*st, 1);
    *st = st.wrapping_add(GAMMA.wrapping_mul(2));
    let u2 = u53(sm(*st));
    (u1.max(1e-12).ln() * -2.0).sqrt() * (u2 * TAU).cos()
}

pub fn gauss3(st: &mut u64) -> V3 {
    let x = normal_draw(st);
    let y = normal_draw(st);
    let z = normal_draw(st);
    [x, y, z]
}

#[must_use]
pub fn len(v: V3) -> f64 {
    (v[1] * v[1] + v[0] * v[0] + v[2] * v[2]).sqrt()
}

#[must_use]
pub fn norm(v: V3) -> V3 {
    let l = len(v);
    if l <= 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        let r = 1.0 / l;
        [r * v[0], r * v[1], r * v[2]]
    }
}

#[must_use]
pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[must_use]
pub fn dot(a: V3, b: V3) -> f64 {
    a[1] * b[1] + a[0] * b[0] + a[2] * b[2]
}

#[must_use]
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[must_use]
pub fn basis(d: V3) -> (V3, V3) {
    let c = if d[1].abs() < 0.9 {
        [-d[2], 0.0, d[0]]
    } else {
        [0.0, d[2], -d[1]]
    };
    let e1 = norm(c);
    (e1, cross(d, e1))
}

#[must_use]
pub fn wide(p: [f32; 3]) -> V3 {
    p.map(f64::from)
}

#[must_use]
pub fn narrow(p: V3) -> [f32; 3] {
    p.map(|v| v as f32)
}

pub fn rotate(st: &mut u64, angle: f64, d: V3) -> V3 {
    let g = gauss3(st);
    let k = dot(d, g);
    let pp = norm([g[0] - k * d[0], g[1] - k * d[1], g[2] - k * d[2]]);
    let th = (next(st) * 0.6 + 0.4) * angle;
    let (s, c) = th.sin_cos();
    let v = [
        c * d[0] + s * pp[0],
        c * d[1] + s * pp[1],
        c * d[2] + s * pp[2],
    ];
    let l = len(v);
    if l <= 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        let r = 1.0 / l;
        [r * v[0], r * v[1], r * v[2]]
    }
}

#[must_use]
pub fn max0(v: f32) -> f64 {
    let v = f64::from(v);
    if v <= 0.0 {
        0.0
    } else {
        v
    }
}

use std::f32::consts::{LN_2, TAU};

const TWO_POW_M24: f32 = 1.0 / 16_777_216.0;
const TWO_POW_32: f32 = 4_294_967_296.0;
const TWO_POW_62: f32 = 4_611_686_018_427_387_904.0;
const GRAD_STEP: f32 = 2.0 / 1023.0;

pub type Vec3 = [f32; 3];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Turbulence {
    pub wind: Vec3,
    pub up: Vec3,
    pub strength: f32,
    pub scale: f32,
    pub evolve: f32,
    pub warp: f32,
    pub roughness: f32,
    pub vertical: f32,
    pub octaves: u32,
    pub seed: u32,
}

#[must_use]
pub fn mix32(x: u32) -> u32 {
    let s = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let w = ((s >> ((s >> 28) + 4)) ^ s).wrapping_mul(277_803_737);
    (w >> 22) ^ w
}

#[must_use]
pub fn shuffled(i: u32, n: u32, seed: u32) -> u32 {
    let bits = 32 - n.saturating_sub(1).leading_zeros();
    let mask = 1u32.checked_shl(bits).unwrap_or(0).wrapping_sub(1);
    let s = (bits / 2).max(1);
    let mut x = i;
    loop {
        let mut k = seed;
        for _ in 0..4 {
            k = mix32(k.wrapping_add(0x9E37_79B9));
            x = x.wrapping_mul(k | 1).wrapping_add(k >> 7) & mask;
            x ^= x >> s;
        }
        if x < n.max(1) {
            return x;
        }
    }
}

#[must_use]
pub fn grid_point(id: u32, points: [u32; 3], extent: Vec3, seed: u32) -> Vec3 {
    let [nx, ny, _] = points;
    let n = points.iter().product::<u32>().max(1);
    let i = shuffled(id % n, n, seed);
    let cell = [i % nx, i / nx % ny, i / nx / ny];
    std::array::from_fn(|k| extent[k] * (cell[k] as f32 / (points[k].max(2) - 1) as f32 - 0.5))
}

#[must_use]
pub fn unit_float(x: u32) -> f32 {
    (x >> 8) as f32 * TWO_POW_M24
}

pub fn draw01(st: &mut u32) -> f32 {
    *st = mix32(*st);
    unit_float(*st)
}

pub fn normal_draw(st: &mut u32) -> f32 {
    let u1 = draw01(st);
    let u2 = draw01(st);
    ((u1.max(1e-7).log2() * LN_2) * -2.0).sqrt() * (u2 * TAU).cos()
}

pub fn random_direction(st: &mut u32) -> Vec3 {
    let c = draw01(st) * 2.0 - 1.0;
    let phi = draw01(st) * TAU;
    let s = (1.0 - c * c).max(0.0).sqrt();
    [s * phi.cos(), s * phi.sin(), c]
}

#[must_use]
pub fn normalize(v: Vec3) -> Vec3 {
    let l2 = dot(v, v);
    if l2 > 0.0 {
        scale(v, 1.0 / l2.sqrt())
    } else {
        [0.0; 3]
    }
}

#[must_use]
pub fn perpendicular(d: Vec3) -> Vec3 {
    if d[1].abs() < 0.9 {
        normalize([-d[2], 0.0, d[0]])
    } else {
        normalize([0.0, d[2], -d[1]])
    }
}

#[must_use]
pub fn lattice01(i: i32, salt: u32) -> f32 {
    unit_float(mix32((i as u32).wrapping_mul(668_265_261) ^ salt))
}

#[must_use]
pub fn lattice_noise(x: f32, salt: u32) -> f32 {
    let fl = x.floor();
    let f = x - fl;
    let i = (fl as i32) as u32;
    let a = unit_float(mix32(i.wrapping_mul(668_265_261) ^ salt));
    let b = unit_float(mix32(
        i.wrapping_mul(668_265_261).wrapping_add(668_265_261) ^ salt,
    ));
    (3.0 - (f + f)) * (f * (f * (b - a))) + a
}

#[must_use]
pub fn hash_unit(n: i32, s: u32) -> f32 {
    let h = (n as u32).wrapping_mul(0x9E37_79B1) ^ s;
    let h = (h ^ (h >> 16)).wrapping_mul(0x7FEB_352D);
    let h = (h ^ (h >> 15)).wrapping_mul(0x846C_A68B);
    ((h ^ (h >> 16)) >> 8) as f32 * TWO_POW_M24
}

#[must_use]
pub fn wave_noise1(x: f32, s: u32) -> f32 {
    let fl = x.floor();
    let f = x - fl;
    let i = fl as i32;
    let a = hash_unit(i, s);
    let b = hash_unit(i.wrapping_add(1), s);
    ((f * f) * (3.0 - (f + f))) * (b - a) + a
}

#[must_use]
pub fn gust(p: Vec3, t: f32, wind: Vec3, gust: f32, gust_hz: f32, seed: u32) -> Vec3 {
    let ww = dot(wind, wind);
    if gust <= 0.0 || ww < 1e-8 {
        return wind;
    }
    let s = (t - dot(p, wind) / ww) * gust_hz;
    let n =
        wave_noise1(s, seed ^ 0x6A5D) * 0.65 + wave_noise1(s * 2.7 + 17.0, seed ^ 0x51F3) * 0.35;
    scale(wind, ((gust * 1.8) * (n * 2.0 - 1.0) + 1.0).max(0.0))
}

fn grad(h: u32) -> Vec3 {
    let o = mix32(h);
    [
        (o & 1023) as f32 * GRAD_STEP - 1.0,
        ((o >> 10) & 1023) as f32 * GRAD_STEP - 1.0,
        ((o >> 20) & 1023) as f32 * GRAD_STEP - 1.0,
    ]
}

#[must_use]
pub fn noise_slope(x: Vec3, salt: u32) -> [f32; 4] {
    let fl = [x[0].floor(), x[1].floor(), x[2].floor()];
    let f = [x[0] - fl[0], x[1] - fl[1], x[2] - fl[2]];
    let u = f.map(|f| (f * f * f) * (f * (f * 6.0 - 15.0) + 10.0));
    let du = f.map(|f| ((f * f) * (f * (f - 2.0) + 1.0)) * 30.0);
    let hx0 = ((fl[0] as i32) as u32).wrapping_mul(73_856_093);
    let hy0 = ((fl[1] as i32) as u32).wrapping_mul(19_349_663);
    let hz0 = ((fl[2] as i32) as u32).wrapping_mul(83_492_791);
    let hx1 = hx0.wrapping_add(73_856_093);
    let hy1 = hy0.wrapping_add(19_349_663);
    let hz1 = hz0.wrapping_add(83_492_791);
    let ga = grad(hx0 ^ hy0 ^ hz0 ^ salt);
    let gb = grad(hx1 ^ hy0 ^ hz0 ^ salt);
    let gc = grad(hx0 ^ hy1 ^ hz0 ^ salt);
    let gd = grad(hx1 ^ hy1 ^ hz0 ^ salt);
    let ge = grad(hx0 ^ hy0 ^ hz1 ^ salt);
    let gf = grad(hx1 ^ hy0 ^ hz1 ^ salt);
    let gg = grad(hx0 ^ hy1 ^ hz1 ^ salt);
    let gh = grad(hx1 ^ hy1 ^ hz1 ^ salt);
    let (x0, y0, z0) = (f[0], f[1], f[2]);
    let (x1, y1, z1) = (f[0] - 1.0, f[1] - 1.0, f[2] - 1.0);
    let va = dot([x0, y0, z0], ga);
    let vb = dot([x1, y0, z0], gb);
    let vc = dot([x0, y1, z0], gc);
    let vd = dot([x1, y1, z0], gd);
    let ve = dot([x0, y0, z1], ge);
    let vf = dot([x1, y0, z1], gf);
    let vg = dot([x0, y1, z1], gg);
    let vh = dot([x1, y1, z1], gh);
    let k1 = vb - va;
    let k2 = vc - va;
    let k3 = ve - va;
    let ab = va - vb;
    let k4 = vd + (ab - vc);
    let k5 = vg + ((va - vc) - ve);
    let k6 = vf + (ab - ve);
    let k7 = vh + (((((vc + k1) - vd) + ve) - vf) - vg);
    let value = u[2] * (u[1] * (u[0] * k7))
        + (u[0] * (u[2] * k6)
            + (u[2] * (u[1] * k5)
                + (u[1] * (u[0] * k4) + (u[2] * k3 + (u[1] * k2 + (u[0] * k1 + va))))));
    let (ux, uy, uz) = (u[0], u[1], u[2]);
    let mut g = [0.0f32; 3];
    for (c, out) in g.iter_mut().enumerate() {
        let (a, b, cc, d, e, ff, gg_, h) = (ga[c], gb[c], gc[c], gd[c], ge[c], gf[c], gg[c], gh[c]);
        let m1 = b - a;
        let m2 = cc - a;
        let m3 = e - a;
        let ab_ = a - b;
        let m4 = d + (ab_ - cc);
        let ac = a - cc;
        let m5 = gg_ + (ac - e);
        let m6 = ff + (ab_ - e);
        let m7 = (h - gg_) + ((e - ff) + (m1 + (cc - d)));
        let blend = ux * m1 + a;
        let blend = uy * m2 + blend;
        let blend = uz * m3 + blend;
        let blend = (ux * uy) * m4 + blend;
        let blend = (uy * uz) * m5 + blend;
        let blend = (uz * ux) * m6 + blend;
        *out = (uz * (ux * uy)) * m7 + blend;
    }
    let dx = uz * (uy * k7) + (uz * k6 + (uy * k4 + k1));
    let dy = ux * (uz * k7) + (ux * k4 + (uz * k5 + k2));
    let dz = uy * (ux * k7) + (uy * k5 + (ux * k6 + k3));
    [
        value,
        du[0] * dx + g[0],
        du[1] * dy + g[1],
        du[2] * dz + g[2],
    ]
}

#[must_use]
pub fn rotate(p: Vec3) -> Vec3 {
    [
        (p[0] * 0.492_625 - p[1] * 0.636_498) + p[2] * 0.593_457,
        (p[0] * 0.792_613 + p[1] * 0.609_712) - p[2] * 0.004_012,
        (p[1] * 0.472_358 - p[0] * 0.359_284) + p[2] * 0.804_856,
    ]
}

#[must_use]
pub fn rotate_back(g: Vec3) -> Vec3 {
    [
        (g[0] * 0.492_625 + g[1] * 0.792_613) - g[2] * 0.359_284,
        (g[1] * 0.609_712 - g[0] * 0.636_498) + g[2] * 0.472_358,
        (g[0] * 0.593_457 - g[1] * 0.004_012) + g[2] * 0.804_856,
    ]
}

fn gradient(n: [f32; 4]) -> Vec3 {
    rotate_back([n[1], n[2], n[3]])
}

#[must_use]
pub fn curl_field(p: Vec3, t: f32, seed: u32) -> Vec3 {
    let q = rotate(p);
    let a = gradient(noise_slope(
        [t + q[0], (t * 0.37 + 11.3) + q[1], q[2] + 5.1],
        seed ^ 0x0123_4567,
    ));
    let b = gradient(noise_slope(
        [(t * -0.6 + 3.7) + q[0], t + q[1], q[2] + 2.2],
        seed ^ 0x089A_BCDE,
    ));
    let c = gradient(noise_slope(
        [q[0] + 9.9, (t * 0.45 + 1.3) + q[1], q[2] - t],
        seed ^ 0x05BD_1E99,
    ));
    [c[1] - b[2], a[2] - c[0], b[0] - a[1]]
}

#[must_use]
pub fn turbulence(p: Vec3, t: f32, k: &Turbulence, turb_amp: f32) -> Vec3 {
    if k.strength <= 0.0 || turb_amp <= 0.0 {
        return [0.0; 3];
    }
    let inv = 1.0 / k.scale;
    let mut q = [
        (p[0] - t * k.wind[0]) * inv,
        (p[1] - t * k.wind[1]) * inv,
        (p[2] - t * k.wind[2]) * inv,
    ];
    let te = t * k.evolve;
    if k.warp > 0.0 {
        let w = curl_field(scale(q, 0.37), te * 0.5, k.seed ^ 0x00A1_1CE5);
        q = [
            w[0] * k.warp + q[0],
            w[1] * k.warp + q[1],
            w[2] * k.warp + q[2],
        ];
    }
    let mut sum = [0.0f32; 3];
    let mut norm = 0.0f32;
    let mut amp = 1.0f32;
    let mut f = 1.0f32;
    for o in 0..k.octaves.min(6) {
        let c = curl_field(
            scale(q, f),
            te * f,
            k.seed.wrapping_add(o.wrapping_mul(977)),
        );
        sum = [
            amp * c[0] + sum[0],
            amp * c[1] + sum[1],
            amp * c[2] + sum[2],
        ];
        norm += amp;
        amp *= k.roughness;
        f *= 2.03;
    }
    if k.vertical != 1.0 {
        let d = dot(sum, k.up) * (k.vertical - 1.0);
        sum = [
            k.up[0] * d + sum[0],
            k.up[1] * d + sum[1],
            k.up[2] * d + sum[2],
        ];
    }
    scale(sum, turb_amp * (k.strength * 0.6) / norm.max(1e-6))
}

#[must_use]
pub fn to_fixed(x: f32, scale: f32) -> [u32; 2] {
    let v = (x * scale).round_ties_even().clamp(-TWO_POW_62, TWO_POW_62);
    let m = v.abs();
    let hi = (m * (1.0 / TWO_POW_32)).floor();
    let lo = m - hi * TWO_POW_32;
    let (lo, hi) = (lo as u32, hi as u32);
    if v < 0.0 {
        let lo = (!lo).wrapping_add(1);
        [lo, (!hi).wrapping_add(u32::from(lo == 0))]
    } else {
        [lo, hi]
    }
}

#[must_use]
pub fn from_fixed(v: [u32; 2], scale: f32) -> f32 {
    ((v[1] as i32) as f32 * TWO_POW_32 + v[0] as f32) / scale
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[2] * b[2] + (a[0] * b[0] + a[1] * b[1])
}

fn scale(v: Vec3, s: f32) -> Vec3 {
    [v[0] * s, v[1] * s, v[2] * s]
}

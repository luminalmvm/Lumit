const PHYS_TWO_POW_M24: f32 = 5.9604645e-8;
const PHYS_TWO_POW_32: f32 = 4294967296.0;
const PHYS_TWO_POW_62: f32 = 4611686018427387904.0;
const PHYS_GRAD_STEP: f32 = 0.0019550342;
const PHYS_TAU: f32 = 6.2831855;
const PHYS_LN_2: f32 = 0.6931472;

struct PhysTurbulence {
    wind: vec3<f32>,
    strength: f32,
    up: vec3<f32>,
    scale: f32,
    evolve: f32,
    warp: f32,
    roughness: f32,
    vertical: f32,
    octaves: u32,
    seed: u32,
}

fn phys_mix32(x: u32) -> u32 {
    let s = x * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn phys_unit_float(x: u32) -> f32 {
    return f32(x >> 8u) * PHYS_TWO_POW_M24;
}

fn phys_draw01(st: ptr<function, u32>) -> f32 {
    *st = phys_mix32(*st);
    return phys_unit_float(*st);
}

fn phys_normal_draw(st: ptr<function, u32>) -> f32 {
    let u1 = phys_draw01(st);
    let u2 = phys_draw01(st);
    return sqrt((log2(max(u1, 1e-7)) * PHYS_LN_2) * -2.0) * cos(u2 * PHYS_TAU);
}

fn phys_random_direction(st: ptr<function, u32>) -> vec3<f32> {
    let c = phys_draw01(st) * 2.0 - 1.0;
    let phi = phys_draw01(st) * PHYS_TAU;
    let s = sqrt(max(1.0 - c * c, 0.0));
    return vec3<f32>(s * cos(phi), s * sin(phi), c);
}

fn phys_dot(a: vec3<f32>, b: vec3<f32>) -> f32 {
    return a.z * b.z + (a.x * b.x + a.y * b.y);
}

fn phys_normalize(v: vec3<f32>) -> vec3<f32> {
    let l2 = phys_dot(v, v);
    if (l2 > 0.0) {
        return v * (1.0 / sqrt(l2));
    }
    return vec3<f32>(0.0);
}

fn phys_perpendicular(d: vec3<f32>) -> vec3<f32> {
    if (abs(d.y) < 0.9) {
        return phys_normalize(vec3<f32>(-d.z, 0.0, d.x));
    }
    return phys_normalize(vec3<f32>(0.0, d.z, -d.y));
}

fn phys_lattice01(i: i32, salt: u32) -> f32 {
    return phys_unit_float(phys_mix32((bitcast<u32>(i) * 668265261u) ^ salt));
}

fn phys_lattice_noise(x: f32, salt: u32) -> f32 {
    let fl = floor(x);
    let f = x - fl;
    let i = bitcast<u32>(i32(fl)) * 668265261u;
    let a = phys_unit_float(phys_mix32(i ^ salt));
    let b = phys_unit_float(phys_mix32((i + 668265261u) ^ salt));
    return (3.0 - (f + f)) * (f * (f * (b - a))) + a;
}

fn phys_hash_unit(n: i32, s: u32) -> f32 {
    var h = (bitcast<u32>(n) * 0x9E3779B1u) ^ s;
    h = (h ^ (h >> 16u)) * 0x7FEB352Du;
    h = (h ^ (h >> 15u)) * 0x846CA68Bu;
    return f32((h ^ (h >> 16u)) >> 8u) * PHYS_TWO_POW_M24;
}

fn phys_wave_noise1(x: f32, s: u32) -> f32 {
    let fl = floor(x);
    let f = x - fl;
    let i = i32(fl);
    let a = phys_hash_unit(i, s);
    let b = phys_hash_unit(bitcast<i32>(bitcast<u32>(i) + 1u), s);
    return ((f * f) * (3.0 - (f + f))) * (b - a) + a;
}

fn phys_gust(p: vec3<f32>, t: f32, wind: vec3<f32>, gust: f32, gust_hz: f32, seed: u32) -> vec3<f32> {
    let ww = phys_dot(wind, wind);
    if (gust <= 0.0 || ww < 1e-8) {
        return wind;
    }
    let s = (t - phys_dot(p, wind) / ww) * gust_hz;
    let n = phys_wave_noise1(s, seed ^ 0x6A5Du) * 0.65
        + phys_wave_noise1(s * 2.7 + 17.0, seed ^ 0x51F3u) * 0.35;
    return wind * max((gust * 1.8) * (n * 2.0 - 1.0) + 1.0, 0.0);
}

fn phys_grad(h: u32) -> vec3<f32> {
    let o = phys_mix32(h);
    return vec3<f32>(
        f32(o & 1023u) * PHYS_GRAD_STEP - 1.0,
        f32((o >> 10u) & 1023u) * PHYS_GRAD_STEP - 1.0,
        f32((o >> 20u) & 1023u) * PHYS_GRAD_STEP - 1.0,
    );
}

fn phys_noise_slope(x: vec3<f32>, salt: u32) -> vec4<f32> {
    let fl = floor(x);
    let f = x - fl;
    let u = (f * f * f) * (f * (f * 6.0 - 15.0) + 10.0);
    let du = ((f * f) * (f * (f - 2.0) + 1.0)) * 30.0;
    let ii = bitcast<vec3<u32>>(vec3<i32>(fl));
    let hx0 = ii.x * 73856093u;
    let hy0 = ii.y * 19349663u;
    let hz0 = ii.z * 83492791u;
    let hx1 = hx0 + 73856093u;
    let hy1 = hy0 + 19349663u;
    let hz1 = hz0 + 83492791u;
    let ga = phys_grad(hx0 ^ hy0 ^ hz0 ^ salt);
    let gb = phys_grad(hx1 ^ hy0 ^ hz0 ^ salt);
    let gc = phys_grad(hx0 ^ hy1 ^ hz0 ^ salt);
    let gd = phys_grad(hx1 ^ hy1 ^ hz0 ^ salt);
    let ge = phys_grad(hx0 ^ hy0 ^ hz1 ^ salt);
    let gf = phys_grad(hx1 ^ hy0 ^ hz1 ^ salt);
    let gg = phys_grad(hx0 ^ hy1 ^ hz1 ^ salt);
    let gh = phys_grad(hx1 ^ hy1 ^ hz1 ^ salt);
    let f1 = f - 1.0;
    let va = phys_dot(f, ga);
    let vb = phys_dot(vec3<f32>(f1.x, f.y, f.z), gb);
    let vc = phys_dot(vec3<f32>(f.x, f1.y, f.z), gc);
    let vd = phys_dot(vec3<f32>(f1.x, f1.y, f.z), gd);
    let ve = phys_dot(vec3<f32>(f.x, f.y, f1.z), ge);
    let vf = phys_dot(vec3<f32>(f1.x, f.y, f1.z), gf);
    let vg = phys_dot(vec3<f32>(f.x, f1.y, f1.z), gg);
    let vh = phys_dot(f1, gh);
    let k1 = vb - va;
    let k2 = vc - va;
    let k3 = ve - va;
    let ab = va - vb;
    let k4 = vd + (ab - vc);
    let k5 = vg + ((va - vc) - ve);
    let k6 = vf + (ab - ve);
    let k7 = vh + (((((vc + k1) - vd) + ve) - vf) - vg);
    let value = u.z * (u.y * (u.x * k7))
        + (u.x * (u.z * k6) + (u.z * (u.y * k5) + (u.y * (u.x * k4) + (u.z * k3 + (u.y * k2 + (u.x * k1 + va))))));
    let m1 = gb - ga;
    let m2 = gc - ga;
    let m3 = ge - ga;
    let gab = ga - gb;
    let m4 = gd + (gab - gc);
    let m5 = gg + ((ga - gc) - ge);
    let m6 = gf + (gab - ge);
    let m7 = (gh - gg) + ((ge - gf) + (m1 + (gc - gd)));
    var g = u.x * m1 + ga;
    g = u.y * m2 + g;
    g = u.z * m3 + g;
    g = (u.x * u.y) * m4 + g;
    g = (u.y * u.z) * m5 + g;
    g = (u.z * u.x) * m6 + g;
    g = (u.z * (u.x * u.y)) * m7 + g;
    let d = vec3<f32>(
        u.z * (u.y * k7) + (u.z * k6 + (u.y * k4 + k1)),
        u.x * (u.z * k7) + (u.x * k4 + (u.z * k5 + k2)),
        u.y * (u.x * k7) + (u.y * k5 + (u.x * k6 + k3)),
    );
    return vec4<f32>(value, du * d + g);
}

fn phys_rotate(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        (p.x * 0.492625 - p.y * 0.636498) + p.z * 0.593457,
        (p.x * 0.792613 + p.y * 0.609712) - p.z * 0.004012,
        (p.y * 0.472358 - p.x * 0.359284) + p.z * 0.804856,
    );
}

fn phys_rotate_back(g: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        (g.x * 0.492625 + g.y * 0.792613) - g.z * 0.359284,
        (g.y * 0.609712 - g.x * 0.636498) + g.z * 0.472358,
        (g.x * 0.593457 - g.y * 0.004012) + g.z * 0.804856,
    );
}

fn phys_curl_field(p: vec3<f32>, t: f32, seed: u32) -> vec3<f32> {
    let q = phys_rotate(p);
    let oa = vec3<f32>(t, t * 0.37 + 11.3, 5.1);
    let ob = vec3<f32>(t * -0.6 + 3.7, t, 2.2);
    let oc = vec3<f32>(9.9, t * 0.45 + 1.3, -t);
    var a = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    var c = vec3<f32>(0.0);
    for (var k = 0u; k < 3u; k++) {
        let o = select(select(oc, ob, k == 1u), oa, k == 0u);
        let salt = select(select(0x05BD1E99u, 0x089ABCDEu, k == 1u), 0x01234567u, k == 0u);
        let n = phys_rotate_back(phys_noise_slope(o + q, seed ^ salt).yzw);
        if (k == 0u) {
            a = n;
        } else if (k == 1u) {
            b = n;
        } else {
            c = n;
        }
    }
    return vec3<f32>(c.y - b.z, a.z - c.x, b.x - a.y);
}

fn phys_turbulence(p: vec3<f32>, t: f32, k: PhysTurbulence, turb_amp: f32) -> vec3<f32> {
    if (k.strength <= 0.0 || turb_amp <= 0.0) {
        return vec3<f32>(0.0);
    }
    let inv = 1.0 / k.scale;
    var q = (p - t * k.wind) * inv;
    let te = t * k.evolve;
    if (k.warp > 0.0) {
        q = phys_curl_field(q * 0.37, te * 0.5, k.seed ^ 0x00A11CE5u) * k.warp + q;
    }
    var sum = vec3<f32>(0.0);
    var norm = 0.0;
    var amp = 1.0;
    var f = 1.0;
    let octaves = min(k.octaves, 6u);
    for (var o = 0u; o < octaves; o++) {
        let c = phys_curl_field(q * f, te * f, k.seed + o * 977u);
        sum = amp * c + sum;
        norm += amp;
        amp *= k.roughness;
        f *= 2.03;
    }
    if (k.vertical != 1.0) {
        let d = phys_dot(sum, k.up) * (k.vertical - 1.0);
        sum = k.up * d + sum;
    }
    return sum * (turb_amp * (k.strength * 0.6) / max(norm, 1e-6));
}

fn phys_to_fixed(x: f32, scale: f32) -> vec2<u32> {
    let v = clamp(round(x * scale), -PHYS_TWO_POW_62, PHYS_TWO_POW_62);
    let m = abs(v);
    let hi = floor(m * (1.0 / PHYS_TWO_POW_32));
    let lo = m - hi * PHYS_TWO_POW_32;
    let l = u32(lo);
    let h = u32(hi);
    if (v < 0.0) {
        let nl = ~l + 1u;
        return vec2<u32>(nl, ~h + select(0u, 1u, nl == 0u));
    }
    return vec2<u32>(l, h);
}

fn phys_from_fixed(v: vec2<u32>, scale: f32) -> f32 {
    return (f32(bitcast<i32>(v.y)) * PHYS_TWO_POW_32 + f32(v.x)) / scale;
}

const PHYS_PLATE_SHAPES: f32 = 16.0;

struct PhysPlate {
    ta: vec3<f32>,
    tb: vec3<f32>,
    drift: vec3<f32>,
}

struct PhysFlight {
    v: vec3<f32>,
    push: vec3<f32>,
    n: u32,
    om: u32,
}

fn phys_plate_r(id: u32, k: u32) -> f32 {
    return phys_unit_float(phys_mix32(id * 0x9E3779B9u + k * 0x85EBCA6Bu));
}

fn phys_plate_shape(id: u32) -> u32 {
    return u32(min(phys_plate_r(id, 10u) * PHYS_PLATE_SHAPES, PHYS_PLATE_SHAPES - 1.0));
}

fn phys_plate_at(id: u32, t: f32, up: vec3<f32>, spin: f32, flutter: f32, glint: f32, glide: f32) -> PhysPlate {
    var a = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(up.z) < 0.9) {
        a = vec3<f32>(0.0, 0.0, 1.0);
    }
    let e0 = phys_normalize(cross(up, a));
    let p0 = fract(phys_plate_r(id, 3u) + t * ((phys_plate_r(id, 4u) - 0.5) * 0.25)) * PHYS_TAU;
    let e1 = e0 * cos(p0) + cross(e0, up) * sin(p0);
    let e2 = cross(e1, up);
    let psi = fract(phys_plate_r(id, 5u) + t * ((phys_plate_r(id, 2u) * 0.8 + 0.6) * spin)) * PHYS_TAU;
    let tumbling = phys_plate_r(id, 1u) < glint;
    var th = psi;
    if (!tumbling) {
        th = sin(psi) * (((phys_plate_r(id, 6u) * 0.45 + 0.55) * flutter) * 1.25);
    }
    let nn = up * cos(th) + e2 * sin(th);
    let ga = fract(phys_plate_r(id, 7u) + t * (((phys_plate_r(id, 8u) - 0.5) * 1.6) * spin)) * PHYS_TAU;
    let ta = e1 * cos(ga) + cross(nn, e1) * sin(ga);
    let gl = (phys_plate_r(id, 9u) * 0.8 + 0.6) * glide;
    var drift = e2 * (gl * 0.7);
    if (!tumbling) {
        drift = e2 * (gl * cos(psi)) - up * ((sin(th) * sin(th) - 0.35) * (gl * 0.6));
    }
    return PhysPlate(ta, cross(nn, ta), drift);
}

fn phys_plate_tangent(n: vec3<f32>) -> vec3<f32> {
    var w = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(n.y) < 0.9) {
        w = vec3<f32>(0.0, 1.0, 0.0);
    }
    return phys_normalize(cross(w, n));
}

fn phys_unfold_normal(w: u32) -> vec3<f32> {
    var x = f32(w >> 16u) * 3.05180438e-5 - 1.0;
    var y = f32(w & 65535u) * 3.05180438e-5 - 1.0;
    let z = (1.0 - abs(x)) - abs(y);
    if (z < 0.0) {
        let ox = x;
        x = select(-(1.0 - abs(y)), 1.0 - abs(y), ox >= 0.0);
        y = select(-(1.0 - abs(ox)), 1.0 - abs(ox), y >= 0.0);
    }
    return phys_normalize(vec3<f32>(x, y, z));
}

fn phys_fold_normal(n: vec3<f32>) -> u32 {
    let s = 1.0 / max(abs(n.x) + abs(n.y) + abs(n.z), 1e-20);
    var x = n.x * s;
    var y = n.y * s;
    if (n.z < 0.0) {
        let ox = x;
        x = select(-(1.0 - abs(y)), 1.0 - abs(y), ox >= 0.0);
        y = select(-(1.0 - abs(ox)), 1.0 - abs(ox), y >= 0.0);
    }
    let qx = u32(clamp((x * 0.5 + 0.5) * 65535.0 + 0.5, 0.0, 65535.0));
    let qy = u32(clamp((y * 0.5 + 0.5) * 65535.0 + 0.5, 0.0, 65535.0));
    return (qx << 16u) | qy;
}

fn phys_spin_unpack(w: u32, n: vec3<f32>) -> vec3<f32> {
    let t1 = phys_plate_tangent(n);
    let a = f32(i32((w >> 16u) & 32767u) - 16384) * 0.0366233289;
    let b = f32(i32(w & 65535u) - 32768) * 0.0183111057;
    return t1 * a + cross(n, t1) * b;
}

fn phys_spin_pack(om: vec3<f32>, n: vec3<f32>) -> u32 {
    let t1 = phys_plate_tangent(n);
    let a = i32(round(clamp(phys_dot(om, t1) / 600.0, -1.0, 1.0) * 16383.0));
    let b = i32(round(clamp(phys_dot(om, cross(n, t1)) / 600.0, -1.0, 1.0) * 32767.0));
    return ((bitcast<u32>(a << 16u) & 0x7FFF0000u) | (bitcast<u32>(b) & 65535u)) ^ 0xC0008000u;
}

fn phys_plate_flight(n0: vec3<f32>, om0: vec3<f32>, diam: f32, v0: vec3<f32>, u: vec3<f32>, g: vec3<f32>, kb: f32, h: f32, rho: f32, gsm: f32) -> PhysFlight {
    var n = n0;
    var om = om0;
    var v = v0;
    let r = diam * 0.5;
    let q = r * 1.57079637;
    let m = r * (r * ((max(gsm, 0.1) * 0.001) * 3.14159274));
    let ma = r * (r * ((rho * 2.66666675) * r));
    let inertia = r * (r * (r * (r * ((rho * 0.355555564) * r)))) + r * (r * (m * 0.25));
    let w0 = v - u;
    let steps = min(i32(trunc((h * sqrt((ma * max(phys_dot(w0, w0), 0.01)) / inertia + 1e-6)) * 4.0)), 15);
    let hh = h / f32(steps + 1);
    let kr = hh * (q * (r * (r * (r * ((rho * 3.14159274) * r)))));
    let kr0 = 3e-6 / (r * r);
    var push = vec3<f32>(0.0);
    for (var i = 0; i <= steps; i++) {
        let w = v - u;
        let ww = sqrt(phys_dot(w, w));
        let wn = phys_dot(n, w);
        let wt = w - n * wn;
        let lt = sqrt(phys_dot(wt, wt));
        var e = phys_plate_tangent(n);
        if (lt >= 1e-7) {
            e = wt * (1.0 / lt);
        }
        let b = cross(e, n);
        let we = phys_dot(w, e);
        var cp = 0.0;
        var cd = 1.4;
        if (ww > 1e-7) {
            cp = (wn * ((r * -1.2) * we)) / ww;
            cd = 1.4 - ((we * we) - (wn * wn)) / (ww * ww);
        }
        let ob0 = phys_dot(om, b);
        let lift = q * (rho * ((r * (r * 3.14159274)) * ob0 + cp));
        let k = ww * (((rho * 0.318309873) * r) * q) * cd;
        let oxn = cross(om, n);
        let mass = hh * (kb * m + k) + m;
        let p = hh * ((g * m + (n * we - e * wn) * lift) - ma * (oxn * wn + n * phys_dot(oxn, w))) + (w * m + n * (ma * wn));
        let pn = phys_dot(n, p) * (ma / (ma + mass));
        v = (p - n * pn) * (1.0 / mass) + u;
        push = (v - u) * (hh * k) + push;
        let ob = (ob0 + (hh * (wn * (we * -ma))) / inertia) / ((kr * (abs(ob0) * 0.2 + kr0)) / inertia + 1.0);
        let oe0 = phys_dot(om, e);
        let oe = oe0 / ((kr * (abs(oe0) * 0.2 + kr0)) / inertia + 1.0);
        om = b * ob + e * oe;
        let lo = sqrt(phys_dot(om, om));
        if (lo > 1e-6) {
            let ang = hh * lo;
            let kk = om * (1.0 / lo);
            n = phys_normalize(n * cos(ang) + cross(kk, n) * sin(ang));
            om = om - n * phys_dot(om, n);
        }
    }
    return PhysFlight(v, push, phys_fold_normal(n), phys_spin_pack(om, n));
}

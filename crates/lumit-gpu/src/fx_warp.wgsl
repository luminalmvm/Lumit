// Warp (docs/08-EFFECTS.md §3.56): the fourteen bend presets, one kernel.
// Mirrors lumit_core::fx::cpu::warp op-for-op (§1.6: the CPU is the oracle).
//
// The frame is normalised to -1..1 on each axis, the chosen style moves the
// sample there, the two perspective tapers act on the style's output, and the
// DIFFERENCE is carried back to pixels — which is what makes Bend 0 the
// bit-exact identity rather than a rebuilt coordinate a rounding away from one.
//
// Mix 0 and Bend 0 with both distortions 0 are the bit-exact identity.

struct Params {
    bend: f32,           // -1..1
    h_distort: f32,      // ±0.9
    v_distort: f32,      // ±0.9
    mix_amt: f32,        // 0..1, blended against the unprocessed input
    style: u32,          // 0..12, docs/08 §3.56's table order
    matte_on: f32,       // 1 = the matte scales Bend and both distortions
    edge: u32,
    framed: u32,
    frame: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

// The Matte (docs/08 §2.6), bound for every kernel on this layout and
// read only under `matte_on` — bound to `src` when there is none, since a
// texture binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;

// This pixel's matte strength (== cpu::matte_strength): premultiplied Rec. 709
// luma, clamped. The Channel pick and Invert already happened, once, at the
// seam (fx_matte_prepare.wgsl).
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

const PI: f32 = 3.1415927;

fn edge_idx(i: i32, len: i32) -> i32 {
    if (i >= 0 && i < len) {
        return i;
    }
    if (p.edge == 1u) {
        return clamp(i, 0, len - 1);
    }
    if (p.edge == 2u) {
        var m = i;
        if (m < 0) {
            m = -m;
        } else {
            m = 2 * (len - 1) - m;
        }
        return clamp(m, 0, len - 1);
    }
    return -1;
}

// == cpu::bilinear_edge.
fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let xi = edge_idx(x, size.x);
    let yi = edge_idx(y, size.y);
    let c = clamp(vec2<i32>(xi, yi), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(textureLoad(src, c, 0), vec4<f32>(0.0), xi < 0 || yi < 0);
}

fn bilinear_edge(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    var c00: vec4<f32>;
    var c10: vec4<f32>;
    var c01: vec4<f32>;
    var c11: vec4<f32>;
    if (x0i >= 0 && y0i >= 0 && x0i < size.x - 1 && y0i < size.y - 1) {
        c00 = textureLoad(src, vec2<i32>(x0i, y0i), 0);
        c10 = textureLoad(src, vec2<i32>(x0i + 1, y0i), 0);
        c01 = textureLoad(src, vec2<i32>(x0i, y0i + 1), 0);
        c11 = textureLoad(src, vec2<i32>(x0i + 1, y0i + 1), 0);
    } else {
        c00 = tap(x0i, y0i, size);
        c10 = tap(x0i + 1, y0i, size);
        c01 = tap(x0i, y0i + 1, size);
        c11 = tap(x0i + 1, y0i + 1, size);
    }
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

// == cpu::warp_style. Each map is written so that a == 0 returns its argument
// untouched, which is what makes Bend 0 the identity for every style.
// `ar` is the frame's aspect ratio and is read by TWIST AND FISHEYE LENS: both
// happen in a space where both axes measure the same thing. Every other style is
// deliberately elliptical (docs/08 §3.56's second note).
fn warp_style(style: u32, u: f32, v: f32, a: f32, ar: f32) -> vec2<f32> {
    if (a == 0.0) {
        return vec2<f32>(u, v);
    }
    let d = 1.0 - u * u;
    let e = 1.0 - v * v;
    if (style == 1u) {
        return vec2<f32>(u, v + a * d * (1.0 - v) * 0.5);
    }
    if (style == 2u) {
        return vec2<f32>(u, v + a * d * (1.0 + v) * 0.5);
    }
    // The coefficient is SUBTRACTED in styles 3, 4, 7, 9 and 10: this is a
    // gather, so pulling the sample inward is what makes the picture swell
    // outward, and a positive Bend has to do what the style's name promises.
    if (style == 3u) {
        return vec2<f32>(u, v * (1.0 - a * d));
    }
    if (style == 4u) {
        return vec2<f32>(u * (1.0 - a * e * 0.5), v * (1.0 - a * d * 0.5));
    }
    if (style == 5u) {
        return vec2<f32>(u, v + a * 0.35 * sin(PI * u));
    }
    if (style == 6u) {
        return vec2<f32>(u, v - a * 0.35 * v * sin(PI * u));
    }
    if (style == 7u) {
        return vec2<f32>(u * (1.0 - a * e * 0.5), v);
    }
    if (style == 8u) {
        return vec2<f32>(u, v + a * (u + 1.0) * 0.5);
    }
    if (style == 9u) {
        let rho = min(sqrt(u * u + v * v), 1.0);
        let k = 1.0 - a * (1.0 - rho * rho) * 0.6;
        return vec2<f32>(u * k, v * k);
    }
    if (style == 10u) {
        let rho = min(sqrt(u * u + v * v), 1.0);
        let k = 1.0 - a * (1.0 - rho) * 0.6;
        return vec2<f32>(u * k, v * k);
    }
    if (style == 11u) {
        return vec2<f32>(u, v * (1.0 + a * e));
    }
    if (style == 12u) {
        let x = u * ar;
        let phi = a * PI * 0.5 * v;
        let sn = sin(phi);
        let cs = cos(phi);
        let rx = x * cs + v * sn;
        // The horizontal component is carried back as a DIFFERENCE, so that a
        // zero angle returns u to the bit rather than u*ar/ar.
        return vec2<f32>(u + (rx - x) / ar, -x * sn + v * cs);
    }
    if (style == 13u) {
        let t = abs(a) * 4.0;
        let x = u * ar;
        let rho = min(sqrt(x * x + v * v) / sqrt(ar * ar + 1.0), 1.0);
        if (t < 1e-4 || rho <= 0.0) {
            return vec2<f32>(u, v);
        }
        let theta = atan(t);
        var k = atan(t * rho) / (theta * rho);
        if (a > 0.0) {
            k = tan(theta * rho) / (tan(theta) * rho);
        }
        return vec2<f32>(u * k, v * k);
    }
    return vec2<f32>(u, v + a * d);
}

fn source(px: f32, py: f32, half: vec2<f32>, k: f32) -> vec2<f32> {
    let u = (px - p.frame.x) / half.x - 1.0;
    let v = (py - p.frame.y) / half.y - 1.0;
    let m = warp_style(p.style, u, v, p.bend * k, half.x / half.y);
    // Both tapers are taken from the style's output, so neither feeds the other.
    let nearest = select(-1e30, 0.1, p.style == 13u || p.framed == 1u);
    let du = m.x / max(1.0 + p.v_distort * k * m.y, nearest);
    let dv = m.y / max(1.0 + p.h_distort * k * m.x, nearest);
    return vec2<f32>(px + (du - u) * half.x, py + (dv - v) * half.y);
}

// == cpu::spread_tap.
fn spread_tap(at: vec2<f32>, jx: vec2<f32>, jy: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    let a = jx.x * jx.x + jy.x * jy.x;
    let b = jx.x * jx.y + jy.x * jy.y;
    let c = jx.y * jx.y + jy.y * jy.y;
    let mid = (a + c) * 0.5;
    let lean = (a - c) * 0.5;
    let root = sqrt(lean * lean + b * b);
    if (!(mid + root > 1.44 && mid <= 1e9)) {
        return bilinear_edge(at.x, at.y, size);
    }
    var e = vec2<f32>(b, root - lean);
    if (root < 0.02 * mid) {
        e = jx;
    } else if (lean >= 0.0) {
        e = vec2<f32>(root + lean, b);
    }
    e = e / sqrt(e.x * e.x + e.y * e.y);
    let long = sqrt(mid + root - 1.44);
    let short = sqrt(max(mid - root - 1.44, 0.0));
    let off = max(-at, at - vec2<f32>(size));
    if (p.edge == 0u && max(off.x, off.y) > (long + short) * 0.5 + 1.0) {
        return vec4<f32>(0.0);
    }
    let n = select(1.0, clamp(ceil(short / 1.2), 2.0, 4.0), short > 0.0);
    let m = clamp(ceil(long / 1.2), 2.0, floor(16.0 / n));
    var sum = vec4<f32>(0.0);
    for (var j = 0.0; j < n; j = j + 1.0) {
        let v = ((j + 0.5) / n - 0.5) * short;
        for (var i = 0.0; i < m; i = i + 1.0) {
            let u = ((i + 0.5) / m - 0.5) * long;
            sum = sum + bilinear_edge(at.x + e.x * u - e.y * v, at.y + e.y * u + e.x * v, size);
        }
    }
    return sum / (n * m);
}

@compute @workgroup_size(8, 8)
fn warp(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let half = p.frame.zw * 0.5;
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    // The matte scales Bend and both distortions per pixel
    // (== cpu::warp_matted).
    var k = 1.0;
    if (p.matte_on != 0.0) {
        k = matte_k(xy);
    }
    let at = source(px, py, half, k);
    let v = spread_tap(at, source(px + 1.0, py, half, k) - at, source(px, py + 1.0, half, k) - at, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

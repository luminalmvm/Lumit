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

// == cpu::bilinear_edge; the tap never loads out of bounds
// (docs/08 §3.50's note).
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
    let c00 = tap(x0i, y0i, size);
    let c10 = tap(x0i + 1, y0i, size);
    let c01 = tap(x0i, y0i + 1, size);
    let c11 = tap(x0i + 1, y0i + 1, size);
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

@compute @workgroup_size(8, 8)
fn warp(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let half_w = p.frame.z * 0.5;
    let half_h = p.frame.w * 0.5;
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let u = (px - p.frame.x) / half_w - 1.0;
    let v = (py - p.frame.y) / half_h - 1.0;
    // The matte scales Bend and both distortions per pixel
    // (== cpu::warp_matted).
    var k = 1.0;
    if (p.matte_on != 0.0) {
        k = matte_k(xy);
    }
    let m = warp_style(p.style, u, v, p.bend * k, half_w / half_h);
    // Both tapers are taken from the style's output, so neither feeds the other.
    let nearest = select(-1e30, 0.1, p.style == 13u || p.framed == 1u);
    let du = m.x / max(1.0 + p.v_distort * k * m.y, nearest);
    let dv = m.y / max(1.0 + p.h_distort * k * m.x, nearest);
    let sx = px + (du - u) * half_w;
    let sy = py + (dv - v) * half_h;
    let val = bilinear_edge(sx, sy, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + val * p.mix_amt);
}

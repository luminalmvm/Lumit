// Gradient (docs/08-EFFECTS.md §3.35): a linear, radial or angle ramp of two to five
// colours, with scatter. Mirrors lumit_core::fx::cpu::gradient op-for-op (§1.6: the CPU is
// the oracle).
//
// A generator: it replaces the frame edge to edge and writes opaque alpha, so
// nothing of the input's colour is read and there is nothing to unpremultiply.
// Both reciprocals arrive precomputed and floored from `Gradient::packed`, so
// nothing divides per pixel and a zero-length axis collapses the ramp to one
// flat colour rather than faulting. Interpolation is in the working space (scene-linear,
// §2.1). Mix 0 is the bit-exact identity.

struct Params {
    start_axis: vec4<f32>,  // xy = start (raster px), zw = end − start
    c0: vec4<f32>,          // start colour, straight alpha
    c1: vec4<f32>,
    inv_len2: f32,          // 1 ÷ |axis|², floored
    inv_len: f32,           // 1 ÷ |axis|, floored
    scatter: f32,           // 0..1 dither of t
    mix_amt: f32,           // 0..1, blended against the unprocessed input
    seed: u32,
    shape: u32,             // 0 linear, 1 radial, 2 angle
    clip_to_alpha: u32,     // 1 = clip to the layer's coverage, keep its alpha
    mids: u32,              // colours in between in use, 0..3
    mid: array<vec4<f32>, 3>, // rgb, w = place along the ramp
    shape_k: vec4<f32>,     // x = where an angle ramp begins, radians; yzw = focal point
    mid_alpha: vec4<f32>,   // xyz = each colour in between's alpha; w = 1 display, 2 OKLab, 3 OKLCh
    origin: vec4<i32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var box: texture_2d<f32>;

struct Aim {
    start: vec2<f32>,
    axis: vec2<f32>,
    inv_len2: f32,
    inv_len: f32,
};

fn aim(size: vec2<i32>) -> Aim {
    if (p.origin.z == 0) {
        return Aim(p.start_axis.xy, p.start_axis.zw, p.inv_len2, p.inv_len);
    }
    var lo = vec2<f32>(0.0);
    var hi = vec2<f32>(size);
    let near = textureLoad(box, vec2<i32>(0, 0), 0);
    let past = textureLoad(box, vec2<i32>(1, 0), 0);
    if (near.x >= 0.0) {
        lo = vec2<f32>(near.x * 1024.0 + near.y, near.z * 1024.0 + near.w);
        hi = vec2<f32>(past.x * 1024.0 + past.y, past.z * 1024.0 + past.w);
    }
    let span = hi - lo;
    let middle = lo + span * 0.5;
    let dir = p.start_axis.xy;
    var start = middle;
    var axis = vec2<f32>(length(span) * 0.5 * p.start_axis.z, 0.0);
    if (p.shape != 1u) {
        let reach = dot(abs(dir), span) * 0.5 * p.start_axis.z;
        start = middle - dir * reach;
        axis = dir * reach * 2.0;
    }
    let len2 = max(dot(axis, axis), 1e-6);
    return Aim(start, axis, 1.0 / len2, 1.0 / sqrt(len2));
}

// A 32-bit avalanche mixer (== lumit_core::fx::splitmix32, identical wrapping
// u32 ops in the same order — exact on every GPU, so CPU and GPU agree on the
// integer hash bit-for-bit).
fn splitmix32(xin: u32) -> u32 {
    var x = xin;
    x = x + 0x9e3779b9u;
    x = x ^ (x >> 16u);
    x = x * 0x21f0aaadu;
    x = x ^ (x >> 15u);
    x = x * 0x735a2d97u;
    x = x ^ (x >> 15u);
    return x;
}

// == lumit_core::fx::noise::hash01, same fold order; bitcast (not a value
// conversion) matches Rust's same-width `as u32` reinterpretation exactly.
fn hash01(channel: u32, x: i32, y: i32, z: i32) -> f32 {
    var h = p.seed;
    h = splitmix32(h ^ channel);
    h = splitmix32(h ^ bitcast<u32>(x));
    h = splitmix32(h ^ bitcast<u32>(y));
    h = splitmix32(h ^ bitcast<u32>(z));
    return f32(h >> 8u) / 16777216.0;
}

// == lumit_core::fx::cpu::gradient's display_value and linear_value, on the
// colour only, and only in a comp that blends in display.
fn shown(c: vec4<f32>) -> vec4<f32> {
    if (p.mid_alpha.w < 0.5 || p.mid_alpha.w > 1.5) {
        return c;
    }
    let hi = 1.055 * pow(max(c.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(hi, c.rgb * 12.92, c.rgb <= vec3<f32>(0.0031308)), c.a);
}

fn back(c: vec4<f32>) -> vec4<f32> {
    if (p.mid_alpha.w < 0.5 || p.mid_alpha.w > 1.5) {
        return c;
    }
    let hi = pow((max(c.rgb, vec3<f32>(0.0)) + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(hi, c.rgb / 12.92, c.rgb <= vec3<f32>(0.04045)), c.a);
}

fn between(a: vec4<f32>, b: vec4<f32>, f: f32) -> vec4<f32> {
    if (p.mid_alpha.w > 1.5) {
        let mode = select(0.0, 1.0, p.mid_alpha.w > 2.5);
        return vec4<f32>(mix_colour(a.rgb, b.rgb, f, mode), a.a + (b.a - a.a) * f);
    }
    return back(a + (b - a) * f);
}

fn ramp(t: f32) -> vec4<f32> {
    var at = 0.0;
    var prev = shown(p.c0);
    for (var k = 0u; k < min(p.mids, 3u); k = k + 1u) {
        let m = p.mid[k];
        let to = shown(vec4<f32>(m.rgb, p.mid_alpha[k]));
        if (t <= m.w) {
            var f = 1.0;
            if (m.w > at) {
                f = (t - at) / (m.w - at);
            }
            return between(prev, to, f);
        }
        at = m.w;
        prev = to;
    }
    var f = 1.0;
    if (at < 1.0) {
        f = (t - at) / (1.0 - at);
    }
    return between(prev, shown(p.c1), f);
}

@compute @workgroup_size(8, 8)
fn gradient(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let to = aim(size);
    let dx = f32(xy.x) + 0.5 - to.start.x;
    let dy = f32(xy.y) + 0.5 - to.start.y;
    var t: f32;
    if (p.shape == 1u && p.shape_k.y == 0.0 && p.shape_k.z == 0.0) {
        t = sqrt(dx * dx + dy * dy) * to.inv_len;
    } else if (p.shape == 1u) {
        // == cpu::gradient: the share of the way from the off-centre centre
        // through the pixel to the outer edge.
        let ex = dx - p.shape_k.y;
        let ey = dy - p.shape_k.z;
        let a = ex * ex + ey * ey;
        let b = p.shape_k.y * ex + p.shape_k.z * ey;
        let reach = sqrt(b * b - a * p.shape_k.w) - b;
        t = 0.0;
        if (reach > 0.0) {
            t = a / reach;
        }
    } else if (p.shape == 2u) {
        // y grows downwards, so a growing angle turns clockwise.
        let turns = (atan2(dy, select(dx, 1.0, dx == 0.0 && dy == 0.0)) - p.shape_k.x) / 6.2831855;
        t = turns - floor(turns);
    } else {
        t = (dx * to.axis.x + dy * to.axis.y) * to.inv_len2;
    }
    if (p.scatter > 0.0) {
        t = t + (hash01(0u, xy.x - p.origin.x, xy.y - p.origin.y, 0) - 0.5) * p.scatter;
    }
    let tc = clamp(t, 0.0, 1.0);
    // Clipped to alpha (== cpu::gradient): `ramp · a` is the
    // premultiplied form of "this ramp at this coverage", and the layer's own
    // alpha is then left exactly as it was — the whole difference between the
    // Gradient overlay style and the generator this kernel also serves.
    let r = ramp(tc);
    var cover = 1.0;
    var outa = o.a * (1.0 - p.mix_amt) + r.a * p.mix_amt;
    var under = 0.0;
    if (p.clip_to_alpha != 0u) {
        cover = o.a;
        outa = o.a;
        under = 1.0 - r.a;
    }
    // == cpu::gradient: a clear part of the ramp shows the layer inside it,
    // nothing on the whole frame.
    var g = r.rgb * r.a * cover;
    if (under > 0.0) {
        g = g + o.rgb * under;
    }
    let outv = o.rgb * (1.0 - p.mix_amt) + g * p.mix_amt;
    textureStore(dst, xy, vec4<f32>(outv, outa));
}

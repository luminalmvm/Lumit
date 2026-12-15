// Radial blur — Blur's Radial mode (docs/08-EFFECTS.md §3.8, schema status
// note). Mirrors lumit_core::fx::cpu::blur_radial op-for-op (§1.6: the CPU
// is the oracle). Spin samples along an arc about Centre, Zoom along a ray
// through it; both reduce to one linear scale of d = pos − centre — Zoom
// along d itself (an exact ray sample), Spin along its perpendicular (the
// first-order/tangent approximation to the true arc) — so the kernel never
// divides and never calls a runtime trig function: every tap collapses to
// exactly `pos` at Centre, with no epsilon guard needed.

struct Params {
    centre: vec2<f32>, // raster px (px@comp, already scaled)
    amount: f32,        // peak tap spread, raster px, at the farthest corner
    taps: i32,          // == cpu::radial_blur_taps(amount)
    kind: u32,          // 1 = Spin (tangent), 0 = Zoom (radial), 2 = Rays
    edge: u32,          // 0 transparent, 1 repeat, 2 mirror
    mix_amt: f32,       // 0..1, blended against the unprocessed input
    matte_on: f32,     // 1 = the matte drives the control below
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

// Resolve a tap index under the edge policy; -1 means transparent (no tap).
// == fx_dirblur.wgsl's edge_idx and cpu::edge_index.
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

// Edge-policy bilinear at continuous pixel-centre coordinates
// (== cpu::bilinear_edge, same arithmetic order).
fn bilinear_edge(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    var a = vec2<i32>(x0i, y0i);
    var b = a + 1;
    if (p.edge == 1u) {
        a = clamp(a, vec2<i32>(0), size - 1);
        b = clamp(b, vec2<i32>(0), size - 1);
    } else {
        a = vec2<i32>(edge_idx(a.x, size.x), edge_idx(a.y, size.y));
        b = vec2<i32>(edge_idx(b.x, size.x), edge_idx(b.y, size.y));
    }
    let lo = max(a, vec2<i32>(0));
    let hi = max(b, vec2<i32>(0));
    let zero = vec4<f32>(0.0);
    let c00 = select(textureLoad(src, lo, 0), zero, a.x < 0 || a.y < 0);
    let c10 = select(textureLoad(src, vec2<i32>(hi.x, lo.y), 0), zero, b.x < 0 || a.y < 0);
    let c01 = select(textureLoad(src, vec2<i32>(lo.x, hi.y), 0), zero, a.x < 0 || b.y < 0);
    let c11 = select(textureLoad(src, hi, 0), zero, b.x < 0 || b.y < 0);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

@compute @workgroup_size(8, 8)
fn radial_blur(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let fsize = vec2<f32>(size);
    let centre = p.centre;
    let diag = sqrt(fsize.x * fsize.x + fsize.y * fsize.y);
    var k = 0.0;
    if (diag > 0.0) {
        k = p.amount / (0.5 * diag);
    }
    // The matte scales Amount per pixel: a shorter sweep, the same
    // taps (== cpu::blur_radial_matted).
    if (p.matte_on != 0.0) {
        k = k * matte_k(xy);
    }
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let d = pos - centre;
    var step = d;
    if (p.kind == 1u) {
        step = vec2<f32>(-d.y, d.x);
    }
    let nf = f32(p.taps);
    var acc = vec4<f32>(0.0);
    // Rays read back towards Centre, the nearer the more, and stop there
    // (== effects::radial_blur::rays).
    if (p.kind == 2u) {
        let reach = min(k, 1.0);
        var total = 0.0;
        for (var t = 0; t < p.taps; t++) {
            let u = (f32(t) + 0.5) / nf;
            let weight = (1.0 - u) * (1.0 - u);
            acc += bilinear_edge(pos.x - u * reach * d.x, pos.y - u * reach * d.y, size) * weight;
            total += weight;
        }
        textureStore(dst, xy, mix(textureLoad(src, xy, 0), acc / total, p.mix_amt));
        return;
    }
    for (var t = 0; t < p.taps; t++) {
        let tt = (f32(t) + 0.5) / nf - 0.5;
        acc += bilinear_edge(pos.x + tt * k * step.x, pos.y + tt * k * step.y, size);
    }
    let o = textureLoad(src, xy, 0);
    let v = acc / nf;
    textureStore(dst, xy, mix(o, v, p.mix_amt));
}

// Chromatic aberration (docs/08-EFFECTS.md §3.15). Mirrors
// lumit_core::fx::optics::fringe::apply_cpu op-for-op.

struct Params {
    taps: array<vec4<f32>, 64>,
    count: u32,
    amount: f32,
    mix_amt: f32,
    matte_on: f32,
    falloff: f32,
    centre: f32,
    _pad0: f32,
    _pad1: f32,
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

// Clamp-addressed bilinear sample at continuous pixel-centre coordinates
// (== cpu::bilinear / fx_rgbsplit.wgsl's own copy, same arithmetic order).
fn bilinear(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    let fx = sx - 0.5;
    let fy = sy - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let x0i = i32(x0);
    let y0i = i32(y0);
    let c00 = textureLoad(
        src, vec2<i32>(clamp(x0i, 0, size.x - 1), clamp(y0i, 0, size.y - 1)), 0);
    let c10 = textureLoad(
        src, vec2<i32>(clamp(x0i + 1, 0, size.x - 1), clamp(y0i, 0, size.y - 1)), 0);
    let c01 = textureLoad(
        src, vec2<i32>(clamp(x0i, 0, size.x - 1), clamp(y0i + 1, 0, size.y - 1)), 0);
    let c11 = textureLoad(
        src, vec2<i32>(clamp(x0i + 1, 0, size.x - 1), clamp(y0i + 1, 0, size.y - 1)), 0);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

fn field_scale(r: f32) -> f32 {
    if (p.falloff == 1.0 && p.centre == 0.0) {
        return 1.0;
    }
    if (r <= p.centre) {
        return 0.0;
    }
    return pow((r - p.centre) / (1.0 - p.centre), p.falloff) / r;
}

@compute @workgroup_size(8, 8)
fn chromatic_aberration(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let fsize = p.frame.zw;
    let half = 0.5 * sqrt(fsize.x * fsize.x + fsize.y * fsize.y);
    let k = p.amount / half;
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let d = pos - p.frame.xy - fsize * 0.5;
    var off = d * (k * field_scale(sqrt(d.x * d.x + d.y * d.y) / half));
    if (p.matte_on != 0.0) {
        off = off * matte_k(xy);
    }
    var acc = vec3<f32>(0.0);
    for (var i = 0u; i < min(p.count, 64u); i++) {
        let t = p.taps[i].w;
        let s = bilinear(pos.x + t * off.x, pos.y + t * off.y, size);
        acc = acc + p.taps[i].rgb * s.rgb;
    }
    let split = vec4<f32>(acc, o.a);
    textureStore(dst, xy, mix(o, split, p.mix_amt));
}

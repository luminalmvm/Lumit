// Transform (docs/08-EFFECTS.md §3.5): the layer transform group as
// a stack effect. Shake (§3.4) dispatches through this same kernel. Mirrors
// lumit_core::fx::cpu::transform op-for-op (§1.6: the CPU is the oracle):
// each output pixel centre samples the input through the host-computed
// inverse affine (lumit_core::fx::maths::transform_inverse — the kernel never runs
// its own trigonometry), one bilinear tap or a few where the picture shrinks,
// the revealed border handled by
// the `edge` policy (0 Transparent / 1 Repeat / 2 Mirror — the shared blur
// convention, == cpu::edge_index), premultiplied throughout, opacity
// multiplied into all four channels. Identity parameters reproduce the input
// bit-exactly, and `edge = 0` is bit-identical to the old transparent-only
// kernel (the Transform effect passes 0).

struct Params {
    m: vec4<f32>,     // row-major inverse linear 2×2: (m00, m01, m10, m11)
    off: vec2<f32>,   // inverse translation
    opacity: f32,     // 0..1, multiplied into premultiplied RGBA
    mix_amt: f32,     // 0..1, blended against the unprocessed input
    edge: u32,        // 0 transparent, 1 repeat, 2 mirror
    matte_on: f32,    // 1 = the matte scales the displacement (Shake only)
    _pad1: f32,
    _pad2: f32,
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

// A control pulled toward its neutral by k (== cpu::matte_toward), spelled out
// rather than `mix()` so that k = 1 is the value to the bit.
fn matte_toward(value: f32, neutral: f32, k: f32) -> f32 {
    return neutral * (1.0 - k) + value * k;
}

// Resolve a tap index under the edge policy; -1 means transparent (no tap).
// == fx_dirblur.wgsl's edge_idx and cpu::edge_index.
fn edge_idx(i: i32, len: i32, e: u32) -> i32 {
    if (i >= 0 && i < len) {
        return i;
    }
    if (e == 1u) {
        return clamp(i, 0, len - 1);
    }
    if (e == 2u) {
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

// One integer tap under the edge policy; transparent taps contribute 0 while
// keeping their bilinear weight (== the cpu::bilinear_edge rule).
fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    // Bits 2 and up hold a separate y policy plus one (== cpu::edge_y).
    let ey = select((p.edge >> 2u) - 1u, p.edge & 3u, (p.edge >> 2u) == 0u);
    let xi = edge_idx(x, size.x, p.edge & 3u);
    let yi = edge_idx(y, size.y, ey);
    let c = clamp(vec2<i32>(xi, yi), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(textureLoad(src, c, 0), vec4<f32>(0.0), xi < 0 || yi < 0);
}

// Edge-policy bilinear sample at continuous pixel-centre coordinates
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
fn transform(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    // q = m·p + off, in the CPU reference's exact expression order.
    var qx = p.m.x * pos.x + p.m.y * pos.y + p.off.x;
    var qy = p.m.z * pos.x + p.m.w * pos.y + p.off.y;
    var jx = vec2<f32>(p.m.x, p.m.z);
    var jy = vec2<f32>(p.m.y, p.m.w);
    // The matte scales the displacement toward none, read at the destination
    // pixel (== cpu::transform_matted). Only the Shake binds one.
    if (p.matte_on != 0.0) {
        let k = matte_k(xy);
        qx = matte_toward(qx, pos.x, k);
        qy = matte_toward(qy, pos.y, k);
        jx = jx * k + vec2<f32>(1.0 - k, 0.0);
        jy = jy * k + vec2<f32>(0.0, 1.0 - k);
    }
    let v = spread_tap(vec2<f32>(qx, qy), jx, jy, size) * p.opacity;
    let outv = o * (1.0 - p.mix_amt) + v * p.mix_amt;
    textureStore(dst, xy, outv);
}

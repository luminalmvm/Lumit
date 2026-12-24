// Shake motion blur (docs/08-EFFECTS.md §3.4, T18): the shake's own
// motion blur. The wobble is a pure function of time, so it is sampled at up to
// SHAKE_MB_SAMPLES sub-frame placements across the shutter — each a full
// transform-domain inverse affine (host-computed: WGSL has no 64-bit integer
// for the splitmix64 noise lattice, docs/08 §3.12, so the host samples the
// noise and hands over ready affines) — and the premultiplied resamples are
// averaged. This is the premultiplied-linear mean the accumulation motion blur
// uses (docs/06 §4), applied to this one effect. Mirrors
// lumit_core::fx::cpu::transform_average op-for-op (§1.6: the CPU is the
// oracle): the taps are summed in order and divided by the count, one bilinear
// tap each, the revealed border handled by the shared `edge` policy (0
// Transparent / 1 Repeat / 2 Mirror == cpu::edge_index), premultiplied
// throughout. The host only dispatches this when motion blur is on, so the
// count is always ≥ 1; a single tap equal to the frame wobble reproduces the
// plain Shake.

// Must match lumit_core::fx::SHAKE_MB_SAMPLES (a compile-time assert in
// stylise.rs pins the two together).
const MAX_TAPS: u32 = 64u;

struct Tap {
    m: vec4<f32>,   // row-major inverse linear 2×2: (m00, m01, m10, m11)
    off: vec4<f32>, // .xy = inverse translation; .z = the channels it feeds
                    // (1 red, 2 green, 4 blue, alpha always); .w padding
};

struct Params {
    taps: array<Tap, 64>,
    count: u32,     // active taps, 1..=MAX_TAPS
    edge: u32,      // 0 transparent, 1 repeat, 2 mirror
    mix_amt: f32,   // 0..1, blended against the unprocessed input
    matte_on: f32,  // 1 = the matte scales every tap's displacement
    crop: vec4<u32>, // x0, y0, x1, y1: the part the edge policy treats as the whole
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
// == fx_transform.wgsl's edge_idx and cpu::edge_index.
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

// Edge-policy bilinear sample at continuous pixel-centre coordinates
// (== cpu::bilinear_edge, same arithmetic order). Transparent taps contribute 0
// while keeping their bilinear weight, and outside the Crop reads as outside the
// frame (== cpu::bilinear_edge_in).
fn bilinear_edge(sx: f32, sy: f32, size: vec2<i32>) -> vec4<f32> {
    // Bits 2 and up hold a separate y policy plus one (== cpu::edge_y).
    let ex = p.edge & 3u;
    let ey = select((p.edge >> 2u) - 1u, ex, (p.edge >> 2u) == 0u);
    let lo = vec2<i32>(p.crop.xy);
    let len = vec2<i32>(p.crop.zw) - lo;
    let g = vec2<f32>(sx, sy) - 0.5;
    let base = floor(g);
    let tx = g.x - base.x;
    let ty = g.y - base.y;
    let at = vec2<i32>(base) - lo;
    let x0 = edge_idx(at.x, len.x, ex);
    let x1 = edge_idx(at.x + 1, len.x, ex);
    let y0 = edge_idx(at.y, len.y, ey);
    let y1 = edge_idx(at.y + 1, len.y, ey);
    let far = size - 1;
    let a = clamp(vec2<i32>(x0, y0) + lo, vec2<i32>(0), far);
    let b = clamp(vec2<i32>(x1, y1) + lo, vec2<i32>(0), far);
    let none = vec4<f32>(0.0);
    let c00 = select(textureLoad(src, a, 0), none, x0 < 0 || y0 < 0);
    let c10 = select(textureLoad(src, vec2<i32>(b.x, a.y), 0), none, x1 < 0 || y0 < 0);
    let c01 = select(textureLoad(src, vec2<i32>(a.x, b.y), 0), none, x0 < 0 || y1 < 0);
    let c11 = select(textureLoad(src, b, 0), none, x1 < 0 || y1 < 0);
    let top = c00 * (1.0 - tx) + c10 * tx;
    let bottom = c01 * (1.0 - tx) + c11 * tx;
    return top * (1.0 - ty) + bottom * ty;
}

@compute @workgroup_size(8, 8)
fn shake_mb(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    let n = min(p.count, MAX_TAPS);
    // The matte scales every tap's displacement toward none, read at the
    // destination pixel (== cpu::transform_average_matted).
    var mk = 1.0;
    if (p.matte_on != 0.0) {
        mk = matte_k(xy);
    }
    var acc = vec4<f32>(0.0);
    var fed = vec4<f32>(0.0);
    let lo = vec2<f32>(p.crop.xy);
    let hi = vec2<f32>(min(vec2<i32>(p.crop.zw), size) - 1);
    for (var k: u32 = 0u; k < n; k = k + 1u) {
        let m = p.taps[k].m;
        let off = p.taps[k].off;
        // q = m·p + off, in the CPU reference's exact expression order.
        var q = m.xz * pos.x + m.yw * pos.y + off.xy;
        if (p.matte_on != 0.0) {
            q = vec2<f32>(matte_toward(q.x, pos.x, mk), matte_toward(q.y, pos.y, mk));
        }
        // Each channel is the mean of the taps that feed it (== the cpu path).
        let bits = u32(off.z);
        var f = vec4<f32>(1.0);
        if (bits != 7u) {
            f = vec4<f32>(f32(bits & 1u), f32((bits >> 1u) & 1u), f32((bits >> 2u) & 1u), 1.0);
        }
        fed = fed + f;
        let g = q - 0.5;
        let base = floor(g);
        if (all(base >= lo) && all(base < hi)) {
            let t = g - base;
            let at = vec2<i32>(base);
            let c00 = textureLoad(src, at, 0);
            let c10 = textureLoad(src, at + vec2<i32>(1, 0), 0);
            let c01 = textureLoad(src, at + vec2<i32>(0, 1), 0);
            let c11 = textureLoad(src, at + vec2<i32>(1, 1), 0);
            let top = c00 * (1.0 - t.x) + c10 * t.x;
            let bottom = c01 * (1.0 - t.x) + c11 * t.x;
            acc = acc + (top * (1.0 - t.y) + bottom * t.y) * f;
        } else if (p.edge != 0u || (all(base >= lo - 1.0) && all(base <= hi))) {
            acc = acc + bilinear_edge(q.x, q.y, size) * f;
        }
    }
    let avg = acc / fed;
    let outv = o * (1.0 - p.mix_amt) + avg * p.mix_amt;
    textureStore(dst, xy, outv);
}

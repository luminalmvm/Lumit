// Lens distort (docs/08-EFFECTS.md §3.42): barrel and pincushion by field of
// view. Mirrors lumit_core::fx::cpu::lens_distort op-for-op (§1.6: the CPU is
// the oracle).
//
// The one trig call that CAN be lifted out of the pixel loop is — tan(fov ÷ 2)
// arrives in the uniform. The two that cannot are here, and §3.42's fourth note
// records the divergence honestly: the ray angle is a function of the pixel, so
// both paths run their own platform's tan/atan on the same input and the oracle
// is judged on a smooth corpus where a sub-thousandth of a pixel of sampling
// error stays inside the fp16 tolerance.
//
// Field of view 0 and Mix 0 are both the bit-exact identity.

struct Params {
    centre: vec2<f32>,    // raster pixels
    tan_half_fov: f32,    // host-computed
    mix_amt: f32,         // 0..1, blended against the unprocessed input
    half_kind: u32,       // 0 width, 1 height, 2 diagonal
    edge: u32,            // 0 transparent, 1 repeat, 2 mirror
    enabled: u32,         // 0 = the exact identity
    reverse: u32,         // 1 = remove the fisheye rather than add it
    matte_on: f32,        // 1 = the matte scales the displacement
    _pad0: f32,
    frame: vec2<f32>,     // the frame the field of view spans; 0 is the raster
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

fn source(px: f32, py: f32, f: f32, k: f32) -> vec2<f32> {
    let dx = px - p.centre.x;
    let dy = py - p.centre.y;
    let r = sqrt(dx * dx + dy * dy);
    if (p.enabled == 0u || r <= 0.0) {
        return vec2<f32>(px, py);
    }
    let theta = r / f;
    var radius: f32;
    if (p.reverse != 0u) {
        radius = f * atan(theta);
    } else {
        radius = f * tan(min(theta, 1.553343));
    }
    let scale = radius / r;
    let sx = p.centre.x + dx * scale;
    let sy = p.centre.y + dy * scale;
    // The matte scales the displacement toward none, read at the
    // destination pixel (== cpu::lens_distort_matted).
    if (p.matte_on != 0.0) {
        return vec2<f32>(matte_toward(sx, px, k), matte_toward(sy, py, k));
    }
    return vec2<f32>(sx, sy);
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
fn lens_distort(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    // The frame, which is the raster unless a node graph box has set the
    // picture down on a bigger one (== cpu::lens_distort_matted).
    let fw = select(f32(size.x), p.frame.x, p.frame.x > 0.0);
    let fh = select(f32(size.y), p.frame.y, p.frame.y > 0.0);
    var half_extent = fw * 0.5;
    if (p.half_kind == 1u) {
        half_extent = fh * 0.5;
    } else if (p.half_kind == 2u) {
        half_extent = sqrt(fw * fw + fh * fh) * 0.5;
    }
    // Floored so an inactive effect cannot divide by zero on its way to the
    // short-circuit below.
    let f = half_extent / max(p.tan_half_fov, 1e-6);
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    var k = 1.0;
    if (p.matte_on != 0.0) {
        k = matte_k(xy);
    }
    let at = source(px, py, f, k);
    let v = spread_tap(at, source(px + 1.0, py, f, k) - at, source(px, py + 1.0, f, k) - at, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

// Spherize (docs/08-EFFECTS.md §3.52): a glass ball held over the picture.
// Mirrors lumit_core::fx::cpu::spherize op-for-op (§1.6: the CPU is the oracle).
//
// The two directions are mutually inverse radial maps rather than one map with a
// sign — (2/pi)*asin(rho) magnifies the middle and sin(rho*pi/2) is exactly its
// undo — so a bulge and a pinch of the same strength, radius and centre cancel.
//
// One arc sine or sine a pixel — §3.42's fourth note.
//
// Mix 0, Bulge 0 and Radius 0 are all the bit-exact identity.

struct Params {
    centre: vec2<f32>,   // raster pixels
    radius: f32,         // raster pixels
    inv_radius: f32,     // 1 / radius, floored host-side
    bulge: f32,          // -1..1; the sign chooses the map, the magnitude blends
    mix_amt: f32,        // 0..1, blended against the unprocessed input
    matte_on: f32,       // 1 = the matte scales Bulge
    edge: u32,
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
// The tap NEVER loads out of bounds. A guard that early-returns before the
// textureLoad reads correctly on paper, but the load gets hoisted above the
// branch, and on at least one Windows backend it then comes back with a live
// alpha lane, so a pixel outside the frame arrives opaque instead of empty.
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

fn source(px: f32, py: f32, k: f32) -> vec2<f32> {
    let dx = px - p.centre.x;
    let dy = py - p.centre.y;
    let r = sqrt(dx * dx + dy * dy);
    // The matte scales Bulge per pixel (== cpu::spherize_matted).
    let bulge = p.bulge * k;
    // Bulge 0 short-circuits (see cpu::spherize): the blend would leave `scale`
    // at rho / rho, and this backend's reciprocal-multiply division answers a
    // hair under 1 — a whole picture of resampling for an effect turned off.
    if (r >= p.radius || r <= 0.0 || bulge == 0.0) {
        return vec2<f32>(px, py);
    }
    // Clamped: a radius rounded a hair below r would hand asin an argument
    // above 1 and it would answer NaN.
    let rho = min(r * p.inv_radius, 1.0);
    var mapped = sin(rho * PI * 0.5);
    if (bulge >= 0.0) {
        mapped = (2.0 / PI) * asin(rho);
    }
    let scale = (rho + (mapped - rho) * abs(bulge)) / rho;
    return vec2<f32>(p.centre.x + dx * scale, p.centre.y + dy * scale);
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
fn spherize(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    var k = 1.0;
    if (p.matte_on != 0.0) {
        k = matte_k(xy);
    }
    let at = source(px, py, k);
    let v = spread_tap(at, source(px + 1.0, py, k) - at, source(px, py + 1.0, k) - at, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

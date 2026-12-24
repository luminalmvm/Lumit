// Displacement map (docs/08-EFFECTS.md §3.49): another layer's channels push
// this one. Mirrors lumit_core::fx::cpu::displacement_map op-for-op (§1.6: the
// CPU is the oracle).
//
// **The matte IS the map** (the seventh override): what the Matte row
// supplies here is the displacement field itself, not an amount of one, so the
// texture comes into the kernel and no generic dissolve runs beside it. With
// none bound the kernel is a passthrough — the labelled no-op every layer-input
// effect follows.
//
// Mid-grey is the neutral: a map channel at 0.5 moves nothing, 1 pushes a full
// Amount one way and 0 a full Amount the other (AE's convention, §3.49).
//
// Mix 0, both Amounts at 0 and an unbound map are all the bit-exact identity.

struct Params {
    amount: vec2<f32>,   // farthest push per axis, raster px; signed
    mix_amt: f32,        // 0..1, blended against the unprocessed input
    matte_on: f32,       // 0 = no map bound; the pass is a passthrough
    chan_x: u32,         // CHANNEL_OPTIONS index steering x
    chan_y: u32,
    edge: u32,           // 0 transparent, 1 repeat, 2 mirror
    invert: u32,         // 1 = read the map the other way round
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;

// == cpu::channel_of: arithmetic only, no transcendentals (§1.6).
fn channel_weights(which: u32) -> vec4<f32> {
    switch (which) {
        case 1u: { return vec4<f32>(0.0, 0.0, 0.0, 1.0); }
        case 2u: { return vec4<f32>(1.0, 0.0, 0.0, 0.0); }
        case 3u: { return vec4<f32>(0.0, 1.0, 0.0, 0.0); }
        case 4u: { return vec4<f32>(0.0, 0.0, 1.0, 0.0); }
        default: { return vec4<f32>(0.2126, 0.7152, 0.0722, 0.0); }
    }
}

// == fx_lensdistort.wgsl's edge_idx and cpu::edge_index. -1 means transparent.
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

// The tap NEVER loads out of bounds. A guard that early-returns before the
// textureLoad reads correctly on paper, but the load gets hoisted above the
// branch, and on at least one Windows backend it then comes back with a live
// alpha lane, so a pixel outside the frame arrives opaque instead of empty.
fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let xi = edge_idx(x, size.x);
    let yi = edge_idx(y, size.y);
    let c = clamp(vec2<i32>(xi, yi), vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return select(textureLoad(src, c, 0), vec4<f32>(0.0, 0.0, 0.0, 0.0), xi < 0 || yi < 0);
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

fn push(xy: vec2<i32>, across: vec4<f32>, along: vec4<f32>, size: vec2<i32>) -> vec2<f32> {
    let raw = textureLoad(matte, clamp(xy, vec2<i32>(0, 0), size - vec2<i32>(1, 1)), 0);
    let m = clamp(raw, vec4<f32>(-1e30), vec4<f32>(1e30));
    var kx = m.r * across.r + m.g * across.g + m.b * across.b + m.a * across.a;
    var ky = m.r * along.r + m.g * along.g + m.b * along.b + m.a * along.a;
    if (p.invert != 0u) {
        kx = 1.0 - kx;
        ky = 1.0 - ky;
    }
    return vec2<f32>((kx - 0.5) * 2.0 * p.amount.x, (ky - 0.5) * 2.0 * p.amount.y);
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
fn displacement_map(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    if (p.matte_on == 0.0) {
        textureStore(dst, xy, o);
        return;
    }
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let across = channel_weights(p.chan_x);
    let along = channel_weights(p.chan_y);
    let d = push(xy, across, along, size);
    let left = d - push(xy - vec2<i32>(1, 0), across, along, size);
    let right = push(xy + vec2<i32>(1, 0), across, along, size) - d;
    let up = d - push(xy - vec2<i32>(0, 1), across, along, size);
    let down = push(xy + vec2<i32>(0, 1), across, along, size) - d;
    // The gentler side: a hard edge in the map is a jump, not a stretch.
    let jx = select(right, left, dot(left, left) < dot(right, right)) + vec2<f32>(1.0, 0.0);
    let jy = select(down, up, dot(up, up) < dot(down, down)) + vec2<f32>(0.0, 1.0);
    let v = spread_tap(vec2<f32>(px + d.x, py + d.y), jx, jy, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

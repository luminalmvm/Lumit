// Polar coordinates (docs/08-EFFECTS.md §3.50): the frame bent into a circle,
// and back. Mirrors lumit_core::fx::cpu::polar_coordinates op-for-op (§1.6: the
// CPU is the oracle).
//
// The radius spans half the frame diagonal, so the frame's corners lie inside
// the mapped disc; the angle starts straight up and turns clockwise, which is
// also where a wrapped picture's seam falls.
//
// Three transcendentals a pixel — §3.42's fourth note: the angle IS a
// function of the pixel and cannot be lifted host-side, so both paths
// run their own platform's atan2/sin/cos and the oracle is judged on absolute
// difference over a smooth corpus.
//
// Mix 0 and Interpolation 0 are both the bit-exact identity.

struct Params {
    interp: f32,      // Interpolation / 100
    mix_amt: f32,     // 0..1, blended against the unprocessed input
    to_polar: u32,    // 1 = Rectangular to polar, 0 = its exact inverse
    edge: u32,
    frame: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

const TAU: f32 = 6.2831855;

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
fn closes() -> bool {
    return p.to_polar != 0u && p.interp == 1.0;
}

fn bounds(size: vec2<i32>) -> vec4<i32> {
    let whole = vec4<i32>(0, 0, size.x, size.y);
    let frame = vec4<i32>(vec4<f32>(p.frame.xy, p.frame.xy + p.frame.zw));
    let b = select(whole, frame, p.edge != 0u);
    return select(b, vec4<i32>(frame.x, b.y, frame.z, b.w), closes());
}

fn tap(x: i32, y: i32, size: vec2<i32>) -> vec4<f32> {
    let b = bounds(size);
    var xi = edge_idx(x - b.x, b.z - b.x);
    if (closes()) {
        // A full turn closes on itself.
        let turn = b.z - b.x;
        xi = (((x - b.x) % turn) + turn) % turn;
    }
    let yi = edge_idx(y - b.y, b.w - b.y);
    let c = clamp(vec2<i32>(xi, yi) + b.xy, vec2<i32>(0, 0), size - vec2<i32>(1, 1));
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
    let b = bounds(size);
    if (x0i >= b.x && y0i >= b.y && x0i < b.z - 1 && y0i < b.w - 1) {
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

fn source(px: f32, py: f32) -> vec2<f32> {
    let left = p.frame.x;
    let top = p.frame.y;
    let fw = p.frame.z;
    let fh = p.frame.w;
    let cx = left + fw * 0.5;
    let cy = top + fh * 0.5;
    let radius = 0.5 * sqrt(fw * fw + fh * fh);
    if (p.to_polar != 0u) {
        let dx = px - cx;
        let dy = py - cy;
        // atan2(x, -y) is "from straight up, clockwise" on a raster whose y
        // grows downward — §3.46 and §3.47's reading.
        let turns = atan2(dx, select(-dy, -1.0, dx == 0.0 && dy == 0.0)) / TAU;
        let ring = sqrt(dx * dx + dy * dy) / radius * fh;
        return vec2<f32>(left + (turns - floor(turns)) * fw, top + ring);
    }
    let theta = (px - left) / fw * TAU;
    let r = (py - top) / fh * radius;
    return vec2<f32>(cx + r * sin(theta), cy - r * cos(theta));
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
fn polar_coordinates(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let q = source(px, py);
    var jx = source(px + 1.0, py) - q;
    var jy = source(px, py + 1.0) - q;
    if (p.to_polar != 0u) {
        // The seam is a jump of a whole frame, not a stretch.
        let fw = p.frame.z;
        jx.x = jx.x - fw * floor(jx.x / fw + 0.5);
        jy.x = jy.x - fw * floor(jy.x / fw + 0.5);
    }
    var v = spread_tap(
        vec2<f32>(px + (q.x - px) * p.interp, py + (q.y - py) * p.interp),
        vec2<f32>(1.0 + (jx.x - 1.0) * p.interp, jx.y * p.interp),
        vec2<f32>(jy.x * p.interp, 1.0 + (jy.y - 1.0) * p.interp),
        size,
    );
    let past = p.frame.xy + p.frame.zw;
    if (px < p.frame.x || py < p.frame.y || px > past.x || py > past.y) {
        v = o * (1.0 - p.interp);
    }
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

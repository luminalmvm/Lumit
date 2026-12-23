struct Params {
    centre: vec2<f32>,
    norm: f32,
    zoom: f32,
    k1: f32,
    k1_vertical: f32,
    k2: f32,
    k3: f32,
    p1: f32,
    p2: f32,
    squeeze: f32,
    mix_amt: f32,
    breathe: vec2<f32>,
    edge: u32,
    reverse: u32,
    matte_on: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;

fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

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

fn factors(n: vec2<f32>) -> vec2<f32> {
    let xs = n.x / p.squeeze;
    let r2 = xs * xs + n.y * n.y;
    let outer = p.k2 * r2 * r2 + p.k3 * r2 * r2 * r2;
    return vec2<f32>(1.0 + p.k1 * r2 + outer, 1.0 + p.k1_vertical * r2 + outer);
}

fn tangential(n: vec2<f32>) -> vec2<f32> {
    let r2 = n.x * n.x + n.y * n.y;
    return vec2<f32>(
        2.0 * p.p1 * n.x * n.y + p.p2 * (r2 + 2.0 * n.x * n.x),
        p.p1 * (r2 + 2.0 * n.y * n.y) + 2.0 * p.p2 * n.x * n.y,
    );
}

fn bend(n: vec2<f32>) -> vec2<f32> {
    return n * factors(n) + tangential(n);
}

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
fn lens_warp(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let px = f32(xy.x) + 0.5;
    let py = f32(xy.y) + 0.5;
    let d = vec2<f32>(
        (px - p.centre.x) / p.norm * p.zoom,
        (py - p.centre.y) / p.norm * p.zoom,
    );
    var n = d;
    var flat = d;
    if (p.reverse != 0u) {
        n = bend(n);
    } else {
        for (var i = 0; i < 10; i++) {
            n = (d - tangential(n)) / factors(n);
        }
        flat = n;
    }
    let h = p.zoom / p.norm;
    let here = bend(flat);
    let bx = (bend(flat + vec2<f32>(h, 0.0)) - here) / h;
    let by = (bend(flat + vec2<f32>(0.0, h)) - here) / h;
    var jx = bx;
    var jy = by;
    if (p.reverse == 0u) {
        let det = bx.x * by.y - bx.y * by.x;
        let inv = select(1.0 / det, 0.0, abs(det) < 1e-6);
        jx = vec2<f32>(by.y, -bx.y) * inv;
        jy = vec2<f32>(-by.x, bx.x) * inv;
    }
    jx = jx * p.zoom / p.breathe;
    jy = jy * p.zoom / p.breathe;
    var sx = p.centre.x + n.x / p.breathe.x * p.norm;
    var sy = p.centre.y + n.y / p.breathe.y * p.norm;
    if (p.matte_on != 0.0) {
        let k = matte_k(xy);
        sx = matte_toward(sx, px, k);
        sy = matte_toward(sy, py, k);
        jx = jx * k + vec2<f32>(1.0 - k, 0.0);
        jy = jy * k + vec2<f32>(0.0, 1.0 - k);
    }
    let v = spread_tap(vec2<f32>(sx, sy), jx, jy, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

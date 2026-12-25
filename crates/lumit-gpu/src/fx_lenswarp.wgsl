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
    let c00 = tap(x0i, y0i, size);
    let c10 = tap(x0i + 1, y0i, size);
    let c01 = tap(x0i, y0i + 1, size);
    let c11 = tap(x0i + 1, y0i + 1, size);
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
    if (p.reverse != 0u) {
        n = n * factors(n) + tangential(n);
    } else {
        for (var i = 0; i < 10; i++) {
            n = (d - tangential(n)) / factors(n);
        }
    }
    var sx = p.centre.x + n.x / p.breathe.x * p.norm;
    var sy = p.centre.y + n.y / p.breathe.y * p.norm;
    if (p.matte_on != 0.0) {
        let k = matte_k(xy);
        sx = matte_toward(sx, px, k);
        sy = matte_toward(sy, py, k);
    }
    let v = bilinear_edge(sx, sy, size);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

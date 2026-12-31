struct Params {
    centre: vec2<f32>,
    step: f32,
    turn: f32,
    frame: vec4<f32>,
    slice: f32,
    reach: f32,
    mix_amt: f32,
    edge: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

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

fn fold(v: f32, len: f32) -> f32 {
    let period = 2.0 * len;
    let m = v - floor(v / period) * period;
    return min(m, period - m);
}

fn source(px: f32, py: f32) -> vec2<f32> {
    let d = vec2<f32>(px, py) - p.centre;
    let r = sqrt(d.x * d.x + d.y * d.y);
    var at = p.centre;
    if (r > 0.0) {
        var a = atan2(d.y, d.x) - p.turn;
        a = abs(a - floor(a / p.step + 0.5) * p.step) + p.slice;
        at = at + vec2<f32>(cos(a), sin(a)) * r * p.reach;
    }
    if (p.edge == 2u) {
        at = p.frame.xy + vec2<f32>(
            fold(at.x - p.frame.x, p.frame.z),
            fold(at.y - p.frame.y, p.frame.w),
        );
    }
    return at;
}

@compute @workgroup_size(8, 8)
fn kaleidoscope(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let at = source(f32(xy.x) + 0.5, f32(xy.y) + 0.5);
    var v = vec4<f32>(0.0);
    let wide = p.reach * p.reach - 1.44;
    if (wide <= 0.0) {
        v = bilinear_edge(at.x, at.y, size);
    } else {
        let span = sqrt(wide);
        let n = clamp(ceil(span / 1.2), 2.0, 4.0);
        for (var j = 0.0; j < n; j = j + 1.0) {
            for (var i = 0.0; i < n; i = i + 1.0) {
                let off = (vec2<f32>(i, j) + 0.5) / n - 0.5;
                v = v + bilinear_edge(at.x + off.x * span, at.y + off.y * span, size);
            }
        }
        v = v / (n * n);
    }
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + v * p.mix_amt);
}

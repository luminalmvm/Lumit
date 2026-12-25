// Denoise's passes that write a working picture (lumit_core::fx::denoise):
// into Y'CbCr, a neighbour lined up and the a-trous levels.
// Each mirrors the CPU function named beside it; the common part goes ahead.

@group(0) @binding(6) var out_mid: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn prep(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dims.x || g.y >= p.dims.y) {
        return;
    }
    let q = vec2<i32>(g.xy);
    textureStore(out_mid, q, vec4<f32>(pixel_to_ycc(textureLoad(in0, q, 0)).xyz, 1.0));
}

// == temporal::Field::sample: the field (in1, its own size) at field pixel
// (fx, fy), bilinear, edges held.
fn field_at(fx: f32, fy: f32) -> vec3<f32> {
    let fw = i32(p.dims.z);
    let fh = i32(p.dims.w);
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let xi = i32(x0);
    let yi = i32(y0);
    let a = textureLoad(in1, vec2<i32>(clamp(xi, 0, fw - 1), clamp(yi, 0, fh - 1)), 0).xyz;
    let b = textureLoad(in1, vec2<i32>(clamp(xi + 1, 0, fw - 1), clamp(yi, 0, fh - 1)), 0).xyz;
    let c = textureLoad(in1, vec2<i32>(clamp(xi, 0, fw - 1), clamp(yi + 1, 0, fh - 1)), 0).xyz;
    let d = textureLoad(in1, vec2<i32>(clamp(xi + 1, 0, fw - 1), clamp(yi + 1, 0, fh - 1)), 0).xyz;
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    return top + (bottom - top) * ty;
}

fn cr(t: f32) -> vec4<f32> {
    let t2 = t * t;
    let t3 = t * t * t;
    return vec4<f32>(
        0.5 * (-t3 + 2.0 * t2 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (-3.0 * t3 + 4.0 * t2 + t),
        0.5 * (t3 - t2),
    );
}

fn bicubic(px: f32, py: f32) -> vec4<f32> {
    let fx = floor(px);
    let fy = floor(py);
    let wx = cr(px - fx);
    let wy = cr(py - fy);
    let ix = i32(fx);
    let iy = i32(fy);
    var out = vec4<f32>(0.0);
    var lo = vec4<f32>(1e30);
    var hi = vec4<f32>(-1e30);
    for (var j = 0; j < 4; j = j + 1) {
        let a = ld(in0, ix - 1, iy - 1 + j);
        let b = ld(in0, ix, iy - 1 + j);
        let c = ld(in0, ix + 1, iy - 1 + j);
        let d = ld(in0, ix + 2, iy - 1 + j);
        out = out + wy[j] * (wx.x * a + wx.y * b + wx.z * c + wx.w * d);
        if (j == 1 || j == 2) {
            lo = min(lo, min(b, c));
            hi = max(hi, max(b, c));
        }
    }
    return clamp(out, lo, hi);
}

// A neighbour (in0) moved onto this frame along the field (in1), in Y'CbCr
// with the field's confidence in .w (temporal::warp).
@compute @workgroup_size(8, 8)
fn warp(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x >= p.dims.x || g.y >= p.dims.y) {
        return;
    }
    let x = f32(g.x);
    let y = f32(g.y);
    var px = x;
    var py = y;
    var conf = 1.0;
    if ((p.pass_.w & 1u) != 0u && p.dims.z > 0u && p.dims.w > 0u) {
        let sx = f32(p.dims.z) / f32(p.dims.x);
        let sy = f32(p.dims.w) / f32(p.dims.y);
        let f = field_at((x + 0.5) * sx - 0.5, (y + 0.5) * sy - 0.5);
        px = x + f.x / sx;
        py = y + f.y / sy;
        conf = f.z;
    }
    let c = pixel_to_ycc(bicubic(px, py));
    textureStore(out_mid, vec2<i32>(g.xy), vec4<f32>(c.xyz, conf));
}

// == atrous::TAPS, spelled out: one shader compiler cannot index an array here.
fn tap(k: i32) -> f32 {
    let d = abs(k - 2);
    if (d == 0) {
        return 6.0 / 16.0;
    }
    if (d == 1) {
        return 4.0 / 16.0;
    }
    return 1.0 / 16.0;
}

fn smoothed(q: vec2<i32>, step: vec2<i32>) -> vec4<f32> {
    let s = pic();
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < 5; k = k + 1) {
        let at = q + (k - 2) * i32(p.pass_.x) * step;
        acc = acc + tap(k) * textureLoad(in0, vec2<i32>(mirror(at.x, s.x), mirror(at.y, s.y)), 0);
    }
    return acc;
}

// == atrous::level: one smoothing, across and then down.
@compute @workgroup_size(8, 8)
fn atrous_h(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x < p.dims.x && g.y < p.dims.y) {
        let q = vec2<i32>(g.xy);
        textureStore(out_mid, q, smoothed(q, vec2<i32>(1, 0)));
    }
}

@compute @workgroup_size(8, 8)
fn atrous_v(@builtin(global_invocation_id) g: vec3<u32>) {
    if (g.x < p.dims.x && g.y < p.dims.y) {
        let q = vec2<i32>(g.xy);
        textureStore(out_mid, q, smoothed(q, vec2<i32>(0, 1)));
    }
}

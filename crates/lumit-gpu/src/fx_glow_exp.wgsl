// The halo a glow builds once Falloff is above 0 (docs/08 §3.3). Three passes
// an exponential: shrink the bright pass onto a grid with a tent, convolve it
// there with a round exponential, then scale it back up and add it onto the
// halo. Mirrors lumit_core::fx::cpu::glow_exponential op for op.

struct Params {
    step: f32,    // grid step, full-size pixels a texel
    lambda: f32,  // decay length, grid texels
    weight: f32,  // this exponential's share of the light
    axis: u32,    // tent pass: 0 across, 1 down
    first: u32,   // 1 = the halo is empty, so orig isn't read
    taps: i32,    // how many texels out the convolution reads
    reach: f32,   // where it has faded to nothing, grid texels
    _pad: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

@compute @workgroup_size(8, 8)
fn glow_exp_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let n = vec2<i32>(textureDimensions(src));
    var j = xy.x;
    var len = n.x;
    if (p.axis == 1u) {
        j = xy.y;
        len = n.y;
    }
    let c = (f32(j) + 0.5) * p.step - 0.5;
    let lo = i32(floor(c - p.step)) + 1;
    let hi = i32(ceil(c + p.step)) - 1;
    var acc = vec4<f32>(0.0);
    var ws = 0.0;
    for (var i = lo; i <= hi; i++) {
        let wt = 1.0 - abs(f32(i) - c) / p.step;
        if (wt > 0.0) {
            let k = clamp(i, 0, len - 1);
            var at = vec2<i32>(k, xy.y);
            if (p.axis == 1u) {
                at = vec2<i32>(xy.x, k);
            }
            acc += wt * textureLoad(src, at, 0);
            ws += wt;
        }
    }
    textureStore(dst, xy, acc / ws);
}

// The round exponential, faded out over the last third of its reach.
@compute @workgroup_size(8, 8)
fn glow_exp_conv(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var acc = vec4<f32>(0.0);
    var ws = 0.0;
    for (var dy = -p.taps; dy <= p.taps; dy++) {
        for (var dx = -p.taps; dx <= p.taps; dx++) {
            let r = sqrt(f32(dx * dx + dy * dy));
            let q = r / p.reach;
            if (q < 1.0) {
                let s = clamp(q * 3.0 - 2.0, 0.0, 1.0);
                let wt = exp(-r / p.lambda) * (1.0 - s * s * (3.0 - 2.0 * s));
                let at = clamp(xy + vec2<i32>(dx, dy), vec2<i32>(0), size - 1);
                acc += wt * textureLoad(src, at, 0);
                ws += wt;
            }
        }
    }
    textureStore(dst, xy, acc / ws);
}

fn catmull_rom(t: f32) -> f32 {
    let a = abs(t);
    if (a < 1.0) {
        return (1.5 * a - 2.5) * a * a + 1.0;
    }
    if (a < 2.0) {
        return ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0;
    }
    return 0.0;
}

fn cubic_weights(t: f32) -> vec4<f32> {
    return vec4<f32>(catmull_rom(t + 1.0), catmull_rom(t),
                     catmull_rom(t - 1.0), catmull_rom(t - 2.0));
}

var<workgroup> horizontal: array<vec4<f32>, 8 * 11>;

// src = the convolved grid, orig = the halo so far, dst = the halo after.
// Below zero is clipped, since a halo never takes light away.
@compute @workgroup_size(8, 8)
fn glow_exp_up(@builtin(global_invocation_id) gid: vec3<u32>,
               @builtin(local_invocation_id) local: vec3<u32>,
               @builtin(workgroup_id) group: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    let n = vec2<i32>(textureDimensions(src));
    let u = (f32(xy.x) + 0.5) / p.step - 0.5;
    let v = (f32(xy.y) + 0.5) / p.step - 0.5;
    let sx = i32(floor(u));
    let sy = i32(floor(v));
    let first_y = i32(floor((f32(group.y * 8u) + 0.5) / p.step - 0.5));
    let last_y = i32(floor((f32(group.y * 8u + 7u) + 0.5) / p.step - 0.5));
    let x = clamp(vec4<i32>(sx) + vec4<i32>(-1, 0, 1, 2), vec4<i32>(0), vec4<i32>(n.x - 1));
    let wx = cubic_weights(u - f32(sx));
    for (var row = local.y; row < u32(last_y - first_y + 4); row += 8u) {
        let y = clamp(first_y + i32(row) - 1, 0, n.y - 1);
        horizontal[row * 8u + local.x] =
            wx.x * textureLoad(src, vec2<i32>(x.x, y), 0)
            + wx.y * textureLoad(src, vec2<i32>(x.y, y), 0)
            + wx.z * textureLoad(src, vec2<i32>(x.z, y), 0)
            + wx.w * textureLoad(src, vec2<i32>(x.w, y), 0);
    }
    workgroupBarrier();
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let wy = cubic_weights(v - f32(sy));
    let i = u32(sy - first_y) * 8u + local.x;
    let acc = wy.x * horizontal[i] + wy.y * horizontal[i + 8u]
            + wy.z * horizontal[i + 16u] + wy.w * horizontal[i + 24u];
    var halo = vec4<f32>(0.0);
    if (p.first == 0u) {
        halo = textureLoad(orig, xy, 0);
    }
    textureStore(dst, xy, halo + p.weight * max(acc, vec4<f32>(0.0)));
}

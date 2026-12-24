// The halo a glow builds once Falloff is above 0 (docs/08 §3.3). Three passes
// an exponential: shrink the bright pass, or a finer grid, onto a grid with a
// tent, convolve it there with a round exponential, then scale it up and add
// it onto the next finer one. Mirrors lumit_core::fx::cpu::glow op for op.

struct Params {
    step: f32,    // grid step, full-size pixels a texel
    lambda: f32,  // decay length, grid texels
    weight: f32,  // this exponential's share of the light
    axis: u32,    // tent pass: 0 across, 1 down
    first: u32,   // 1 = the halo is empty, so orig isn't read
    taps: i32,    // how many texels out the convolution reads
    reach: f32,   // where it has faded to nothing, grid texels
    soft: u32,    // 1 = a gaussian's grid, scaled up through a B-spline
    came_from: vec2<f32>,
    goes_to: vec2<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(5) var smp: sampler;

const PAIRS_FROM: f32 = 4.0;

@compute @workgroup_size(8, 8)
fn glow_exp_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let last = vec2<i32>(textureDimensions(src)) - 1;
    let texel = 1.0 / vec2<f32>(textureDimensions(src));
    var j = xy.x;
    var from_at = p.came_from.x;
    var to_at = p.goes_to.x;
    if (p.axis == 1u) {
        j = xy.y;
        from_at = p.came_from.y;
        to_at = p.goes_to.y;
    }
    let c = (f32(j) - to_at + 0.5) * p.step - 0.5 + from_at;
    let lo = i32(floor(c - p.step)) + 1;
    let hi = i32(ceil(c + p.step)) - 1;
    var acc = vec4<f32>(0.0);
    var ws = 0.0;
    if (p.step < PAIRS_FROM) {
        for (var i = lo; i <= hi; i++) {
            let wt = max(1.0 - abs(f32(i) - c) / p.step, 0.0);
            var at = vec2<i32>(i, xy.y);
            if (p.axis == 1u) {
                at = vec2<i32>(xy.x, i);
            }
            acc += wt * textureLoad(src, clamp(at, vec2<i32>(0), last), 0);
            ws += wt;
        }
        textureStore(dst, xy, acc / ws);
        return;
    }
    for (var i = lo; i <= hi; i += 2) {
        let near = max(1.0 - abs(f32(i) - c) / p.step, 0.0);
        let far = max(1.0 - abs(f32(i + 1) - c) / p.step, 0.0);
        let wt = near + far;
        if (wt > 0.0) {
            let k = f32(i) + far / wt;
            var at = vec2<f32>(k, f32(xy.y));
            if (p.axis == 1u) {
                at = vec2<f32>(f32(xy.x), k);
            }
            acc += wt * textureSampleLevel(src, smp, (at + 0.5) * texel, 0.0);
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
    textureStore(dst, xy, acc / ws * p.weight);
}

fn catmull_rom(f: f32) -> vec4<f32> {
    return vec4<f32>(
        ((-0.5 * f + 1.0) * f - 0.5) * f,
        (1.5 * f - 2.5) * f * f + 1.0,
        ((-1.5 * f + 2.0) * f + 0.5) * f,
        (0.5 * f - 0.5) * f * f,
    );
}

fn b_spline(f: f32) -> vec4<f32> {
    let g = 1.0 - f;
    return vec4<f32>(
        g * g * g / 6.0,
        (0.5 * f - 1.0) * f * f + 2.0 / 3.0,
        (0.5 * g - 1.0) * g * g + 2.0 / 3.0,
        f * f * f / 6.0,
    );
}

// src = the convolved grid, orig = the halo so far, dst = the halo after.
@compute @workgroup_size(8, 8)
fn glow_exp_up(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(dst));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let n = vec2<i32>(textureDimensions(src));
    let u = (f32(xy.x) - p.goes_to.x + 0.5) / p.step - 0.5 + p.came_from.x;
    let v = (f32(xy.y) - p.goes_to.y + 0.5) / p.step - 0.5 + p.came_from.y;
    let jx = floor(u);
    let jy = floor(v);
    var wx = catmull_rom(u - jx);
    var wy = catmull_rom(v - jy);
    if (p.soft != 0u) {
        wx = b_spline(u - jx);
        wy = b_spline(v - jy);
    }
    let sx = clamp(vec4<i32>(i32(jx)) + vec4<i32>(-1, 0, 1, 2), vec4<i32>(0), vec4<i32>(n.x - 1));
    let sy = clamp(vec4<i32>(i32(jy)) + vec4<i32>(-1, 0, 1, 2), vec4<i32>(0), vec4<i32>(n.y - 1));
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < 4; k++) {
        acc += wy[k] * (wx.x * textureLoad(src, vec2<i32>(sx.x, sy[k]), 0)
            + wx.y * textureLoad(src, vec2<i32>(sx.y, sy[k]), 0)
            + wx.z * textureLoad(src, vec2<i32>(sx.z, sy[k]), 0)
            + wx.w * textureLoad(src, vec2<i32>(sx.w, sy[k]), 0));
    }
    var halo = vec4<f32>(0.0);
    if (p.first == 0u) {
        halo = textureLoad(orig, xy, 0);
    }
    textureStore(dst, xy, halo + max(acc, vec4<f32>(0.0)));
}

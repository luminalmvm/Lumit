// Datamosh (docs/08-EFFECTS.md §3.12; reworked to a flow-driven melt by
// T19): simulate I-frame removal — the previous picture keeps being
// dragged along the current frame's motion, so moving regions smear and bloom
// while static ones stay. Mirrors lumit_core::fx::cpu::datamosh op-for-op
// (§1.6: the CPU is the oracle) — the same streamline walk, the same tap count
// and order, the same geometric bloom weights, edges clamped.
//
// `cur` is the current (already-effected) frame the melt mixes over;
// `prev` is the raw -1 neighbour source frame the walk samples; `flow`
// is the dense current→previous flow field (as in fx_motionblur.wgsl,
// .xy the flow, .z an unread confidence lane).
//
// Per pixel a streamline of `steps` taps follows the flow out of `prev`:
// starting at the pixel centre, each step re-samples the flow at the current
// position and advances by `displacement / steps` of it (~one frame of motion
// per step), then samples `prev`. Samples accumulate with weight `bloom^k`
// from the near end, so bloom 0 keeps the nearest step (a short trail) and
// bloom 1 averages the whole walk (a long melting bloom). The weighted mean
// blends over `cur` by intensity (> 1 extrapolates).

struct Params {
    intensity: f32,    // blended over the current frame (> 1 extrapolates)
    displacement: f32, // frames of motion the streamline walk reaches
    bloom: f32,        // 0..1, how much of the reach accumulates
    steps: i32,        // bilinear taps along the walk (== cpu::datamosh's steps)
};

@group(0) @binding(0) var prev: texture_2d<f32>;
@group(0) @binding(1) var cur: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var flow: texture_2d<f32>;
@group(0) @binding(5) var between_texels: sampler;

@compute @workgroup_size(8, 8)
fn datamosh(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(cur));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let n = max(p.steps, 1);
    let step = p.displacement / f32(n);
    let per_px = 1.0 / vec2<f32>(size);
    var at = vec2<f32>(xy) + 0.5;
    var acc = vec4<f32>(0.0);
    var wsum = 0.0;
    var wt = 1.0;
    for (var k = 0; k < n; k++) {
        at += textureSampleLevel(flow, between_texels, at * per_px, 0.0).xy * step;
        acc += textureSampleLevel(prev, between_texels, at * per_px, 0.0) * wt;
        wsum += wt;
        wt *= p.bloom;
    }
    let warped = acc / wsum;
    let c = textureLoad(cur, xy, 0);
    textureStore(dst, xy, mix(c, warped, p.intensity));
}

// Vignette (docs/08-EFFECTS.md §3.14). Mirrors lumit_core::fx::cpu::vignette
// op-for-op (§1.6: the CPU is the oracle): darkens toward black away from
// the frame centre, on premultiplied colour — alpha is never touched, this
// is a coverage-like darken, not a colour grade. Roundness blends the
// distance metric between a true circle (1: both axes normalised by the
// shorter side, so equal pixel distances read as equal) and an ellipse that
// exactly reaches the frame's own edges (0: each axis normalised by its own
// half-extent). Radius is the clear centre's reach in that normalised
// metric (1.0 = the metric's own reference edge) and Softness the feather
// beyond it, floored so Softness 0 reads as a hard edge rather than a
// division by zero. Amount 0 short-circuits to the input, matching the CPU
// reference's own neutral point.

struct Params {
    amount: f32,     // 0..1: darkening strength
    radius: f32,     // 0..1: the clear centre's reach
    softness: f32,   // 0..1: feather width beyond radius
    roundness: f32,  // 0..1: 1 = circular, 0 = follows the frame's aspect
    ramp: f32,       // gamma on the falloff (1 = plain smoothstep)
    mix_amt: f32,    // 0..1, blended against the unprocessed input
    model: u32,
    natural: f32,
    falloff: f32,
    aspect: f32,
    clip: f32,
    reach: f32,
    plateau: f32,
    power: f32,
    _pad1: f32,
    _pad2: f32,
    frame: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn pupil(r: f32) -> f32 {
    if (p.reach <= 0.0) {
        return 1.0;
    }
    let big = 1.0 + max(p.plateau, 0.0);
    let s = (1.0 + big) * p.reach * r;
    if (s <= big - 1.0 || s < 1e-6) {
        return 1.0;
    }
    if (s >= big + 1.0) {
        return 0.0;
    }
    let a1 = clamp((s * s + 1.0 - big * big) / (2.0 * s), -1.0, 1.0);
    let a2 = clamp((s * s + big * big - 1.0) / (2.0 * s * big), -1.0, 1.0);
    let tri = sqrt(max((-s + 1.0 + big) * (s + 1.0 - big) * (s - 1.0 + big) * (s + 1.0 + big), 0.0));
    let area = acos(a1) + big * big * acos(a2) - 0.5 * tri;
    return clamp(area / 3.14159265, 0.0, 1.0);
}

fn lens_keep(pos: vec2<f32>, norm: f32) -> f32 {
    let nx = pos.x / norm;
    let ya = pos.y / norm * p.aspect;
    let r2 = nx * nx + ya * ya;
    let fr2 = p.falloff * p.falloff * r2;
    let v = 1.0 / ((1.0 + fr2) * (1.0 + fr2));
    var factor = 1.0 + p.natural * (v - 1.0);
    if (p.clip > 0.0) {
        factor = factor * (1.0 - p.clip * (1.0 - pupil(sqrt(r2))));
    }
    return clamp(factor, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn vignette(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    // Neutral short-circuit (== the CPU reference's early return).
    if (p.model == 0u && p.amount == 0.0) {
        textureStore(dst, xy, o);
        return;
    }
    let fsize = p.frame.zw;
    let centre = p.frame.xy + fsize * 0.5;
    if (p.model == 1u) {
        let keep = lens_keep(vec2<f32>(xy) + vec2<f32>(0.5) - centre, fsize.x * 0.5);
        textureStore(dst, xy, vec4<f32>(o.rgb * (1.0 - p.mix_amt) + o.rgb * keep * p.mix_amt, o.a));
        return;
    }
    let half = min(fsize.x, fsize.y) * 0.5;
    let rx = (fsize.x * 0.5) * (1.0 - p.roundness) + half * p.roundness;
    let ry = (fsize.y * 0.5) * (1.0 - p.roundness) + half * p.roundness;
    let pos = vec2<f32>(xy) + vec2<f32>(0.5) - centre;
    let nx = pos.x / rx;
    let ny = pos.y / ry;
    let dist = sqrt(nx * nx + ny * ny);
    let edge0 = p.radius;
    let edge1 = p.radius + max(p.softness, 1e-6);
    let t = clamp((dist - edge0) / (edge1 - edge0), 0.0, 1.0);
    // Gamma on the smoothstep falloff (T16); 1 leaves it unchanged.
    let s = pow(select(t * t * (3.0 - 2.0 * t), t, p.power != 0.0), p.ramp);
    let vig = clamp(s * p.amount, 0.0, 1.0);
    let keep = 1.0 - vig;
    let darkened = o.rgb * keep;
    let outv = o.rgb * (1.0 - p.mix_amt) + darkened * p.mix_amt;
    textureStore(dst, xy, vec4<f32>(outv, o.a));
}

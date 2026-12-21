struct Params {
    size: vec2<f32>,
    five_samples: f32,
    mix_amount: f32,
    additive: f32,
    soft: f32,
    limit: f32,
    core_strength: f32,
    core_colour: vec3<f32>,
    core_width: f32,
    core_mixing: f32,
    _p2: f32,
    _p3: f32,
}

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var ink: texture_2d<f32>;
@group(0) @binding(3) var dst: texture_storage_2d<rgba16float, write>;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) across: vec4<f32>,
    @location(2) end: f32,
}

@vertex
fn draw_vertex(
    @location(0) xy: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) across: vec4<f32>,
    @location(3) end: f32,
) -> Vertex {
    let clip = xy / params.size * vec2(2.0, -2.0) + vec2(-1.0, 1.0);
    return Vertex(vec4(clip, 0.0, 1.0), color, across, end);
}

fn erf(v: f32) -> f32 {
    let a = v * v;
    return sign(v) * sqrt(1.0 - exp(-a * (1.2732395 + 0.147 * a) / (1.0 + 0.147 * a)));
}

fn band(d: f32, half: f32, spread: f32) -> f32 {
    return 0.5 * (erf((d + half) / spread) - erf((d - half) / spread));
}

@fragment
fn draw_fragment(vertex: Vertex) -> @location(0) vec4<f32> {
    let d = vertex.across.x;
    let half = vertex.across.y;
    if half < 0.0 {
        return vertex.color;
    }
    let spread = max(vertex.across.z, 1e-3);
    var color = vertex.color;
    var coverage = 1.0;
    if params.soft != 0.0 {
        coverage = band(d, half, spread);
        let tips = 0.5 * (erf(-vertex.across.w / spread) + erf(-vertex.end / spread));
        color = color * coverage * max(tips, 0.0);
    }
    if params.core_width > 0.0 && params.core_strength > 0.0 && color.a > 0.0 {
        let share = band(d, half * params.core_width, spread) / max(coverage, 1e-6);
        let core = clamp(share, 0.0, 1.0) * params.core_strength;
        let rgb = mix_colour(color.rgb / color.a, params.core_colour, core, params.core_mixing);
        color = vec4(rgb * color.a, color.a);
    }
    return color;
}

fn sample_ink(low: vec2<i32>) -> vec4<f32> {
    let hi = vec2<i32>(textureDimensions(ink)) - 1;
    let lo = vec2<i32>(0);
    return (textureLoad(ink, clamp(low, lo, hi), 0)
        + textureLoad(ink, clamp(low + vec2(1, 0), lo, hi), 0)
        + textureLoad(ink, clamp(low + vec2(0, 1), lo, hi), 0)
        + textureLoad(ink, clamp(low + vec2(1, 1), lo, hi), 0)) * 0.25;
}

@compute @workgroup_size(8, 8)
fn resolve_ink(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= vec2<u32>(params.size)) {
        return;
    }
    let xy = vec2<i32>(id.xy);
    let original = textureLoad(source, xy, 0);
    var color: vec4<f32>;
    if params.five_samples != 0.0 {
        let at = xy * 2;
        color = (sample_ink(at)
            + sample_ink(at + vec2(1, 1))
            + sample_ink(at + vec2(-1, 1))
            + sample_ink(at + vec2(1, -1))
            + sample_ink(at + vec2(-1, -1))) * 0.2;
    } else {
        color = textureLoad(ink, xy, 0);
    }
    if params.limit > 0.0 {
        color = color * min(1.0, params.limit / max(color.a, 1e-6));
        color.a = min(color.a, 1.0);
    }
    let ink_amount = color * params.mix_amount;
    var out: vec4<f32>;
    if params.additive != 0.0 {
        out = vec4(original.rgb + ink_amount.rgb, ink_amount.a + original.a * (1.0 - ink_amount.a));
    } else {
        out = ink_amount + original * (1.0 - ink_amount.a);
    }
    textureStore(dst, xy, out);
}

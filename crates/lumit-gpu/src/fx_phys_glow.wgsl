struct GlowStep {
    share: f32,
    keep: f32,
    pad0: f32,
    pad1: f32,
}

@group(0) @binding(0) var glow_src: texture_2d<f32>;
@group(0) @binding(1) var glow_smp: sampler;
@group(0) @binding(2) var glow_dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var glow_wide: texture_2d<f32>;
@group(0) @binding(4) var<uniform> glow: GlowStep;

fn glow_tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(glow_src, glow_smp, uv, 0.0);
}

@compute @workgroup_size(8, 8)
fn glow_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(glow_dst);
    if (any(gid.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / vec2<f32>(size);
    let t = 1.0 / vec2<f32>(textureDimensions(glow_src));
    var sum = glow_tap(uv) * 0.125;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let s = vec2<f32>(f32(i & 1u) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let along = select(vec2<f32>(s.x, 0.0), vec2<f32>(0.0, s.x), i > 1u);
        sum = sum + glow_tap(uv + s * t) * 0.125;
        sum = sum + glow_tap(uv + s * t * 2.0) * 0.03125;
        sum = sum + glow_tap(uv + along * t * 2.0) * 0.0625;
    }
    textureStore(glow_dst, vec2<i32>(gid.xy), min(sum, vec4<f32>(60000.0)));
}

fn glow_spread(uv: vec2<f32>) -> vec4<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(glow_wide));
    var sum = textureSampleLevel(glow_wide, glow_smp, uv, 0.0) * 0.25;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let s = vec2<f32>(f32(i & 1u) * 2.0 - 1.0, f32(i >> 1u) * 2.0 - 1.0);
        let along = select(vec2<f32>(s.x, 0.0), vec2<f32>(0.0, s.x), i > 1u);
        sum = sum + textureSampleLevel(glow_wide, glow_smp, uv + along * t, 0.0) * 0.125;
        sum = sum + textureSampleLevel(glow_wide, glow_smp, uv + s * t, 0.0) * 0.0625;
    }
    return sum;
}

@compute @workgroup_size(8, 8)
fn glow_up(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(glow_dst);
    if (any(gid.xy >= size)) {
        return;
    }
    let uv = (vec2<f32>(gid.xy) + 0.5) / vec2<f32>(size);
    let own = textureLoad(glow_src, vec2<i32>(gid.xy), 0);
    textureStore(glow_dst, vec2<i32>(gid.xy), own * glow.share + glow_spread(uv) * glow.keep);
}

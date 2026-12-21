struct Settings {
    size: vec2<u32>,
    samples: u32,
    stride: u32,
    resolve: u32,
    refine: u32,
}

@group(0) @binding(0) var<storage, read> colour: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> albedo: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> geometry: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> result: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> unfiltered: array<vec4<f32>>;
@group(0) @binding(5) var<uniform> settings: Settings;
@group(0) @binding(6) var<storage, read> samples: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read> filtered: array<vec4<f32>>;

fn moments(v: vec4<f32>, count: f32) -> vec4<f32> {
    let mean = v.xyz / count;
    let variance = max(v.w / count - dot(mean, mean), 0.0) / max(count - 1.0, 1.0);
    return vec4<f32>(mean, select(variance, dot(mean, mean), count == 1.0));
}

fn estimate(i: u32, count: f32) -> vec4<f32> {
    let v = colour[i];
    if (settings.stride == 1u) {
        return moments(v, count);
    }
    return v;
}

fn confidence(pixel: vec2<u32>, count: f32, value: vec3<f32>) -> f32 {
    var noise = 0.0;
    var albedo_mean = vec3<f32>(0.0);
    var normal_mean = vec3<f32>(0.0);
    var second = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let p = clamp(vec2<i32>(pixel) + vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(settings.size) - 1);
            let i = u32(p.y) * settings.size.x + u32(p.x);
            let a = albedo[i].xyz / count;
            let n = geometry[i].xyz / count;
            let w = select(0.5, 0.25, x != 0) * select(0.5, 0.25, y != 0);
            noise += w * moments(samples[i], count).w;
            albedo_mean += w * a;
            normal_mean += w * n;
            second += w * (dot(a, a) + dot(n, n));
        }
    }
    let edge = max(0.0, second - dot(albedo_mean, albedo_mean) - dot(normal_mean, normal_mean));
    let tolerance = clamp(count / 6400.0, 0.008, 0.0625);
    let signal = (dot(value, value) + 0.003) * tolerance * (1.0 + 18.0 * edge);
    return noise / (signal + noise);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id.xy >= settings.size)) {
        return;
    }
    let i = id.y * settings.size.x + id.x;
    let count = f32(settings.samples);
    let c = estimate(i, count);
    var detail = vec3<f32>(0.0);
    if (settings.resolve != 0u) {
        detail = unfiltered[i].xyz / count;
    }
    let a = albedo[i] / count;
    let g = geometry[i] / count;
    if (g.w <= 0.0) {
        result[i] = vec4<f32>(c.xyz + detail, c.w);
        return;
    }
    let step_px = i32(settings.stride);
    let scale = inverseSqrt(f32(step_px));
    var sum = c.xyz;
    var variance = 0.0;
    var centre = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let p = vec2<i32>(id.xy) + vec2<i32>(x, y) * step_px;
            if ((x == 0 && y == 0) || any(p < vec2<i32>(0)) || any(p >= vec2<i32>(settings.size))) {
                continue;
            }
            let j = u32(p.y) * settings.size.x + u32(p.x);
            let ng = geometry[j] / count;
            if (ng.w <= 0.0) {
                continue;
            }
            let dn = ng.xyz - g.xyz;
            let dz = 80.0 * (ng.w - g.w) * scale / max(1e-6, ng.w + g.w);
            let da = albedo[j] / count - a;
            let edge = dot(dn, dn) * 48.0 * scale + dz * dz + 48.0 * dot(da, da);
            let q = estimate(j, count);
            let delta = c.xyz - q.xyz;
            let noise = c.w + q.w;
            let distance = dot(delta, delta) / max(noise, 1e-12);
            let spatial = select(0.125, 0.0625, x != 0 && y != 0);
            let weight = spatial * exp2(-edge - 0.22 * distance);
            sum -= delta * weight;
            variance += q.w * weight * weight;
            centre -= weight;
        }
    }
    if (settings.refine != 0u) {
        sum = mix(sum, filtered[i].xyz, confidence(id.xy, count, sum + detail));
    }
    result[i] = vec4<f32>(sum + detail, variance + c.w * centre * centre);
}

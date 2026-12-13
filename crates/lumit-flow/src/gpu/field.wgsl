struct Params {
    w: u32,
    h: u32,
    turned: u32,
    tiny: u32,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> forward: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> backward: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> confidence_out: array<f32>;
@group(0) @binding(4) var<storage, read> confidence_in: array<f32>;
@group(0) @binding(5) var field_out: texture_storage_2d<rgba32float, write>;

fn extent() -> vec2<i32> {
    return vec2<i32>(i32(p.w), i32(p.h));
}

fn index(q: vec2<i32>) -> u32 {
    return u32(q.y) * p.w + u32(q.x);
}

@compute @workgroup_size(8, 8)
fn agreement(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= p.w || id.y >= p.h {
        return;
    }
    let i = id.y * p.w + id.x;
    let f = forward[i];
    let limit = extent() - 1;
    let projected = clamp(vec2<f32>(id.xy) + f.xy, vec2<f32>(0.0), vec2<f32>(limit));
    let lo = vec2<i32>(floor(projected));
    let hi = min(lo + 1, limit);
    let t = fract(projected);
    let g = mix(
        mix(backward[index(lo)].xy, backward[index(vec2<i32>(hi.x, lo.y))].xy, t.x),
        mix(backward[index(vec2<i32>(lo.x, hi.y))].xy, backward[index(hi)].xy, t.x),
        t.y
    );
    let threshold = max(1.5, 0.05 * (length(f.xy) + length(g)));
    confidence_out[i] = clamp(1.0 - length(f.xy + g) / threshold, 0.0, 1.0)
        * select(0.4, 1.0, f.z > 0.5);
}

fn sample_field(q: vec2<i32>, limit: vec2<i32>) -> vec3<f32> {
    var sum = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            sum += confidence_in[index(clamp(q + vec2<i32>(x, y), vec2<i32>(0), limit))];
        }
    }
    return vec3<f32>(forward[index(q)].xy, sum / 9.0);
}

@compute @workgroup_size(8, 8)
fn pack(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(field_out);
    if any(id.xy >= size) {
        return;
    }
    let xy = vec2<i32>(id.xy);
    if p.tiny != 0u {
        textureStore(field_out, xy, vec4<f32>(0.0, 0.0, 0.4, 0.0));
        return;
    }
    let limit = extent() - 1;
    let q = min(vec2<f32>(xy) * vec2<f32>(extent()) / vec2<f32>(size), vec2<f32>(limit));
    let lo = vec2<i32>(floor(q));
    let hi = min(lo + 1, limit);
    let t = fract(q);
    let val = mix(
        mix(sample_field(lo, limit), sample_field(vec2<i32>(hi.x, lo.y), limit), t.x),
        mix(sample_field(vec2<i32>(lo.x, hi.y), limit), sample_field(hi, limit), t.x),
        t.y
    );
    let scale = f32(size.x) / f32(p.w) * select(1.0, -1.0, p.turned != 0u);
    textureStore(field_out, xy, vec4<f32>(val.xy * scale, clamp(val.z, 0.0, 1.0), 0.0));
}

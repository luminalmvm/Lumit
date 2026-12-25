struct Params {
    origin: vec2<i32>,
    size: vec2<i32>,
    start: vec2<f32>,
    cell: vec2<f32>,
    end: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

const MOST_TAPS: f32 = 24.0;

fn at(c: vec2<i32>, size: vec2<i32>) -> vec4<f32> {
    return textureLoad(src, clamp(c, vec2<i32>(0), size - vec2<i32>(1)), 0);
}

fn bilinear(s: vec2<f32>, size: vec2<i32>) -> vec4<f32> {
    let f = s - vec2<f32>(0.5);
    let base = floor(f);
    let t = f - base;
    let i = vec2<i32>(base);
    let top = mix(at(i, size), at(i + vec2<i32>(1, 0), size), t.x);
    let low = mix(at(i + vec2<i32>(0, 1), size), at(i + vec2<i32>(1, 1), size), t.x);
    return mix(top, low, t.y);
}

@compute @workgroup_size(8, 8)
fn film_strip(@builtin(global_invocation_id) id: vec3<u32>) {
    let within = vec2<i32>(id.xy);
    if (any(within >= p.size)) {
        return;
    }
    let to = p.origin + within;
    let size = vec2<i32>(textureDimensions(src));
    let scale = vec2<f32>(size) / p.cell;
    let start = clamp((vec2<f32>(to) - p.start) * scale, vec2<f32>(0.0), vec2<f32>(size));
    let finish = clamp((vec2<f32>(to) + 1.0 - p.start) * scale, vec2<f32>(0.0), vec2<f32>(size));
    let span = finish - start;
    let taps = clamp(ceil(span), vec2<f32>(1.0), vec2<f32>(MOST_TAPS));
    var sum = vec4<f32>(0.0);
    for (var y = 0.0; y < taps.y; y += 1.0) {
        for (var x = 0.0; x < taps.x; x += 1.0) {
            sum += bilinear(start + (vec2<f32>(x, y) + 0.5) / taps * span, size);
        }
    }
    let inside = clamp(p.end - f32(to.x), 0.0, 1.0);
    textureStore(dst, to, sum / (taps.x * taps.y) * inside);
}

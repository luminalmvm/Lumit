struct Params {
    weight: f32,
    mode: u32,
    rect: vec4<u32>,
}

@group(0) @binding(0) var first: texture_2d<f32>;
@group(0) @binding(1) var second: texture_2d<f32>;
@group(0) @binding(2) var<uniform> params: Params;

@vertex
fn vertex(@builtin(vertex_index) n: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((n << 1u) & 2u), f32(n & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn linear(v: vec3<f32>) -> vec3<f32> {
    return select(v / 12.92, pow((v + 0.055) / 1.055, vec3<f32>(2.4)), v > vec3<f32>(0.04045));
}

fn codes(v: vec3<f32>) -> vec3<f32> {
    return select(v * 12.92, 1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v > vec3<f32>(0.0031308));
}

fn first_fitted(xy: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(first));
    let fit = vec2<i32>(params.rect.xy);
    if params.mode != 1u || all(size == vec2<i32>(textureDimensions(second))) {
        return textureLoad(first, xy, 0);
    }
    let local = xy - vec2<i32>(params.rect.zw);
    if any(local < vec2<i32>(0)) || any(local >= fit) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let p = clamp(
        (vec2<f32>(local) + 0.5) * vec2<f32>(size) / vec2<f32>(fit) - 0.5,
        vec2<f32>(0.0),
        vec2<f32>(size - 1)
    );
    let lo = vec2<i32>(floor(p));
    let hi = min(lo + 1, size - 1);
    let f = fract(p);
    let top = mix(textureLoad(first, lo, 0), textureLoad(first, vec2<i32>(hi.x, lo.y), 0), f.x);
    let bottom = mix(textureLoad(first, vec2<i32>(lo.x, hi.y), 0), textureLoad(first, hi, 0), f.x);
    return mix(top, bottom, f.y);
}

@fragment
fn fragment(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(p.xy);
    let a = floor(first_fitted(xy) * 255.0 + 0.5) / 255.0;
    let t = params.weight;
    if params.mode == 2u {
        return vec4<f32>(linear(a.rgb), floor(a.a * t * 255.0 + 0.5) / 255.0);
    }
    let b = textureLoad(second, xy, 0);
    if params.mode == 0u {
        let srgb = floor((a * (1.0 - t) + b * t) * 255.0 + 0.5) / 255.0;
        return vec4<f32>(linear(srgb.rgb), srgb.a);
    }
    let away = a.a * (1.0 - t);
    let here = b.a * t;
    let alpha = away + here;
    let rgb = select(
        linear(b.rgb),
        floor(((linear(a.rgb) * away + linear(b.rgb) * here) / alpha) * 4095.0 + 0.5) / 4095.0,
        alpha > 0.0
    );
    return vec4<f32>(rgb, floor(alpha * 255.0 + 0.5) / 255.0);
}

@fragment
fn fragment_codes(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(p.xy);
    let a = first_fitted(xy);
    let t = params.weight;
    if params.mode == 2u {
        return vec4<f32>(a.rgb, a.a * t);
    }
    let b = textureLoad(second, xy, 0);
    if params.mode == 0u {
        return a * (1.0 - t) + b * t;
    }
    let away = a.a * (1.0 - t);
    let here = b.a * t;
    let alpha = away + here;
    let light = (linear(a.rgb) * away + linear(b.rgb) * here) / max(alpha, 1e-6);
    return vec4<f32>(select(b.rgb, codes(light), alpha > 0.0), alpha);
}

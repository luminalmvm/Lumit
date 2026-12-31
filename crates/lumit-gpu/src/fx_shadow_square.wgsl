// A shadow caster's square (fx/lighting.rs). Mirrors
// lumit_core::lighting::caster_square: the layer's picture shrunk into its
// place in the middle of a square, its opacity applied, its colour display
// encoded for a comp lit that way, an empty margin round it, and then each
// smaller level averaged from the one before.

struct Params {
    // Each picture's place, texels: corner, width and height.
    places: array<vec4<u32>, 4>,
    opacities: vec4<f32>,
    corner: vec2<u32>,
    side: u32,
    flags: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(3) var<uniform> q: Params;
@group(0) @binding(4) var src1: texture_2d<f32>;
@group(0) @binding(5) var src2: texture_2d<f32>;
@group(0) @binding(6) var src3: texture_2d<f32>;

fn texel(t: texture_2d<f32>, c: vec2<i32>) -> vec4<f32> {
    let n = vec2<i32>(textureDimensions(t));
    return textureLoad(t, clamp(c, vec2<i32>(0), n - 1), 0);
}

// Bilinear between texel centres, the edges held, as the oracle's.
fn bilinear(t: texture_2d<f32>, at: vec2<f32>) -> vec4<f32> {
    let x = at - 0.5;
    let b = floor(x);
    let f = x - b;
    let c = vec2<i32>(b);
    let top = mix(texel(t, c), texel(t, c + vec2<i32>(1, 0)), f.x);
    let bottom = mix(texel(t, c + vec2<i32>(0, 1)), texel(t, c + vec2<i32>(1, 1)), f.x);
    return mix(top, bottom, f.y);
}

// The sRGB curve, carried through nought, as lumit_core::lighting::encode.
fn encode(x: vec3<f32>) -> vec3<f32> {
    let v = abs(x);
    let e = select(1.055 * pow(v, vec3<f32>(1.0 / 2.4)) - 0.055, v * 12.92, v <= vec3<f32>(0.0031308));
    return sign(x) * e;
}

fn picture(t: texture_2d<f32>, k: u32, at: vec2<u32>) -> vec4<f32> {
    let lo = q.places[k].xy;
    let hi = q.places[k].xy + q.places[k].zw;
    if (at.x >= lo.x && at.x < hi.x && at.y >= lo.y && at.y < hi.y) {
        let uv = vec2<f32>(f32(at.x - lo.x) + 0.5, f32(at.y - lo.y) + 0.5);
        let n = vec2<f32>(textureDimensions(t));
        return bilinear(t, uv / vec2<f32>(q.places[k].zw) * n) * q.opacities[k];
    }
    return vec4<f32>(0.0);
}

@compute @workgroup_size(8, 8)
fn square(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= q.side || gid.y >= q.side) {
        return;
    }
    var s = picture(src, 0u, gid.xy);
    if ((q.flags & 2u) != 0u) {
        s = vec4<f32>(s.a, picture(src1, 1u, gid.xy).a, picture(src2, 2u, gid.xy).a, picture(src3, 3u, gid.xy).a);
    } else if ((q.flags & 1u) != 0u && s.a > 0.0) {
        s = vec4<f32>(encode(s.rgb / s.a) * s.a, s.a);
    }
    textureStore(dst, vec2<i32>(q.corner + gid.xy), clamp(s, vec4<f32>(0.0), vec4<f32>(1.0)));
}

@compute @workgroup_size(8, 8)
fn halve(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = textureDimensions(dst);
    if (gid.x >= n.x || gid.y >= n.y) {
        return;
    }
    let b = vec2<i32>(gid.xy) * 2;
    let sum = textureLoad(src, b, 0) + textureLoad(src, b + vec2<i32>(1, 0), 0)
        + textureLoad(src, b + vec2<i32>(0, 1), 0) + textureLoad(src, b + vec2<i32>(1, 1), 0);
    textureStore(dst, vec2<i32>(gid.xy), sum * 0.25);
}

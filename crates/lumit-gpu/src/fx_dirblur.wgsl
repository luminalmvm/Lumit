struct Params {
    slope: vec2<f32>,
    pad: vec2<f32>,
    fine: vec2<f32>,
    count: f32,
    start: f32,
    length: f32,
    edge: u32,
    mix_amt: f32,
    matte_on: f32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;
@group(0) @binding(5) var smp: sampler;

fn read(spot: vec2<f32>, n: vec2<f32>) -> vec4<f32> {
    var at = spot;
    var k = 1.0;
    if (p.edge == 0u) {
        let c = clamp(at + 0.5, vec2<f32>(0.0), vec2<f32>(1.0)) * clamp(n + 0.5 - at, vec2<f32>(0.0), vec2<f32>(1.0));
        k = c.x * c.y;
    } else if (p.edge == 2u) {
        at = abs(at - 0.5);
        at = min(at, 2.0 * (n - 1.0) - at) + 0.5;
    }
    return textureSampleLevel(src, smp, at / n, 0.0) * k;
}

fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn streak(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(src));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var len = p.length;
    if (p.matte_on != 0.0) {
        len *= matte_k(xy);
    }
    let o = textureLoad(orig, xy, 0);
    if (len <= 1.0) {
        textureStore(dst, xy, o);
        return;
    }
    let n = vec2<f32>(size);
    let at = vec2<f32>(xy) + 0.5;
    let taps = min(ceil(len), p.count);
    let step = p.slope * (len / taps);
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < taps; i += 1.0) {
        acc += read(at + step * (i + 0.5 - 0.5 * taps), n);
    }
    textureStore(dst, xy, mix(o, acc / taps, p.mix_amt));
}

@compute @workgroup_size(8, 8)
fn streak_near(@builtin(global_invocation_id) gid: vec3<u32>) {
    let room = textureDimensions(dst);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let n = vec2<f32>(textureDimensions(src));
    let at = (vec2<f32>(gid.xy) + 0.5) / p.fine - p.pad;
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < p.count; i += 1.0) {
        acc += read(at + p.slope * (i + p.start), n);
    }
    textureStore(dst, vec2<i32>(gid.xy), acc / p.count);
}

@compute @workgroup_size(8, 8)
fn streak_far(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let inv = p.fine / vec2<f32>(textureDimensions(src));
    let at = vec2<f32>(xy) + 0.5 + p.pad;
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < p.count; i += 1.0) {
        acc += textureSampleLevel(src, smp, (at + p.slope * (i + p.start)) * inv, 0.0);
    }
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), acc / p.count, p.mix_amt));
}

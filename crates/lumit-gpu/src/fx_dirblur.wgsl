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

fn clear_of_edges(a: vec2<f32>, b: vec2<f32>, n: vec2<f32>) -> bool {
    return p.edge == 1u || (all(min(a, b) >= vec2<f32>(0.5)) && all(max(a, b) <= n - 0.5));
}

fn along(first: vec2<f32>, step: vec2<f32>, taps: f32, n: vec2<f32>) -> vec4<f32> {
    var acc = vec4<f32>(0.0);
    if (clear_of_edges(first, first + step * (taps - 1.0), n)) {
        let inv = 1.0 / n;
        let from_uv = first * inv;
        let step_uv = step * inv;
        for (var i = 0.0; i < taps; i += 1.0) {
            acc += textureSampleLevel(src, smp, from_uv + step_uv * i, 0.0);
        }
        return acc / taps;
    }
    for (var i = 0.0; i < taps; i += 1.0) {
        acc += read(first + step * i, n);
    }
    return acc / taps;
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
    let blurred = along(at + step * (0.5 - 0.5 * taps), step, taps, n);
    textureStore(dst, xy, mix(o, blurred, p.mix_amt));
}

fn straight(at: vec2<f32>, n: vec2<f32>) -> vec4<f32> {
    let reach = max(0.5 * p.count * max(abs(p.slope.x), abs(p.slope.y)), 0.5);
    let axis = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), abs(p.slope.x) > abs(p.slope.y));
    let whole = floor(reach - 0.5);
    let part = reach - 0.5 - whole;
    let pairs = floor(whole * 0.5);
    var acc = read(at, n);
    if (clear_of_edges(at - axis * (2.0 * pairs), at + axis * (2.0 * pairs), n)) {
        let inv = 1.0 / n;
        let mid = at * inv;
        let step_uv = axis * inv;
        for (var i = 0.0; i < pairs; i += 1.0) {
            let d = step_uv * (2.0 * i + 1.5);
            acc += (textureSampleLevel(src, smp, mid + d, 0.0) + textureSampleLevel(src, smp, mid - d, 0.0)) * 2.0;
        }
    } else {
        for (var i = 0.0; i < pairs; i += 1.0) {
            let d = axis * (2.0 * i + 1.5);
            acc += (read(at + d, n) + read(at - d, n)) * 2.0;
        }
    }
    let odd = whole - 2.0 * pairs;
    let last = odd + part;
    let d = axis * (2.0 * pairs + select(1.0, 1.0 + part / last, odd > 0.0));
    acc += (read(at + d, n) + read(at - d, n)) * last;
    return acc / (2.0 * reach);
}

@compute @workgroup_size(8, 8)
fn streak_near(@builtin(global_invocation_id) gid: vec3<u32>) {
    let room = textureDimensions(dst);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let n = vec2<f32>(textureDimensions(src));
    let at = (vec2<f32>(gid.xy) + 0.5) / p.fine - p.pad;
    if (p.fine.x * p.fine.y == 1.0) {
        textureStore(dst, vec2<i32>(gid.xy), straight(at, n));
        return;
    }
    textureStore(dst, vec2<i32>(gid.xy), along(at + p.slope * p.start, p.slope, p.count, n));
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
    let from_uv = (at + p.slope * p.start) * inv;
    let step_uv = p.slope * inv;
    var acc = vec4<f32>(0.0);
    for (var i = 0.0; i < p.count; i += 1.0) {
        acc += textureSampleLevel(src, smp, from_uv + step_uv * i, 0.0);
    }
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), acc / p.count, p.mix_amt));
}

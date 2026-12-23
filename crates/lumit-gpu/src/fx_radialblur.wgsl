struct Params {
    centre: vec2<f32>,
    pad: vec2<f32>,
    turn: vec2<f32>,
    span: f32,
    first: f32,
    count: f32,
    kind: u32,
    edge: u32,
    mix_amt: f32,
    fade: f32,
    power: f32,
    matte_on: f32,
    most: f32,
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

@compute @workgroup_size(8, 8)
fn radial_near(@builtin(global_invocation_id) gid: vec3<u32>) {
    let room = textureDimensions(dst);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let n = vec2<f32>(textureDimensions(src));
    let d = (vec2<f32>(gid.xy) + 0.5) - p.pad - p.centre;
    let far = length(d);
    var acc = vec4<f32>(0.0);
    if (p.kind == 1u) {
        let taps = max(ceil(far * p.span), 1.0);
        let step = p.span / taps;
        let c = cos(step);
        let s = sin(step);
        let a = -0.5 * (taps - 1.0) * step;
        var v = vec2<f32>(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a));
        for (var i = 0.0; i < taps; i += 1.0) {
            acc += read(p.centre + v, n);
            v = vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
        }
        textureStore(dst, vec2<i32>(gid.xy), acc / taps);
        return;
    }
    let lo = exp(-0.5 * p.span);
    let wide = exp(0.5 * p.span) - lo;
    if (p.kind == 0u) {
        let taps = max(ceil(far * wide), 1.0);
        for (var i = 0.0; i < taps; i += 1.0) {
            acc += read(p.centre + d * (lo + wide * (i + 0.5) / taps), n);
        }
        textureStore(dst, vec2<i32>(gid.xy), acc / taps);
        return;
    }
    let taps = max(ceil(far * wide), 1.0);
    var total = 0.0;
    for (var i = 0.0; i < taps; i += 1.0) {
        let s = lo + wide * (i + 0.5) / taps;
        let w = pow(s, p.power);
        acc += read(p.centre + d * s, n) * w;
        total += w;
    }
    textureStore(dst, vec2<i32>(gid.xy), acc / total);
}

@compute @workgroup_size(8, 8)
fn radial_far(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let n = vec2<f32>(textureDimensions(src));
    let inv = 1.0 / n;
    let at = p.centre + p.pad;
    let d = vec2<f32>(xy) + 0.5 - p.centre;
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    if (p.kind == 1u) {
        let c = p.turn.x;
        let s = p.turn.y;
        var v = vec2<f32>(d.x * cos(p.first) - d.y * sin(p.first), d.x * sin(p.first) + d.y * cos(p.first));
        for (var i = 0.0; i < p.count; i += 1.0) {
            acc += textureSampleLevel(src, smp, (at + v) * inv, 0.0);
            v = vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
        }
        total = p.count;
    } else {
        for (var i = 0.0; i < p.count; i += 1.0) {
            let s = exp(p.first + p.span * i);
            var w = s;
            if (p.kind == 2u) {
                let u = max(s - p.fade, 0.0);
                w *= u * u;
            }
            acc += textureSampleLevel(src, smp, (at + d * s) * inv, 0.0) * w;
            total += w;
        }
    }
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), acc / total, p.mix_amt));
}

fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn radial_blur(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(src));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let n = vec2<f32>(size);
    let d = vec2<f32>(xy) + 0.5 - p.centre;
    var k = p.span;
    if (p.matte_on != 0.0) {
        k *= matte_k(xy);
    }
    if (p.kind == 2u) {
        k = min(k, 1.0);
    }
    let o = textureLoad(orig, xy, 0);
    if (k <= 0.0) {
        textureStore(dst, xy, o);
        return;
    }
    let taps = clamp(ceil(k * length(d) + 1.0), 1.0, p.most);
    let step = k / taps;
    var acc = vec4<f32>(0.0);
    var total = taps;
    if (p.kind == 1u) {
        let c = cos(step);
        let s = sin(step);
        let a = 0.5 * (step - k);
        var v = vec2<f32>(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a));
        for (var i = 0.0; i < taps; i += 1.0) {
            acc += read(p.centre + v, n);
            v = vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
        }
    } else if (p.kind == 0u) {
        for (var i = 0.0; i < taps; i += 1.0) {
            acc += read(p.centre + d * (1.0 + (i + 0.5) * step - 0.5 * k), n);
        }
    } else {
        total = 0.0;
        for (var i = 0.0; i < taps; i += 1.0) {
            let u = (i + 0.5) / taps;
            let w = (1.0 - u) * (1.0 - u);
            acc += read(p.centre + d * (1.0 - u * k), n) * w;
            total += w;
        }
    }
    textureStore(dst, xy, mix(o, acc / total, p.mix_amt));
}

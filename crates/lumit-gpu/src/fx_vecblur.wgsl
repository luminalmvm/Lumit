struct Params {
    turn: vec2<f32>,
    length: f32,
    falloff: f32,
    reach: f32,
    mix_amt: f32,
    most: i32,
    edge: u32,
    from_channels: u32,
    chan_s: u32,
    chan_x: u32,
    chan_y: u32,
    constant_length: u32,
    follow: u32,
    direction: u32,
    invert: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var field: texture_2d<f32>;
@group(0) @binding(5) var smp: sampler;

fn channel_of(m: vec4<f32>, which: u32) -> f32 {
    switch (which) {
        case 1u: { return m.a; }
        case 2u: { return m.r; }
        case 3u: { return m.g; }
        case 4u: { return m.b; }
        default: { return m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722; }
    }
}

fn map_read(c: u32, at: vec2<f32>, inv: vec2<f32>) -> f32 {
    let v = channel_of(textureSampleLevel(src, smp, at * inv, 0.0), c);
    return select(v, 1.0 - v, p.invert != 0u);
}

@compute @workgroup_size(8, 8)
fn vector_field(@builtin(global_invocation_id) gid: vec3<u32>) {
    let room = textureDimensions(dst);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let inv = 1.0 / vec2<f32>(textureDimensions(src));
    let at = vec2<f32>(gid.xy) + 0.5;
    var v: vec2<f32>;
    if (p.from_channels != 0u) {
        v = 2.0 * vec2<f32>(map_read(p.chan_x, at, inv), map_read(p.chan_y, at, inv)) - 1.0;
    } else {
        let x = vec2<f32>(p.reach, 0.0);
        let y = x.yx;
        v = vec2<f32>(
            map_read(p.chan_s, at - y, inv) - map_read(p.chan_s, at + y, inv),
            map_read(p.chan_s, at + x, inv) - map_read(p.chan_s, at - x, inv),
        );
    }
    textureStore(dst, vec2<i32>(gid.xy), vec4<f32>(v, 0.0, 0.0));
}

fn turned(v: vec2<f32>) -> vec3<f32> {
    let mag = length(v);
    if (mag < 1e-5) {
        return vec3<f32>(0.0);
    }
    let u = v / mag;
    let strength = select(min(mag, 1.0), 1.0, p.constant_length != 0u);
    return vec3<f32>(u.x * p.turn.x - u.y * p.turn.y, u.x * p.turn.y + u.y * p.turn.x, strength);
}

fn read(spot: vec2<f32>, n: vec2<f32>, inv: vec2<f32>) -> vec4<f32> {
    if (p.edge == 1u) {
        return textureSampleLevel(src, smp, spot, 0.0);
    }
    var at = spot * n;
    var k = 1.0;
    if (p.edge == 0u) {
        let c = clamp(at + 0.5, vec2<f32>(0.0), vec2<f32>(1.0)) * clamp(n + 0.5 - at, vec2<f32>(0.0), vec2<f32>(1.0));
        k = c.x * c.y;
    } else {
        at = abs(at - 0.5);
        at = min(at, 2.0 * (n - 1.0) - at) + 0.5;
    }
    return textureSampleLevel(src, smp, at * inv, 0.0) * k;
}

@compute @workgroup_size(8, 8)
fn vector_blur(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(src));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let v0 = turned(textureLoad(field, xy, 0).xy);
    let len = p.length * v0.z;
    if (len < 0.02) {
        textureStore(dst, xy, o);
        return;
    }
    let n = vec2<f32>(size);
    let inv = 1.0 / n;
    let whole = max(floor(len + 0.5), 1.0);
    let taps = clamp(i32(select(whole, 2.0 * whole, len < 12.0)), 1, p.most);
    let nf = f32(taps);
    let step = inv * (len / nf);
    let mid = taps / 2;
    let both = p.direction == 0u;
    let fade = p.falloff * select(1.0, 2.0, both);
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    for (var walk = 0; walk < select(1, 2, both); walk++) {
        var u = 0.5 / nf;
        var count = taps;
        var side = select(1.0, -1.0, p.direction == 1u);
        if (both) {
            if (walk == 0) {
                u = (f32(mid) + 0.5) / nf - 0.5;
                count = taps - mid;
            } else {
                u = 0.5 - (f32(mid) - 0.5) / nf;
                count = mid;
                side = -1.0;
            }
        }
        var d = v0.xy * side;
        var at = (vec2<f32>(xy) + 0.5 + d * (u * len)) * inv;
        var w = 1.0 - fade * u;
        for (var j = 0; j < count; j++) {
            acc += read(at, n, inv) * w;
            total += w;
            w -= fade / nf;
            if (p.follow != 0u) {
                var v = vec2<f32>(0.0);
                if (SAME_READ && p.follow > 1u) {
                    v = pair_as_nvidia(field, smp, at, f32(p.follow - 1u));
                } else {
                    v = textureSampleLevel(field, smp, at, 0.0).xy;
                }
                let square = dot(v, v);
                if (square >= 1e-10) {
                    let nv = vec2<f32>(v.x * p.turn.x - v.y * p.turn.y, v.x * p.turn.y + v.y * p.turn.x);
                    d = nv * (inverseSqrt(square) * select(1.0, -1.0, dot(nv, d) < 0.0));
                }
            }
            at += d * step;
        }
    }
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + (acc / total) * p.mix_amt);
}

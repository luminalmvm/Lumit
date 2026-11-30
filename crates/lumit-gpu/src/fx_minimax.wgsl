struct Params {
    offset: vec2<i32>,
    max_on: u32,
    keep: u32,
    radius: i32,
    held: i32,
    from_dy: i32,
    to_dy: i32,
    picked: vec4<f32>,
    mix_amt: f32,
    along: array<vec4<i32>, 250>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

fn take(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    if (p.max_on != 0u) {
        return max(a, b);
    }
    return min(a, b);
}

fn tap(at: vec2<i32>) -> vec4<f32> {
    let c = clamp(at, vec2<i32>(0, 0), vec2<i32>(textureDimensions(src)) - vec2<i32>(1, 1));
    let v = textureLoad(src, c, 0);
    if (p.keep == 0u && any(c != at)) {
        return take(v, vec4<f32>(0.0));
    }
    return v;
}

fn three(at: vec2<i32>, off: vec2<i32>) -> vec4<f32> {
    return take(take(tap(at - off), tap(at)), tap(at + off));
}

fn outside(xy: vec2<i32>) -> bool {
    let size = vec2<i32>(textureDimensions(src));
    return xy.x >= size.x || xy.y >= size.y;
}

@compute @workgroup_size(8, 8)
fn sp_prep(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    let c = textureLoad(src, xy, 0);
    var straight = vec3<f32>(0.0);
    if (c.a > 0.0) {
        straight = c.rgb / c.a;
    }
    textureStore(dst, xy, vec4<f32>(straight, c.a));
}

@compute @workgroup_size(8, 8)
fn sp_grow(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    textureStore(dst, xy, three(xy, p.offset));
}

fn isqrt(n: i32) -> i32 {
    var w = i32(sqrt(f32(n)));
    if ((w + 1) * (w + 1) <= n) {
        w += 1;
    }
    if (w * w > n) {
        w -= 1;
    }
    return w;
}

@compute @workgroup_size(8, 8)
fn sp_ring(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    var found = textureLoad(orig, xy, 0);
    let n = p.radius * p.radius + p.radius;
    for (var dy = p.from_dy; dy <= p.to_dy; dy++) {
        let off = vec2<i32>(isqrt(n - dy * dy) - p.held, 0);
        found = take(found, three(xy - vec2<i32>(0, dy), off));
        found = take(found, three(xy + vec2<i32>(0, dy), off));
    }
    textureStore(dst, xy, found);
}

fn line_tap(found: vec4<f32>, at: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(textureDimensions(src));
    if (all(at >= vec2<i32>(0, 0)) && all(at < size)) {
        return take(found, textureLoad(src, at, 0));
    }
    if (p.keep != 0u) {
        return found;
    }
    return take(found, vec4<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn sp_line(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    var found = textureLoad(orig, xy, 0);
    for (var t = p.from_dy; t <= p.to_dy; t++) {
        let pair = p.along[(t - 1) / 2];
        var o = pair.xy;
        if ((t - 1) % 2 == 1) {
            o = pair.zw;
        }
        found = line_tap(found, xy + o);
        found = line_tap(found, xy - o);
    }
    textureStore(dst, xy, found);
}

@compute @workgroup_size(8, 8)
fn sp_finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    let o = textureLoad(orig, xy, 0);
    var was = vec4<f32>(0.0, 0.0, 0.0, o.a);
    if (o.a > 0.0) {
        was = vec4<f32>(o.rgb / o.a, o.a);
    }
    let v = select(was, textureLoad(src, xy, 0), p.picked > vec4<f32>(0.5));
    let made = vec4<f32>(v.rgb * v.a, v.a);
    textureStore(dst, xy, o * (1.0 - p.mix_amt) + made * p.mix_amt);
}

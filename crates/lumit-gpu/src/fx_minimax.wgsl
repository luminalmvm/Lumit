struct Params {
    offset: vec2<i32>,
    max_on: u32,
    keep: u32,
    count: i32,
    begin: u32,
    none: f32,
    mix_amt: f32,
    picked: vec4<f32>,
    reach: vec2<i32>,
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

fn way() -> f32 {
    return select(-1.0, 1.0, p.max_on != 0u);
}

fn clear_of_edges(at: vec2<i32>) -> bool {
    return all(at >= p.reach) && all(at + p.reach < vec2<i32>(textureDimensions(src)));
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
    if (clear_of_edges(xy)) {
        let ends = max(way() * textureLoad(src, xy - p.offset, 0), way() * textureLoad(src, xy + p.offset, 0));
        textureStore(dst, xy, way() * max(ends, way() * textureLoad(src, xy, 0)));
        return;
    }
    textureStore(dst, xy, three(xy, p.offset));
}

fn listed(t: i32) -> vec2<i32> {
    let pair = p.along[t / 2];
    return select(pair.xy, pair.zw, t % 2 == 1);
}

fn most(found: vec4<f32>, a: vec2<i32>, b: vec2<i32>, c: vec2<i32>, d: vec2<i32>) -> vec4<f32> {
    let ab = max(way() * textureLoad(src, a, 0), way() * textureLoad(src, b, 0));
    let cd = max(way() * textureLoad(src, c, 0), way() * textureLoad(src, d, 0));
    return max(found, max(ab, cd));
}

@compute @workgroup_size(8, 8)
fn sp_ring(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (outside(xy)) {
        return;
    }
    var found = textureLoad(orig, xy, 0);
    if (clear_of_edges(xy)) {
        found = way() * found;
        for (var t = 0; t < p.count; t++) {
            let o = listed(t);
            let across = vec2<i32>(o.x, -o.y);
            found = most(found, xy + o, xy - o, xy + across, xy - across);
        }
        textureStore(dst, xy, way() * found);
        return;
    }
    for (var t = 0; t < p.count; t++) {
        let o = listed(t);
        let across = vec2<i32>(o.x, -o.y);
        found = take(found, take(tap(xy + o), tap(xy - o)));
        found = take(found, take(tap(xy + across), tap(xy - across)));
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
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var found = vec4<f32>(p.none);
    if (p.begin != 0u) {
        found = textureLoad(orig, xy, 0);
    }
    let at = xy + p.offset;
    if (clear_of_edges(at)) {
        found = way() * found;
        for (var i = 0; i < (p.count + 3) / 4; i++) {
            let a = p.along[2 * i];
            let b = p.along[2 * i + 1];
            found = most(found, at + a.xy, at + a.zw, at + b.xy, at + b.zw);
        }
        textureStore(dst, xy, way() * found);
        return;
    }
    for (var t = 0; t < p.count; t++) {
        found = line_tap(found, at + listed(t));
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

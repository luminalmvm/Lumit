struct Params {
    dir: vec2<f32>,
    mix_amt: f32,
    edge: u32,
    levels: i32,
    radii: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var matte: texture_2d<f32>;
@group(0) @binding(5) var smp: sampler;
@group(0) @binding(6) var small: texture_2d<f32>;

const MARGIN: i32 = 3;
const SOFT: f32 = 0.7;
const FIRST: i32 = 2;

fn along(v: vec2<f32>) -> f32 {
    return select(v.y, v.x, p.dir.x > 0.5);
}

fn point(at: f32, row: f32) -> vec2<f32> {
    return select(vec2<f32>(row, at), vec2<f32>(at, row), p.dir.x > 0.5);
}

fn room(level: i32, n: i32) -> i32 {
    return ((n + (1i << u32(level)) - 1) >> u32(level)) + 2 * MARGIN;
}

fn read(at: f32, row: f32, n: f32, inv: vec2<f32>) -> vec4<f32> {
    let k = select(1.0, clamp(at + 1.0, 0.0, 1.0) * clamp(n - at, 0.0, 1.0), p.edge == 0u);
    return textureSampleLevel(src, smp, point(clamp(at, 0.0, n - 1.0) + 0.5, row) * inv, 0.0) * k;
}

fn gauss(node: f32, row: f32, sigma: f32, reach: f32, n: f32, inv: vec2<f32>) -> vec4<f32> {
    let s = -0.5 / (sigma * sigma);
    let turn = exp(2.0 * s);
    var fall = exp(3.0 * s);
    var a = exp(s);
    var acc = read(node, row, n, inv);
    var total = 0.5;
    for (var i = 1.0; i <= reach; i += 2.0) {
        let b = select(a * fall, 0.0, i + 1.0 > reach);
        let w = max(a + b, 1e-30);
        let d = i + b / w;
        acc += (read(node + d, row, n, inv) + read(node - d, row, n, inv)) * w;
        total += w;
        a *= fall * fall * turn;
        fall *= turn * turn;
    }
    return acc / (2.0 * total);
}

@compute @workgroup_size(8, 8)
fn vary_shrink(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(dst);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let full = vec2<f32>(textureDimensions(src));
    let n = along(full);
    let g = vec2<f32>(gid.xy);
    let whole = i32(p.radii.x);
    let base = i32(p.radii.y);
    var j = i32(along(g));
    var level = FIRST;
    while (level < p.levels && j >= room(level, whole)) {
        j -= room(level, whole);
        level++;
    }
    let step = f32(1i << u32(level - base));
    let node = (f32(j - MARGIN) + 0.5) * step - 0.5 + f32(min(base, 1) * MARGIN);
    let row = along(g.yx) + 0.5;
    if (level == base) {
        textureStore(dst, vec2<i32>(gid.xy), read(node, row, n, 1.0 / full));
        return;
    }
    let sigma = SOFT * sqrt(step * step - f32(min(base, 1)));
    let s = -0.5 / (sigma * sigma);
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    let reach = ceil(3.0 * sigma);
    for (var i = 1.0; i <= reach; i += 2.0) {
        let near = i - 0.5;
        let a = exp(s * near * near);
        let b = exp(s * (near + 1.0) * (near + 1.0));
        let d = near + b / (a + b);
        acc += (read(node + d, row, n, 1.0 / full) + read(node - d, row, n, 1.0 / full)) * (a + b);
        total += 2.0 * (a + b);
    }
    textureStore(dst, vec2<i32>(gid.xy), acc / total);
}

fn blur_sigma(radius: f32) -> f32 {
    let r = max(radius, 1e-2);
    return max(0.5 * r * sqrt(1.0 - 0.2263 * exp(-(1.62 + 0.5 / r) / r)), 1e-3);
}

fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

fn spread(level: i32, sigma: f32, x: f32, row: f32, n: i32) -> vec4<f32> {
    let step = f32(1i << u32(level));
    let soft = sqrt(sigma * sigma - SOFT * SOFT * step * step) / step;
    var first = 0;
    for (var l = FIRST; l < level; l++) {
        first += room(l, n);
    }
    let lo = f32(first) + 0.5;
    let hi = f32(first + room(level, n)) - 0.5;
    let inv = 1.0 / vec2<f32>(textureDimensions(small));
    let u = (x + 0.5) / step - 0.5;
    let f = fract(u);
    let base = lo + f32(MARGIN) + floor(u);
    let s = -0.5 / (soft * soft);
    let pairs = ceil(1.5 * soft);
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0.0; k < pairs; k += 1.0) {
        let l = vec2<f32>(f, f + 1.0) + 2.0 * k;
        let r = vec2<f32>(1.0 - f, 2.0 - f) + 2.0 * k;
        let wl = exp(s * l * l);
        let wr = exp(s * r * r);
        let a = wl.x + wl.y;
        let b = wr.x + wr.y;
        let left = clamp(base - 2.0 * k - wl.y / a, lo, hi);
        let right = clamp(base + 1.0 + 2.0 * k + wr.y / b, lo, hi);
        acc += textureSampleLevel(small, smp, point(left, row) * inv, 0.0) * a;
        acc += textureSampleLevel(small, smp, point(right, row) * inv, 0.0) * b;
        total += a + b;
    }
    return acc / total;
}

fn blurred(xy: vec2<i32>, radius: f32) -> vec4<f32> {
    let sigma = blur_sigma(radius);
    let full = vec2<f32>(textureDimensions(src));
    let g = vec2<f32>(xy);
    let row = along(g.yx) + 0.5;
    var level = FIRST;
    while (level < p.levels && sigma >= f32(4i << u32(level))) {
        level++;
    }
    if (p.levels < FIRST || sigma < 8.0) {
        return gauss(along(g), row, sigma, max(floor(3.0 * sigma), 1.0), along(full), 1.0 / full);
    }
    return spread(level, sigma, along(g), row, i32(along(full)));
}

fn varied(xy: vec2<i32>) -> vec4<f32> {
    let strength = matte_k(xy);
    var out = textureLoad(src, xy, 0);
    var done = p.radii * strength < vec4<f32>(1e-2);
    for (var c = 0u; c < 4u; c++) {
        if (done[c]) {
            continue;
        }
        let same = p.radii == vec4<f32>(p.radii[c]);
        out = select(out, blurred(xy, p.radii[c] * strength), same);
        done = done | same;
    }
    return out;
}

@compute @workgroup_size(8, 8)
fn vary_across(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(dst);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    textureStore(dst, xy, varied(xy));
}

@compute @workgroup_size(8, 8)
fn vary_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(dst);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), varied(xy), p.mix_amt));
}

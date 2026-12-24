struct Params {
    dir: vec2<f32>,
    sigma: f32,
    reach: f32,
    step: f32,
    edge: u32,
    mix_amt: f32,
    lead: f32,
    channels: vec4<f32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(5) var smp: sampler;

fn read(at: f32, row: f32, n: f32, inv: vec2<f32>) -> vec4<f32> {
    var x = at;
    var k = 1.0;
    if (p.edge == 0u) {
        k = clamp(x + 1.0, 0.0, 1.0) * clamp(n - x, 0.0, 1.0);
    } else if (p.edge == 2u) {
        x = abs(x);
        x = min(x, 2.0 * (n - 1.0) - x);
    }
    x = clamp(x, 0.0, n - 1.0) + 0.5;
    let uv = select(vec2<f32>(row, x), vec2<f32>(x, row), p.dir.x > 0.5) * inv;
    return textureSampleLevel(src, smp, uv, 0.0) * k;
}

const MOST_PAIRS: u32 = 64u;
var<workgroup> pairs: array<vec2<f32>, MOST_PAIRS>;

fn pair_of_taps(k: u32) -> vec2<f32> {
    let i = 1.0 + 2.0 * f32(k);
    let s = -0.5 / (p.sigma * p.sigma);
    let a = exp(s * i * i);
    let b = select(exp(s * (i + 1.0) * (i + 1.0)), 0.0, i + 1.0 > p.reach);
    let w = max(a + b, 1e-30);
    return vec2<f32>(i + b / w, w);
}

fn gather(xy: vec2<u32>, li: u32) -> vec4<f32> {
    let size = vec2<f32>(textureDimensions(src));
    let inv = 1.0 / size;
    let across = p.dir.x > 0.5;
    let n = select(size.y, size.x, across);
    let count = u32((p.reach + 1.0) * 0.5);
    if (li < min(count, MOST_PAIRS)) {
        pairs[li] = pair_of_taps(li);
    }
    workgroupBarrier();
    let node = (select(f32(xy.y), f32(xy.x), across) - p.lead) * p.step;
    let row = select(f32(xy.x), f32(xy.y), across) + 0.5;
    var total = 1.0;
    if (count <= MOST_PAIRS && node >= p.reach && node + p.reach <= n - 1.0) {
        let axis = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), across) * inv;
        let mid = select(vec2<f32>(row, node + 0.5), vec2<f32>(node + 0.5, row), across) * inv;
        var acc = textureSampleLevel(src, smp, mid, 0.0);
        for (var k = 0u; k < count; k++) {
            let t = pairs[k];
            let before = textureSampleLevel(src, smp, mid - axis * t.x, 0.0);
            acc += (before + textureSampleLevel(src, smp, mid + axis * t.x, 0.0)) * t.y;
            total += 2.0 * t.y;
        }
        return acc / total;
    }
    var acc = read(node, row, n, inv);
    for (var k = 0u; k < count; k++) {
        let t = pair_of_taps(k);
        acc += (read(node + t.x, row, n, inv) + read(node - t.x, row, n, inv)) * t.y;
        total += 2.0 * t.y;
    }
    return acc / total;
}

@compute @workgroup_size(8, 8)
fn blur_down(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let room = textureDimensions(dst);
    let blurred = gather(gid.xy, li);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    textureStore(dst, vec2<i32>(gid.xy), blurred);
}

@compute @workgroup_size(8, 8)
fn blur_across(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let room = textureDimensions(dst);
    let blurred = gather(gid.xy, li);
    if (gid.x >= room.x || gid.y >= room.y) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), blurred, p.channels * p.mix_amt));
}

fn cubic(t: f32) -> vec4<f32> {
    let a = t * t;
    let b = a * t;
    return vec4<f32>(
        -0.5 * b + a - 0.5 * t,
        1.5 * b - 2.5 * a + 1.0,
        -1.5 * b + 2.0 * a + 0.5 * t,
        0.5 * b - 0.5 * a,
    );
}

@compute @workgroup_size(8, 8)
fn blur_up(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let u = vec2<f32>(xy) / p.step;
    let at = floor(u);
    let wx = cubic(u.x - at.x);
    let wy = cubic(u.y - at.y);
    let c = vec2<i32>(at);
    let last = vec2<i32>(textureDimensions(src)) - 1;
    var acc = vec4<f32>(0.0);
    var low = vec4<f32>(0.0);
    for (var j = 0; j < 4; j++) {
        let y = min(c.y + j, last.y);
        let a = textureLoad(src, vec2<i32>(min(c.x, last.x), y), 0);
        let b = textureLoad(src, vec2<i32>(min(c.x + 1, last.x), y), 0);
        let d = textureLoad(src, vec2<i32>(min(c.x + 2, last.x), y), 0);
        let e = textureLoad(src, vec2<i32>(min(c.x + 3, last.x), y), 0);
        acc += wy[j] * (a * wx.x + b * wx.y + d * wx.z + e * wx.w);
        low = min(low, min(min(a, b), min(d, e)));
    }
    let o = textureLoad(orig, xy, 0);
    textureStore(dst, xy, mix(o, max(acc, low), p.channels * p.mix_amt));
}

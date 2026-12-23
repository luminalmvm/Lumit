// The halo a glow builds once Falloff is above 0 (docs/08 §3.3), and the grid
// a wide gaussian halo or depth of field is blurred on. Each exponential is
// shrunk onto its own grid with a tent, convolved there and scaled back up, as
// lumit_core::fx::cpu::glow_exponential does, but the grids sit side by side in
// one picture so that each pass runs once for all of them.
//
// The round exponential is the sum of five separable kernels to within 5e-5 of
// its weight, so it is read along rows and then along columns, five sums each.

struct Grid {
    step: f32,    // full-size pixels a texel
    weight: f32,
    x: i32,       // where it starts side by side, and stacked
    y: i32,
    size: vec2<i32>,
    spare: vec2<i32>,
};

struct Params {
    count: i32,
    first: u32,   // 1 = the halo is empty, so it isn't read
    from_row: i32, // the first row this band of the convolution makes
    rows: i32,
    grids: array<Grid, 5>,
    taps: array<array<array<vec4<f32>, 2>, 17>, 5>,
    scale: array<array<vec4<f32>, 2>, 5>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var halo: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(5) var part: texture_storage_2d<rgba16float, write>;

const MOST: f32 = 65504.0;
const REACH: i32 = 16;
const TILE: i32 = 64;
const SPAN: i32 = 96;
const TERMS: i32 = 5;

var<workgroup> line: array<vec4<f32>, 480>; // SPAN · TERMS

fn keep(xy: vec2<i32>, v: vec4<f32>) {
    textureStore(part, xy, clamp(v, vec4<f32>(-MOST), vec4<f32>(MOST)));
}

fn grid_across(x: i32) -> i32 {
    var k = p.count - 1;
    while (k > 0 && x < p.grids[k].x) {
        k--;
    }
    return k;
}

fn grid_down(y: i32) -> i32 {
    var k = p.count - 1;
    while (k > 0 && y < p.grids[k].y) {
        k--;
    }
    return k;
}

fn tent(j: i32, step: f32, from_xy: vec2<i32>, along: vec2<i32>, len: i32) -> vec4<f32> {
    let c = (f32(j) + 0.5) * step - 0.5;
    let lo = i32(floor(c - step)) + 1;
    let hi = i32(ceil(c + step)) - 1;
    var acc = vec4<f32>(0.0);
    var ws = 0.0;
    for (var i = lo; i <= hi; i++) {
        let wt = 1.0 - abs(f32(i) - c) / step;
        if (wt > 0.0) {
            acc += wt * textureLoad(src, from_xy + along * clamp(i, 0, len - 1), 0);
            ws += wt;
        }
    }
    return acc / ws;
}

@compute @workgroup_size(8, 8)
fn shrink_across(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(src));
    let k = grid_across(xy.x);
    let g = p.grids[k];
    let j = xy.x - g.x;
    if (j < g.size.x && xy.y < size.y) {
        keep(xy, tent(j, g.step, vec2<i32>(0, xy.y), vec2<i32>(1, 0), size.x));
    }
}

@compute @workgroup_size(8, 8)
fn shrink_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let g = p.grids[grid_across(xy.x)];
    if (xy.x - g.x < g.size.x && xy.y < g.size.y) {
        let len = i32(textureDimensions(src).y);
        keep(xy, tent(xy.y, g.step, vec2<i32>(xy.x, 0), vec2<i32>(0, 1), len));
    }
}

@compute @workgroup_size(64)
fn convolve_across(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let t = i32(lid);
    let first = i32(wg.x) * TILE;
    let row = i32(wg.y);
    let k = grid_across(first);
    let g = p.grids[k];
    let y = max(p.from_row - REACH, 0) + row;
    let shown = y < g.size.y;
    for (var i = t; i < SPAN; i += TILE) {
        let x = clamp(first - g.x + i - REACH, 0, g.size.x - 1);
        line[i] = textureLoad(src, vec2<i32>(g.x + x, min(y, g.size.y - 1)), 0);
    }
    workgroupBarrier();
    if (!shown || first - g.x + t >= g.size.x) {
        return;
    }
    let at = t + REACH;
    let mid = line[at];
    let w = p.taps[k][0];
    var a0 = mid * w[0].x;
    var a1 = mid * w[0].y;
    var a2 = mid * w[0].z;
    var a3 = mid * w[0].w;
    var a4 = mid * w[1].x;
    for (var i = 1; i <= REACH; i++) {
        let two = line[at - i] + line[at + i];
        let w = p.taps[k][i];
        a0 += two * w[0].x;
        a1 += two * w[0].y;
        a2 += two * w[0].z;
        a3 += two * w[0].w;
        a4 += two * w[1].x;
    }
    let xy = vec2<i32>(first + t, row);
    let down = vec2<i32>(0, p.rows + 2 * REACH);
    keep(xy, a0);
    keep(xy + down, a1);
    keep(xy + down * 2, a2);
    keep(xy + down * 3, a3);
    keep(xy + down * 4, a4);
}

@compute @workgroup_size(64)
fn convolve_down(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let t = i32(lid);
    let x = i32(wg.x);
    let first = p.from_row + i32(wg.y) * TILE;
    let k = grid_across(x);
    let g = p.grids[k];
    let top = max(p.from_row - REACH, 0);
    for (var i = t; i < SPAN * TERMS; i += TILE) {
        let y = clamp(first + i % SPAN - REACH, 0, g.size.y - 1) - top;
        let term = (i / SPAN) * (p.rows + 2 * REACH);
        line[i] = textureLoad(src, vec2<i32>(x, y + term), 0);
    }
    workgroupBarrier();
    let y = first + t;
    if (x - g.x >= g.size.x || y >= min(g.size.y, p.from_row + p.rows)) {
        return;
    }
    let at = t + REACH;
    let b1 = SPAN + at;
    let b2 = 2 * SPAN + at;
    let b3 = 3 * SPAN + at;
    let b4 = 4 * SPAN + at;
    let w = p.taps[k][0];
    var a0 = line[at] * w[0].x;
    var a1 = line[b1] * w[0].y;
    var a2 = line[b2] * w[0].z;
    var a3 = line[b3] * w[0].w;
    var a4 = line[b4] * w[1].x;
    for (var i = 1; i <= REACH; i++) {
        let w = p.taps[k][i];
        a0 += (line[at - i] + line[at + i]) * w[0].x;
        a1 += (line[b1 - i] + line[b1 + i]) * w[0].y;
        a2 += (line[b2 - i] + line[b2 + i]) * w[0].z;
        a3 += (line[b3 - i] + line[b3 + i]) * w[0].w;
        a4 += (line[b4 - i] + line[b4 + i]) * w[1].x;
    }
    let s = p.scale[k];
    keep(
        vec2<i32>(x, y),
        a0 * s[0].x + a1 * s[0].y + a2 * s[0].z + a3 * s[0].w + a4 * s[1].x,
    );
}

fn catmull_rom(f: f32) -> vec4<f32> {
    let a = vec4<f32>(1.0 + f, f, 1.0 - f, 2.0 - f);
    let near = (1.5 * a - 2.5) * a * a + 1.0;
    let far = ((-0.5 * a + 2.5) * a - 4.0) * a + 2.0;
    return vec4<f32>(far.x, near.y, near.z, far.w);
}

@compute @workgroup_size(8, 8)
fn grow_across(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let g = p.grids[grid_down(xy.y)];
    let y = xy.y - g.y;
    if (y >= g.size.y) {
        return;
    }
    let u = (f32(xy.x) + 0.5) / g.step - 0.5;
    let j = i32(floor(u));
    let w = catmull_rom(u - floor(u));
    let x = g.x + clamp(vec4<i32>(j - 1, j, j + 1, j + 2), vec4<i32>(0), vec4<i32>(g.size.x - 1));
    let acc = w.x * textureLoad(src, vec2<i32>(x.x, y), 0)
        + w.y * textureLoad(src, vec2<i32>(x.y, y), 0)
        + w.z * textureLoad(src, vec2<i32>(x.z, y), 0)
        + w.w * textureLoad(src, vec2<i32>(x.w, y), 0);
    keep(xy, acc);
}

// A halo never takes light away.
@compute @workgroup_size(8, 8)
fn grow_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let size = vec2<i32>(textureDimensions(dst));
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    var sum = vec4<f32>(0.0);
    if (p.first == 0u) {
        sum = textureLoad(halo, xy, 0);
    }
    for (var k = 0; k < p.count; k++) {
        let g = p.grids[k];
        let v = (f32(xy.y) + 0.5) / g.step - 0.5;
        let j = i32(floor(v));
        let w = catmull_rom(v - floor(v));
        let y = g.y + clamp(vec4<i32>(j - 1, j, j + 1, j + 2), vec4<i32>(0), vec4<i32>(g.size.y - 1));
        let acc = w.x * textureLoad(src, vec2<i32>(xy.x, y.x), 0)
            + w.y * textureLoad(src, vec2<i32>(xy.x, y.y), 0)
            + w.z * textureLoad(src, vec2<i32>(xy.x, y.z), 0)
            + w.w * textureLoad(src, vec2<i32>(xy.x, y.w), 0);
        sum += g.weight * max(acc, vec4<f32>(0.0));
    }
    textureStore(dst, xy, sum);
}

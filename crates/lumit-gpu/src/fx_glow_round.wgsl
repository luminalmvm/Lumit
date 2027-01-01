struct Params {
    taps: array<array<vec4<f32>, 2>, 17>,
    scale: array<vec4<f32>, 2>,
    from_row: i32,
    rows: i32,
    reach: i32,
    spare: i32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;

const REACH: i32 = 16;
const TILE: i32 = 64;
const SPAN: i32 = 96;
const TERMS: i32 = 5;

var<workgroup> line: array<vec4<f32>, 480>;

@compute @workgroup_size(64)
fn round_across(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let size = vec2<i32>(textureDimensions(src));
    let t = i32(lid);
    let first = i32(wg.x) * TILE;
    let row = i32(wg.y);
    let y = clamp(p.from_row - REACH + row, 0, size.y - 1);
    for (var i = t; i < SPAN; i += TILE) {
        line[i] = textureLoad(src, vec2<i32>(clamp(first + i - REACH, 0, size.x - 1), y), 0);
    }
    workgroupBarrier();
    if (first + t >= size.x) {
        return;
    }
    let at = t + REACH;
    let mid = line[at];
    let w = p.taps[0];
    var a0 = mid * w[0].x;
    var a1 = mid * w[0].y;
    var a2 = mid * w[0].z;
    var a3 = mid * w[0].w;
    var a4 = mid * w[1].x;
    for (var i = 1; i <= p.reach; i++) {
        let two = line[at - i] + line[at + i];
        let w = p.taps[i];
        a0 += two * w[0].x;
        a1 += two * w[0].y;
        a2 += two * w[0].z;
        a3 += two * w[0].w;
        a4 += two * w[1].x;
    }
    let xy = vec2<i32>(first + t, row);
    let down = vec2<i32>(0, p.rows + 2 * REACH);
    textureStore(dst, xy, a0);
    textureStore(dst, xy + down, a1);
    textureStore(dst, xy + down * 2, a2);
    textureStore(dst, xy + down * 3, a3);
    textureStore(dst, xy + down * 4, a4);
}

@compute @workgroup_size(64)
fn round_down(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let size = vec2<i32>(textureDimensions(dst));
    let t = i32(lid);
    let x = i32(wg.x);
    let first = i32(wg.y) * TILE;
    let tall = p.rows + 2 * REACH;
    for (var i = t; i < SPAN * TERMS; i += TILE) {
        let y = min(first + i % SPAN, tall - 1) + (i / SPAN) * tall;
        line[i] = textureLoad(src, vec2<i32>(x, y), 0);
    }
    workgroupBarrier();
    let y = first + t;
    if (x >= size.x || y >= p.rows || p.from_row + y >= size.y) {
        return;
    }
    let b0 = t + REACH;
    let b1 = SPAN + b0;
    let b2 = 2 * SPAN + b0;
    let b3 = 3 * SPAN + b0;
    let b4 = 4 * SPAN + b0;
    let w = p.taps[0];
    var a0 = line[b0] * w[0].x;
    var a1 = line[b1] * w[0].y;
    var a2 = line[b2] * w[0].z;
    var a3 = line[b3] * w[0].w;
    var a4 = line[b4] * w[1].x;
    for (var i = 1; i <= p.reach; i++) {
        let w = p.taps[i];
        a0 += (line[b0 - i] + line[b0 + i]) * w[0].x;
        a1 += (line[b1 - i] + line[b1 + i]) * w[0].y;
        a2 += (line[b2 - i] + line[b2 + i]) * w[0].z;
        a3 += (line[b3 - i] + line[b3 + i]) * w[0].w;
        a4 += (line[b4 - i] + line[b4 + i]) * w[1].x;
    }
    let s = p.scale;
    let sum = a0 * s[0].x + a1 * s[0].y + a2 * s[0].z + a3 * s[0].w + a4 * s[1].x;
    textureStore(dst, vec2<i32>(x, p.from_row + y), sum);
}

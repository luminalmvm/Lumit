struct Sizes {
    w: u32,
    h: u32,
    out_w: u32,
    out_h: u32,
    stride: u32,
    turn: f32,
    pad0: u32,
    pad1: u32,
}

const OCC_ABS: f32 = 1.5;
const OCC_REL: f32 = 0.05;
const VALID_DIM: f32 = 0.4;

@group(0) @binding(0) var<uniform> P: Sizes;
@group(0) @binding(1) var<storage, read> field: array<f32>;
@group(0) @binding(2) var<storage, read> other: array<f32>;
@group(0) @binding(3) var<storage, read_write> raw: array<f32>;
@group(0) @binding(4) var<storage, read_write> trust: array<f32>;
@group(0) @binding(5) var measured: texture_storage_2d<rgba32float, write>;

struct Corners {
    i: vec4u,
    k: vec4f,
}

fn corners(xf: f32, yf: f32) -> Corners {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(x);
    let y0 = u32(y);
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    return Corners(
        vec4u(y0 * P.w + x0, y0 * P.w + x1, y1 * P.w + x0, y1 * P.w + x1),
        vec4f((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy),
    );
}

fn vector(i: u32) -> vec2f {
    return vec2f(field[i * P.stride], field[i * P.stride + 1u]);
}

fn back(i: u32) -> vec2f {
    return vec2f(other[i * P.stride], other[i * P.stride + 1u]);
}

@compute @workgroup_size(8, 8)
fn agree(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = gid.y * P.w + gid.x;
    let f = vector(i);
    let c = corners(f32(gid.x) + f.x, f32(gid.y) + f.y);
    let g = back(c.i.x) * c.k.x + back(c.i.y) * c.k.y + back(c.i.z) * c.k.z + back(c.i.w) * c.k.w;
    let allowed = max(OCC_REL * (length(f) + length(g)), OCC_ABS);
    let unexplained = P.stride == 4u && field[i * 4u + 2u] < 0.5;
    raw[i] = clamp(1.0 - length(f + g) / allowed, 0.0, 1.0) * select(1.0, VALID_DIM, unexplained);
}

@compute @workgroup_size(8, 8)
fn soften(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    var sum = 0.0;
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let q = clamp(vec2i(gid.xy) + vec2i(ox, oy), vec2i(0), vec2i(vec2u(P.w, P.h)) - 1);
            sum += raw[u32(q.y) * P.w + u32(q.x)];
        }
    }
    trust[gid.y * P.w + gid.x] = sum / 9.0;
}

@compute @workgroup_size(8, 8)
fn spread(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.out_w || gid.y >= P.out_h) {
        return;
    }
    let c = corners(
        f32(gid.x) * f32(P.w) / f32(P.out_w),
        f32(gid.y) * f32(P.h) / f32(P.out_h),
    );
    let v = vector(c.i.x) * c.k.x + vector(c.i.y) * c.k.y + vector(c.i.z) * c.k.z
        + vector(c.i.w) * c.k.w;
    let t = dot(vec4f(trust[c.i.x], trust[c.i.y], trust[c.i.z], trust[c.i.w]), c.k);
    let scale = P.turn * f32(P.out_w) / f32(P.w);
    textureStore(measured, gid.xy, vec4f(v * scale, clamp(t, 0.0, 1.0), 0.0));
}

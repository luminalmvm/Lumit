struct Params {
    w: u32,
    h: u32,
    sw: u32,
    sh: u32,
    at: u32,
    base: u32,
    ow: u32,
    oh: u32,
    sign: f32,
    still: u32,
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> f_in: array<vec4f>;
@group(0) @binding(2) var<storage, read> g_in: array<vec4f>;
@group(0) @binding(3) var<storage, read> c_in: array<f32>;
@group(0) @binding(4) var<storage, read_write> pyramid: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> out_c: array<f32>;
@group(0) @binding(6) var<storage, read_write> out_v: array<vec4f>;

const OCC_ABS: f32 = 1.5;
const OCC_REL: f32 = 0.05;
const VALID_DIM: f32 = 0.4;

fn sample_g(xf: f32, yf: f32) -> vec2f {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = g_in[y0 * P.w + x0].xy * (1.0 - fx) + g_in[y0 * P.w + x1].xy * fx;
    let b = g_in[y1 * P.w + x0].xy * (1.0 - fx) + g_in[y1 * P.w + x1].xy * fx;
    return a * (1.0 - fy) + b * fy;
}

@compute @workgroup_size(8, 8)
fn agree(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = gid.y * P.w + gid.x;
    let f = f_in[i];
    let g = sample_g(f32(gid.x) + f.x, f32(gid.y) + f.y);
    let thr = max(OCC_REL * (length(f.xy) + length(g)), OCC_ABS);
    let agreed = clamp(1.0 - length(f.xy + g) / thr, 0.0, 1.0);
    out_c[i] = agreed * select(VALID_DIM, 1.0, f.z > 0.5);
}

@compute @workgroup_size(8, 8)
fn soften(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    var acc = 0.0;
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let qx = u32(clamp(i32(gid.x) + ox, 0, i32(P.w) - 1));
            let qy = u32(clamp(i32(gid.y) + oy, 0, i32(P.h) - 1));
            acc += c_in[qy * P.w + qx];
        }
    }
    out_c[gid.y * P.w + gid.x] = acc / 9.0;
}

fn weighted(i: u32) -> vec3f {
    let c = clamp(c_in[i], 0.0, 1.0);
    return vec3f(f_in[i].xy * c, c);
}

fn normalised(s: vec3f) -> vec2f {
    if (s.z > 0.0) {
        return s.xy / s.z;
    }
    return vec2f(0.0);
}

@compute @workgroup_size(8, 8)
fn push_first(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    var sum = vec3f(0.0);
    var count = 0.0;
    for (var y = gid.y * 2u; y < min(gid.y * 2u + 2u, P.sh); y++) {
        for (var x = gid.x * 2u; x < min(gid.x * 2u + 2u, P.sw); x++) {
            sum += weighted(y * P.sw + x);
            count += 1.0;
        }
    }
    pyramid[P.at + gid.y * P.w + gid.x] = vec4f(sum / count, 0.0);
}

@compute @workgroup_size(8, 8)
fn push(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    var sum = vec3f(0.0);
    var count = 0.0;
    for (var y = gid.y * 2u; y < min(gid.y * 2u + 2u, P.sh); y++) {
        for (var x = gid.x * 2u; x < min(gid.x * 2u + 2u, P.sw); x++) {
            sum += pyramid[P.base + y * P.sw + x].xyz;
            count += 1.0;
        }
    }
    pyramid[P.at + gid.y * P.w + gid.x] = vec4f(sum / count, 0.0);
}

fn above(gid: vec3u) -> vec2f {
    let fx = clamp((f32(gid.x) + 0.5) / 2.0 - 0.5, 0.0, f32(P.sw - 1u));
    let fy = clamp((f32(gid.y) + 0.5) / 2.0 - 0.5, 0.0, f32(P.sh - 1u));
    let x0 = u32(floor(fx));
    let y0 = u32(floor(fy));
    let x1 = min(x0 + 1u, P.sw - 1u);
    let y1 = min(y0 + 1u, P.sh - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let a = pyramid[P.base + y0 * P.sw + x0].xy * (1.0 - tx)
        + pyramid[P.base + y0 * P.sw + x1].xy * tx;
    let b = pyramid[P.base + y1 * P.sw + x0].xy * (1.0 - tx)
        + pyramid[P.base + y1 * P.sw + x1].xy * tx;
    return a * (1.0 - ty) + b * ty;
}

@compute @workgroup_size(8, 8)
fn pull_top(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = P.at + gid.y * P.w + gid.x;
    pyramid[i] = vec4f(normalised(pyramid[i].xyz), 0.0, 0.0);
}

@compute @workgroup_size(8, 8)
fn pull(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = P.at + gid.y * P.w + gid.x;
    let s = pyramid[i].xyz;
    let c = min(s.z, 1.0);
    pyramid[i] = vec4f(normalised(s) * c + above(gid) * (1.0 - c), 0.0, 0.0);
}

@compute @workgroup_size(8, 8)
fn pull_first(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = gid.y * P.w + gid.x;
    let s = weighted(i);
    out_v[i] = vec4f(normalised(s) * s.z + above(gid) * (1.0 - s.z), 1.0, 0.0);
}

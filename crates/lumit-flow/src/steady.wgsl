struct Step {
    w: u32,
    h: u32,
    at: u32,
    up_w: u32,
    up_h: u32,
    up_at: u32,
    pad0: u32,
    pad1: u32,
}

const OCC_ABS: f32 = 1.5;
const OCC_REL: f32 = 0.05;
const VALID_DIM: f32 = 0.4;

@group(0) @binding(0) var<uniform> P: Step;
@group(0) @binding(1) var<storage, read> field: array<vec4f>;
@group(0) @binding(2) var<storage, read> other: array<vec4f>;
@group(0) @binding(3) var<storage, read_write> trust: array<f32>;
@group(0) @binding(4) var<storage, read_write> cells: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> steadied: array<vec2f>;

fn other_at(xf: f32, yf: f32) -> vec2f {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(x);
    let y0 = u32(y);
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = other[y0 * P.w + x0].xy * (1.0 - fx) + other[y0 * P.w + x1].xy * fx;
    let b = other[y1 * P.w + x0].xy * (1.0 - fx) + other[y1 * P.w + x1].xy * fx;
    return a * (1.0 - fy) + b * fy;
}

fn agreement(f: vec4f, x: u32, y: u32) -> f32 {
    let g = other_at(f32(x) + f.x, f32(y) + f.y);
    let allowed = max(OCC_REL * (length(f.xy) + length(g)), OCC_ABS);
    let agree = clamp(1.0 - length(f.xy + g) / allowed, 0.0, 1.0);
    return agree * select(1.0, VALID_DIM, f.z < 0.5);
}

@compute @workgroup_size(8, 8)
fn push_first(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.up_w || gid.y >= P.up_h) {
        return;
    }
    var sum = vec3f(0.0);
    var count = 0.0;
    for (var y = gid.y * 2u; y < min(gid.y * 2u + 2u, P.h); y++) {
        for (var x = gid.x * 2u; x < min(gid.x * 2u + 2u, P.w); x++) {
            let i = y * P.w + x;
            let f = field[i];
            let c = agreement(f, x, y);
            trust[i] = c;
            sum += vec3f(f.xy * c, c);
            count += 1.0;
        }
    }
    cells[P.up_at + gid.y * P.up_w + gid.x] = vec4f(sum / count, 0.0);
}

@compute @workgroup_size(8, 8)
fn push(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.up_w || gid.y >= P.up_h) {
        return;
    }
    var sum = vec3f(0.0);
    var count = 0.0;
    for (var y = gid.y * 2u; y < min(gid.y * 2u + 2u, P.h); y++) {
        for (var x = gid.x * 2u; x < min(gid.x * 2u + 2u, P.w); x++) {
            sum += cells[P.at + y * P.w + x].xyz;
            count += 1.0;
        }
    }
    cells[P.up_at + gid.y * P.up_w + gid.x] = vec4f(sum / count, 0.0);
}

fn own(c: vec3f) -> vec2f {
    return select(vec2f(0.0), c.xy / max(c.z, 1e-30), c.z > 0.0);
}

@compute @workgroup_size(1)
fn turn() {
    cells[P.at] = vec4f(own(cells[P.at].xyz), 0.0, 0.0);
}

fn above(x: u32, y: u32) -> vec2f {
    let fx = clamp((f32(x) + 0.5) / 2.0 - 0.5, 0.0, f32(P.up_w - 1u));
    let fy = clamp((f32(y) + 0.5) / 2.0 - 0.5, 0.0, f32(P.up_h - 1u));
    let x0 = u32(fx);
    let y0 = u32(fy);
    let x1 = min(x0 + 1u, P.up_w - 1u);
    let y1 = min(y0 + 1u, P.up_h - 1u);
    let tx = fx - f32(x0);
    let ty = fy - f32(y0);
    let r0 = P.up_at + y0 * P.up_w;
    let r1 = P.up_at + y1 * P.up_w;
    let a = cells[r0 + x0].xy * (1.0 - tx) + cells[r0 + x1].xy * tx;
    let b = cells[r1 + x0].xy * (1.0 - tx) + cells[r1 + x1].xy * tx;
    return a * (1.0 - ty) + b * ty;
}

@compute @workgroup_size(8, 8)
fn pull(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = P.at + gid.y * P.w + gid.x;
    let c = cells[i].xyz;
    let k = min(c.z, 1.0);
    cells[i] = vec4f(own(c) * k + above(gid.x, gid.y) * (1.0 - k), 0.0, 0.0);
}

@compute @workgroup_size(8, 8)
fn pull_last(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x >= P.w || gid.y >= P.h) {
        return;
    }
    let i = gid.y * P.w + gid.x;
    let k = trust[i];
    let v = select(vec2f(0.0), field[i].xy, k > 0.0);
    steadied[i] = v * k + above(gid.x, gid.y) * (1.0 - k);
}

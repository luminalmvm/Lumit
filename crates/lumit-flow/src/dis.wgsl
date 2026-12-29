// DIS optical flow, compute passes (docs/impl/optical-flow.md §1).
//
// Every arithmetic step here mirrors the CPU oracle in lib.rs — same clamps,
// same constants — so the two backends agree within float noise (§6.5: within
// 1e-3 on the analytic tests). One *thread* per patch rather than one
// workgroup. A patch lands between texels, so it is read a row at a time and
// each row's reads serve the row after it.

struct Params {
    w: u32,
    h: u32,
    pw: u32,  // parent (finer) level's width  — downsample source
    ph: u32,  // parent (finer) level's height
    cw: u32,  // coarser level's width         — init upsample source
    ch: u32,  // coarser level's height
    npx: u32,
    npy: u32,
    iters: u32,       // inverse-search iteration cap (Vector detail)
    flow_sigma2: f32, // smoothing flow-range sigma² (Smoothness)
    pad0: u32,
    pad1: u32,
}

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> luma_t: array<f32>;
@group(0) @binding(2) var<storage, read> luma_o: array<f32>;
@group(0) @binding(3) var<storage, read> sides_t: array<vec2u>;   // luma, then both slopes in 16 bits each
@group(0) @binding(4) var<storage, read> flow_in: array<vec4f>;   // init / smooth input
@group(0) @binding(5) var<storage, read> patch_in: array<vec4f>;
@group(0) @binding(6) var<storage, read_write> out_vec: array<vec4f>;
@group(0) @binding(7) var<storage, read_write> out_f32: array<f32>;

// The refinement's own reading of the same slots.
@group(0) @binding(4) var<storage, read> field: array<vec2f>;
@group(0) @binding(5) var<storage, read> sides_o: array<vec2u>;
@group(0) @binding(6) var<storage, read_write> out_field: array<vec2f>;
@group(0) @binding(6) var<storage, read_write> out_sides: array<vec2u>;

// Constants — identical to the lib.rs values.
const SIGMA2: f32 = 0.08 * 0.08;
const FLOW_SIGMA2: f32 = 1.0;
// Variational refinement (§1 step 5) — the paper's weights, mirroring lib.rs.
const VR_SIGMA: f32 = 5.0;
const VR_GAMMA: f32 = 10.0;
const VR_ALPHA: f32 = 10.0;
const VR_EPS2: f32 = 0.001 * 0.001;
const VR_OMEGA: f32 = 1.9;
const VR_SWEEPS: u32 = 24u;
const VR_ZETA2: f32 = 0.1 * 0.1;
const VR_RESIDUAL_FLOOR: f32 = 0.12;
const VR_RESIDUAL_REL: f32 = 3.0;
const DET_MIN: f32 = 1e-6;
const COST_VAR_RATIO: f32 = 0.25;
const COST_FLOOR: f32 = 0.05;
const CONV2: f32 = 0.02 * 0.02;
const LIGHT_CAP2: f32 = 0.015 * 0.015;

// Bilinear sample of the template luma, edge-clamped (mirrors sample_scalar).
fn sample_t(xf: f32, yf: f32) -> f32 {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = luma_t[y0 * P.w + x0] * (1.0 - fx) + luma_t[y0 * P.w + x1] * fx;
    let b = luma_t[y1 * P.w + x0] * (1.0 - fx) + luma_t[y1 * P.w + x1] * fx;
    return a * (1.0 - fy) + b * fy;
}

fn sample_o(xf: f32, yf: f32) -> f32 {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = luma_o[y0 * P.w + x0] * (1.0 - fx) + luma_o[y0 * P.w + x1] * fx;
    let b = luma_o[y1 * P.w + x0] * (1.0 - fx) + luma_o[y1 * P.w + x1] * fx;
    return a * (1.0 - fy) + b * fy;
}

// Bilinear sample of flow_in's xy, over arbitrary dims (sw, sh).
fn sample_flow(xf: f32, yf: f32, sw: u32, sh: u32) -> vec2f {
    let x = clamp(xf, 0.0, f32(sw - 1u));
    let y = clamp(yf, 0.0, f32(sh - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, sw - 1u);
    let y1 = min(y0 + 1u, sh - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = flow_in[y0 * sw + x0].xy * (1.0 - fx) + flow_in[y0 * sw + x1].xy * fx;
    let b = flow_in[y1 * sw + x0].xy * (1.0 - fx) + flow_in[y1 * sw + x1].xy * fx;
    return a * (1.0 - fy) + b * fy;
}

fn patch_origin_x(i: u32) -> u32 {
    return min(i * 4u, P.w - 8u);
}
fn patch_origin_y(j: u32) -> u32 {
    return min(j * 4u, P.h - 8u);
}

// Box-downsample ×2: parent luma (pw×ph, binding 1) → this level (binding 7).
@compute @workgroup_size(8, 8)
fn downsample(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let x0 = min(2u * x, P.pw - 1u);
    let y0 = min(2u * y, P.ph - 1u);
    let x1 = min(2u * x + 1u, P.pw - 1u);
    let y1 = min(2u * y + 1u, P.ph - 1u);
    out_f32[y * P.w + x] = 0.25
        * (luma_t[y0 * P.pw + x0] + luma_t[y0 * P.pw + x1]
            + luma_t[y1 * P.pw + x0] + luma_t[y1 * P.pw + x1]);
}

// Sobel gradients (÷8), clamped borders, packed beside the luma they came from.
@compute @workgroup_size(8, 8)
fn sobel(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let xm = select(x - 1u, 0u, x == 0u);
    let xp = min(x + 1u, P.w - 1u);
    let ym = select(y - 1u, 0u, y == 0u);
    let yp = min(y + 1u, P.h - 1u);
    let tl = luma_t[ym * P.w + xm];
    let t = luma_t[ym * P.w + x];
    let tr = luma_t[ym * P.w + xp];
    let l = luma_t[y * P.w + xm];
    let r = luma_t[y * P.w + xp];
    let bl = luma_t[yp * P.w + xm];
    let b = luma_t[yp * P.w + x];
    let br = luma_t[yp * P.w + xp];
    let gx = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
    let gy = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
    let i = y * P.w + x;
    out_sides[i] = vec2u(bitcast<u32>(luma_t[i]), pack2x16snorm(vec2f(gx, gy)));
}

// Init: coarser dense flow (cw×ch, binding 4) → this level, values ×(w/cw).
@compute @workgroup_size(8, 8)
fn upsample_init(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let scale = f32(P.w) / f32(max(P.cw, 1u));
    let sx = f32(x) * f32(P.cw) / f32(P.w);
    let sy = f32(y) * f32(P.ch) / f32(P.h);
    let f = sample_flow(sx, sy, P.cw, P.ch) * scale;
    out_vec[y * P.w + x] = vec4f(f, 0.0, 0.0);
}

fn slopes_t(i: u32) -> vec2f {
    return unpack2x16snorm(sides_t[i].y);
}

fn capped_light(off: f32) -> f32 {
    let mean2 = off * off / 4096.0;
    return 64.0 * mean2 * LIGHT_CAP2 / (mean2 + LIGHT_CAP2);
}

struct Eight {
    a: vec4f,
    b: vec4f,
}

fn eight_t(i: u32) -> Eight {
    return Eight(
        vec4f(luma_t[i], luma_t[i + 1u], luma_t[i + 2u], luma_t[i + 3u]),
        vec4f(luma_t[i + 4u], luma_t[i + 5u], luma_t[i + 6u], luma_t[i + 7u]),
    );
}

fn eight_o(x: i32, y: i32, f: f32) -> Eight {
    let last = vec4i(i32(P.w) - 1);
    let row = u32(clamp(y, 0, i32(P.h) - 1)) * P.w;
    let i = vec4u(clamp(x + vec4i(0, 1, 2, 3), vec4i(0), last)) + row;
    let j = vec4u(clamp(x + vec4i(4, 5, 6, 7), vec4i(0), last)) + row;
    let k = u32(clamp(x + 8, 0, last.x)) + row;
    let a = vec4f(luma_o[i.x], luma_o[i.y], luma_o[i.z], luma_o[i.w]);
    let b = vec4f(luma_o[j.x], luma_o[j.y], luma_o[j.z], luma_o[j.w]);
    let after = vec4f(a.yzw, b.x);
    let ends = vec4f(b.yzw, luma_o[k]);
    return Eight(a * (1.0 - f) + after * f, b * (1.0 - f) + ends * f);
}

fn landed(x0: u32, y0: u32, f: vec2f) -> vec2f {
    return clamp(
        vec2f(f32(x0), f32(y0)) + f,
        vec2f(-9.0),
        vec2f(f32(P.w), f32(P.h)),
    );
}

fn patch_cost(x0: u32, y0: u32, f: vec2f, enough: f32) -> f32 {
    let at = landed(x0, y0, f);
    let low = vec2i(floor(at));
    let part = at - floor(at);
    var above = eight_o(low.x, low.y, part.x);
    var square = 0.0;
    var off = 0.0;
    for (var dy = 0; dy < 8; dy++) {
        let below = eight_o(low.x, low.y + dy + 1, part.x);
        let t = eight_t((y0 + u32(dy)) * P.w + x0);
        let ea = t.a - (above.a * (1.0 - part.y) + below.a * part.y);
        let eb = t.b - (above.b * (1.0 - part.y) + below.b * part.y);
        square += dot(ea, ea) + dot(eb, eb);
        off += dot(ea + eb, vec4f(1.0));
        let least = square - off * off / f32(8 * dy + 8);
        if (least >= enough) {
            return least;
        }
        above = below;
    }
    return square - off * off / 64.0 + capped_light(off);
}

fn patch_pull(x0: u32, y0: u32, f: vec2f) -> vec4f {
    let at = landed(x0, y0, f);
    let low = vec2i(floor(at));
    let part = at - floor(at);
    var above = eight_o(low.x, low.y, part.x);
    var sum = vec4f(0.0);
    for (var dy = 0; dy < 8; dy++) {
        let below = eight_o(low.x, low.y + dy + 1, part.x);
        let i = (y0 + u32(dy)) * P.w + x0;
        let t = eight_t(i);
        let ea = t.a - (above.a * (1.0 - part.y) + below.a * part.y);
        let eb = t.b - (above.b * (1.0 - part.y) + below.b * part.y);
        let pull = slopes_t(i) * ea.x + slopes_t(i + 1u) * ea.y
            + slopes_t(i + 2u) * ea.z + slopes_t(i + 3u) * ea.w
            + slopes_t(i + 4u) * eb.x + slopes_t(i + 5u) * eb.y
            + slopes_t(i + 6u) * eb.z + slopes_t(i + 7u) * eb.w;
        sum += vec4f(pull, dot(ea, ea) + dot(eb, eb), dot(ea + eb, vec4f(1.0)));
        above = below;
    }
    return sum;
}

// The inverse search (§1 step 2), one thread per patch.
@compute @workgroup_size(8, 8)
fn inverse_search(@builtin(global_invocation_id) gid: vec3u) {
    let pi = gid.x;
    let pj = gid.y;
    if (pi >= P.npx || pj >= P.npy) {
        return;
    }
    let x0 = patch_origin_x(pi);
    let y0 = patch_origin_y(pj);
    var h11 = 0.0;
    var h12 = 0.0;
    var h22 = 0.0;
    var sum_a = 0.0;
    var sum_a2 = 0.0;
    var lean = vec2f(0.0);
    for (var dy = 0u; dy < 8u; dy++) {
        for (var dx = 0u; dx < 8u; dx++) {
            let i = (y0 + dy) * P.w + (x0 + dx);
            let g = slopes_t(i);
            lean += g;
            h11 += g.x * g.x;
            h12 += g.x * g.y;
            h22 += g.y * g.y;
            sum_a += luma_t[i];
            sum_a2 += luma_t[i] * luma_t[i];
        }
    }
    let np = 64.0;
    let variance = sum_a2 - sum_a * sum_a / np;
    let det = h11 * h22 - h12 * h12;
    // Candidate inits: centre, corners, one patch-length out (same order as
    // the CPU table).
    let cands = array<vec2f, 9>(
        vec2f(3.5, 3.5),
        vec2f(0.5, 0.5),
        vec2f(6.5, 0.5),
        vec2f(0.5, 6.5),
        vec2f(6.5, 6.5),
        vec2f(-4.5, 3.5),
        vec2f(11.5, 3.5),
        vec2f(3.5, -4.5),
        vec2f(3.5, 11.5),
    );
    var u = 0.0;
    var v = 0.0;
    var cand_best = 1e30;
    for (var c = 0u; c < 9u; c++) {
        let s = vec2f(f32(x0), f32(y0)) + cands[c];
        let cf = sample_flow(s.x, s.y, P.w, P.h);
        if (c > 0u && cf.x == u && cf.y == v) {
            continue;
        }
        let ssd = patch_cost(x0, y0, cf, cand_best);
        if (ssd < cand_best) {
            cand_best = ssd;
            u = cf.x;
            v = cf.y;
        }
    }
    var ok = det >= DET_MIN;
    if (ok) {
        var bu = u;
        var bv = v;
        var best = 1e30;
        for (var it = 0u; it < P.iters; it++) {
            let pull = patch_pull(x0, y0, vec2f(u, v));
            let mean = pull.w / np;
            let cost = pull.z - pull.w * mean + capped_light(pull.w);
            if (cost >= best) {
                u = bu;
                v = bv;
                break;
            }
            best = cost;
            bu = u;
            bv = v;
            let kept = LIGHT_CAP2 / (mean * mean + LIGHT_CAP2);
            let free = 1.0 - kept * kept;
            let r1 = pull.x - free * lean.x * mean;
            let r2 = pull.y - free * lean.y * mean;
            let damp = 0.01 * free * (h11 + h22);
            let k11 = h11 + damp - free * lean.x * lean.x / np;
            let k12 = h12 - free * lean.x * lean.y / np;
            let k22 = h22 + damp - free * lean.y * lean.y / np;
            let k = max(k11 * k22 - k12 * k12, DET_MIN);
            let du = (k22 * r1 - k12 * r2) / k;
            let dv = (k11 * r2 - k12 * r1) / k;
            u += du;
            v += dv;
            if (du * du + dv * dv < CONV2) {
                break;
            }
        }
        ok = best <= COST_VAR_RATIO * variance + COST_FLOOR;
    }
    out_vec[pj * P.npx + pi] = vec4f(u, v, select(0.0, 1.0, ok), 0.0);
}

// Densification (§1 step 3): winning-cluster weighted average of covering
// patch votes, with the photometrically-gated 5×5 rescue.
@compute @workgroup_size(8, 8)
fn densify(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let i = y * P.w + x;
    let gi = i32(x / 4u);
    let gj = i32(y / 4u);
    var best_w = 0.0;
    var best_u = 0.0;
    var best_v = 0.0;
    var votes: array<vec3f, 9>;
    var n_votes = 0u;
    for (var oj = -1; oj <= 1; oj++) {
        let cj = gj + oj;
        if (cj < 0 || cj >= i32(P.npy)) {
            continue;
        }
        for (var oi = -1; oi <= 1; oi++) {
            let ci = gi + oi;
            if (ci < 0 || ci >= i32(P.npx)) {
                continue;
            }
            let x0 = patch_origin_x(u32(ci));
            let y0 = patch_origin_y(u32(cj));
            if (x < x0 || x > x0 + 7u || y < y0 || y > y0 + 7u) {
                continue;
            }
            let p = patch_in[u32(cj) * P.npx + u32(ci)];
            if (p.z < 0.5) {
                continue;
            }
            let err = sample_o(f32(x) + p.x, f32(y) + p.y) - luma_t[i];
            let wgt = exp(-(err * err) / SIGMA2);
            votes[n_votes] = vec3f(wgt, p.x, p.y);
            n_votes += 1u;
            if (wgt > best_w) {
                best_w = wgt;
                best_u = p.x;
                best_v = p.y;
            }
        }
    }
    var acc_u = 0.0;
    var acc_v = 0.0;
    var wsum = 0.0;
    for (var k = 0u; k < n_votes; k++) {
        let vt = votes[k];
        let d2 = (vt.y - best_u) * (vt.y - best_u) + (vt.z - best_v) * (vt.z - best_v);
        if (d2 <= FLOW_SIGMA2 * 4.0) {
            wsum += vt.x;
            acc_u += vt.x * vt.y;
            acc_v += vt.x * vt.z;
        }
    }
    if (wsum <= 1e-12) {
        for (var oj = -2; oj <= 2; oj++) {
            let cj = gj + oj;
            if (cj < 0 || cj >= i32(P.npy)) {
                continue;
            }
            for (var oi = -2; oi <= 2; oi++) {
                let ci = gi + oi;
                if (ci < 0 || ci >= i32(P.npx)) {
                    continue;
                }
                let p = patch_in[u32(cj) * P.npx + u32(ci)];
                if (p.z < 0.5) {
                    continue;
                }
                let err = sample_o(f32(x) + p.x, f32(y) + p.y) - luma_t[i];
                let wgt = exp(-(err * err) / SIGMA2);
                wsum += wgt;
                acc_u += wgt * p.x;
                acc_v += wgt * p.y;
            }
        }
    }
    if (wsum > 1e-12) {
        out_vec[i] = vec4f(acc_u / wsum, acc_v / wsum, 1.0, 0.0);
    } else {
        out_vec[i] = vec4f(flow_in[i].xy, 0.0, 0.0);
    }
}

// Smoothing (§1 step 4): one 3×3 bilateral on luma and flow difference.
// Validity rides through in z.
fn smoothed(x: u32, y: u32) -> vec3f {
    let i = y * P.w + x;
    let c = luma_t[i];
    let centre = flow_in[i];
    var acc_u = 0.0;
    var acc_v = 0.0;
    var wsum = 0.0;
    for (var oy = -1; oy <= 1; oy++) {
        for (var ox = -1; ox <= 1; ox++) {
            let qx = u32(clamp(i32(x) + ox, 0, i32(P.w) - 1));
            let qy = u32(clamp(i32(y) + oy, 0, i32(P.h) - 1));
            let q = qy * P.w + qx;
            let d = luma_t[q] - c;
            let fd = (flow_in[q].x - centre.x) * (flow_in[q].x - centre.x)
                + (flow_in[q].y - centre.y) * (flow_in[q].y - centre.y);
            let wgt = exp(-(d * d) / SIGMA2) * exp(-fd / P.flow_sigma2);
            wsum += wgt;
            acc_u += wgt * flow_in[q].x;
            acc_v += wgt * flow_in[q].y;
        }
    }
    return vec3f(acc_u / wsum, acc_v / wsum, centre.z);
}

@compute @workgroup_size(8, 8)
fn smooth_flow(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x < P.w && gid.y < P.h) {
        out_vec[gid.y * P.w + gid.x] = vec4f(smoothed(gid.x, gid.y), 0.0);
    }
}

@compute @workgroup_size(8, 8)
fn smooth_to_refine(@builtin(global_invocation_id) gid: vec3u) {
    if (gid.x < P.w && gid.y < P.h) {
        out_field[gid.y * P.w + gid.x] = smoothed(gid.x, gid.y).xy;
    }
}

// Variational refinement, DIS part three (§1 step 5), mirroring `refine` in solver.rs.
//
// One pass is one whole round: a tile follows the flow into the other frame,
// forms its equations once, then sweeps them red and black in shared memory. The ring around a tile holds still meanwhile,
// so every other round lays the tiles half a tile over.
const TILE: u32 = 32u;
const SIDE: u32 = TILE + 2u;
const EDGES: u32 = 4u * TILE;
var<workgroup> held: array<vec2f, SIDE * SIDE>;

struct Cell {
    flow: vec2f,
    landed: vec3f, // luma, then both slopes, where the flow lands
    a: vec3f,      // the symmetric 2x2: xx, xy, yy
    b: vec2f,
    ties: vec4f,   // smoothness to the left, right, top and bottom neighbour
    over: vec2f,
}

fn slot(at: vec2i) -> u32 {
    return u32(at.y + 1) * SIDE + u32(at.x + 1);
}

fn within(g: vec2i) -> bool {
    return all(g >= vec2i(0)) && all(g < vec2i(i32(P.w), i32(P.h)));
}

fn sides_at(i: u32) -> vec3f {
    let s = sides_o[i];
    return vec3f(bitcast<f32>(s.x), unpack2x16snorm(s.y));
}

fn sides_under(at: vec2f) -> vec3f {
    let last = vec2f(f32(P.w - 1u), f32(P.h - 1u));
    let p = clamp(at, vec2f(0.0), last);
    let low = floor(p);
    let part = p - low;
    let x = min(u32(low.x), P.w - 1u);
    let y = min(u32(low.y), P.h - 1u);
    let i = y * P.w + x;
    let right = select(0u, 1u, x + 1u < P.w);
    let below = select(0u, P.w, y + 1u < P.h);
    let a = sides_at(i) * (1.0 - part.x) + sides_at(i + right) * part.x;
    let b = sides_at(i + below) * (1.0 - part.x) + sides_at(i + below + right) * part.x;
    return a * (1.0 - part.y) + b * part.y;
}

fn ring_at(n: u32) -> vec2i {
    let far = vec2<bool>((n & 1u) == 1u, (n & 2u) == 2u);
    let ends = select(vec2i(-1), vec2i(i32(TILE)), far);
    if (n >= EDGES) {
        return ends;
    }
    let along = i32(n / 4u);
    return select(vec2i(along, ends.x), vec2i(ends.x, along), far.y);
}

fn follow(g: vec2i, at: vec2i) -> Cell {
    var c: Cell;
    let q = clamp(g, vec2i(0), vec2i(i32(P.w), i32(P.h)) - 1);
    c.flow = field[u32(q.y) * P.w + u32(q.x)];
    c.landed = sides_under(vec2f(q) + c.flow);
    held[slot(at)] = c.landed.yz;
    return c;
}

fn form(c: ptr<function, Cell>, g: vec2i, at: vec2i) {
    if (!within(g)) {
        return;
    }
    let i = slot(at);
    let tl = held[i - SIDE - 1u];
    let t = held[i - SIDE];
    let tr = held[i - SIDE + 1u];
    let l = held[i - 1u];
    let r = held[i + 1u];
    let bl = held[i + SIDE - 1u];
    let b = held[i + SIDE];
    let br = held[i + SIDE + 1u];
    let across = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
    let down = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
    let own = sides_t[u32(g.y) * P.w + u32(g.x)];
    let slope = (*c).landed.yz;
    let iz = (*c).landed.x - bitcast<f32>(own.x);
    let gz = slope - unpack2x16snorm(own.y);
    let psi_i = 0.5 * VR_SIGMA / (dot(slope, slope) + VR_ZETA2) * inverseSqrt(iz * iz + VR_EPS2);
    let psi_g = 0.5 * VR_GAMMA / (dot(across, across) + dot(down, down) + VR_ZETA2)
        * inverseSqrt(dot(gz, gz) + VR_EPS2);
    let a = vec3f(
        psi_i * slope.x * slope.x + psi_g * dot(across, across),
        psi_i * slope.x * slope.y + psi_g * dot(across, down),
        psi_i * slope.y * slope.y + psi_g * dot(down, down),
    );
    let f = (*c).flow;
    (*c).a = a;
    (*c).b = vec2f(a.x * f.x + a.y * f.y, a.y * f.x + a.z * f.y) - psi_i * iz * slope
        - psi_g * vec2f(dot(across, gz), dot(down, gz));
}

fn tie(own: vec2f, near: vec2f, there: bool) -> f32 {
    let d = near - own;
    return select(0.0, 0.5 * VR_ALPHA * inverseSqrt(dot(d, d) + VR_EPS2), there);
}

fn tie_up(c: ptr<function, Cell>, g: vec2i, at: vec2i) {
    if (!within(g)) {
        return;
    }
    let i = slot(at);
    let own = (*c).flow;
    let ties = vec4f(
        tie(own, held[i - 1u], g.x > 0),
        tie(own, held[i + 1u], g.x + 1 < i32(P.w)),
        tie(own, held[i - SIDE], g.y > 0),
        tie(own, held[i + SIDE], g.y + 1 < i32(P.h)),
    );
    let all_ties = ties.x + ties.y + ties.z + ties.w;
    (*c).ties = ties;
    (*c).a += vec3f(all_ties, 0.0, all_ties);
    (*c).over = VR_OMEGA / max((*c).a.xz, vec2f(1e-12));
}

fn relax(c: ptr<function, Cell>, i: u32, left: vec2f, right: vec2f, top: vec2f, bottom: vec2f) {
    let ties = (*c).ties;
    let a = (*c).a;
    let s = (*c).b + ties.x * left + ties.y * right + ties.z * top + ties.w * bottom;
    var f = (*c).flow;
    f.x += (*c).over.x * (s.x - a.x * f.x - a.y * f.y);
    f.y += (*c).over.y * (s.y - a.y * f.x - a.z * f.y);
    (*c).flow = f;
    held[i] = f;
}

fn keep(c: Cell, g: vec2i) {
    if (within(g)) {
        out_field[u32(g.y) * P.w + u32(g.x)] = c.flow;
    }
}

fn round_of(tile: vec2u, id: vec2u, n: u32, shift: u32) {
    if (P.w == 0u || P.h == 0u) {
        return;
    }
    let start = vec2i(tile * TILE) - i32(shift);
    let pa = vec2i(id * 2u);
    let pb = pa + vec2i(1, 0);
    let pc = pa + vec2i(0, 1);
    let pd = pa + vec2i(1, 1);
    let pr = ring_at(n);
    var a = follow(start + pa, pa);
    var b = follow(start + pb, pb);
    var c = follow(start + pc, pc);
    var d = follow(start + pd, pd);
    var ring = vec2f(0.0);
    if (n < EDGES + 4u) {
        ring = follow(start + pr, pr).flow;
    }
    workgroupBarrier();
    form(&a, start + pa, pa);
    form(&b, start + pb, pb);
    form(&c, start + pc, pc);
    form(&d, start + pd, pd);
    workgroupBarrier();
    held[slot(pa)] = a.flow;
    held[slot(pb)] = b.flow;
    held[slot(pc)] = c.flow;
    held[slot(pd)] = d.flow;
    if (n < EDGES) {
        held[slot(pr)] = ring;
    }
    workgroupBarrier();
    tie_up(&a, start + pa, pa);
    tie_up(&b, start + pb, pb);
    tie_up(&c, start + pc, pc);
    tie_up(&d, start + pd, pd);
    let ia = slot(pa);
    let ib = slot(pb);
    let ic = slot(pc);
    let id_ = slot(pd);
    for (var sweep = 0u; sweep < VR_SWEEPS; sweep++) {
        workgroupBarrier();
        relax(&a, ia, held[ia - 1u], b.flow, held[ia - SIDE], c.flow);
        relax(&d, id_, c.flow, held[id_ + 1u], b.flow, held[id_ + SIDE]);
        workgroupBarrier();
        relax(&b, ib, a.flow, held[ib + 1u], held[ib - SIDE], d.flow);
        relax(&c, ic, held[ic - 1u], d.flow, a.flow, held[ic + SIDE]);
    }
    keep(a, start + pa);
    keep(b, start + pb);
    keep(c, start + pc);
    keep(d, start + pd);
}

@compute @workgroup_size(16, 16)
fn vr_round(@builtin(workgroup_id) tile: vec3u, @builtin(local_invocation_id) id: vec3u,
    @builtin(local_invocation_index) n: u32) {
    round_of(tile.xy, id.xy, n, 0u);
}

@compute @workgroup_size(16, 16)
fn vr_round_between(@builtin(workgroup_id) tile: vec3u, @builtin(local_invocation_id) id: vec3u,
    @builtin(local_invocation_index) n: u32) {
    round_of(tile.xy, id.xy, n, TILE / 2u);
}

const PICK_NEAR: f32 = 0.25;
const PICK_NEAR_FAR: f32 = 1.0;
const PICK_SIGMA2: f32 = 0.0025;
const PICK_CAP: f32 = 0.03;
const PICK_GAIN: f32 = 0.9;
const PICK_FLOOR: f32 = 0.0005;
const PICK_ALONE: f32 = 0.015;
const PICK_CLOSE: i32 = 2;
const PICK_FAR: i32 = 8;

struct Five {
    a: vec4f,
    b: f32,
}

fn row_t(at: vec2i) -> Five {
    let i = u32(at.y) * P.w + u32(at.x);
    return Five(
        vec4f(luma_t[i], luma_t[i + 1u], luma_t[i + 2u], luma_t[i + 3u]),
        luma_t[i + 4u],
    );
}

fn row_o(at: vec2i, f: f32) -> Five {
    let i = u32(at.y) * P.w + u32(at.x);
    let a = vec4f(luma_o[i], luma_o[i + 1u], luma_o[i + 2u], luma_o[i + 3u]);
    let b = luma_o[i + 4u];
    let c = luma_o[i + 5u];
    return Five(a * (1.0 - f) + vec4f(a.yzw, b) * f, b * (1.0 - f) + c * f);
}

fn misfit(x: u32, y: u32, f: vec2f, enough: f32) -> vec2f {
    let last = vec2i(i32(P.w), i32(P.h)) - 1;
    let t_at = vec2i(i32(x), i32(y)) - 2;
    let to = vec2f(f32(x), f32(y)) + f;
    let low = floor(to);
    let o_at = vec2i(low) - 2;
    if (min(t_at.x, t_at.y) < 0 || t_at.x + 4 > last.x || t_at.y + 4 > last.y
        || min(o_at.x, o_at.y) < 0 || o_at.x + 5 > last.x || o_at.y + 5 > last.y) {
        return misfit_at_edge(x, y, f, enough);
    }
    let part = to - low;
    let c = luma_t[y * P.w + x];
    var sum = 0.0;
    var wsum = 0.0;
    var above = row_o(o_at, part.x);
    for (var row = 0; row < 5; row++) {
        let below = row_o(o_at + vec2i(0, row + 1), part.x);
        let t = row_t(t_at + vec2i(0, row));
        let oa = above.a * (1.0 - part.y) + below.a * part.y;
        let ob = above.b * (1.0 - part.y) + below.b * part.y;
        let da = t.a - c;
        let db = t.b - c;
        let wa = exp(-(da * da) / PICK_SIGMA2);
        let wb = exp(-(db * db) / PICK_SIGMA2);
        sum += dot(wa, min(abs(oa - t.a), vec4f(PICK_CAP))) + wb * min(abs(ob - t.b), PICK_CAP);
        wsum += dot(wa, vec4f(1.0)) + wb;
        if (sum > enough) {
            break;
        }
        above = below;
    }
    return vec2f(sum, wsum);
}

fn misfit_at_edge(x: u32, y: u32, f: vec2f, enough: f32) -> vec2f {
    let c = luma_t[y * P.w + x];
    var sum = 0.0;
    var wsum = 0.0;
    for (var oy = -2; oy <= 2; oy++) {
        for (var ox = -2; ox <= 2; ox++) {
            let qx = clamp(i32(x) + ox, 0, i32(P.w) - 1);
            let qy = clamp(i32(y) + oy, 0, i32(P.h) - 1);
            let t = luma_t[u32(qy) * P.w + u32(qx)];
            let d = t - c;
            let w = exp(-(d * d) / PICK_SIGMA2);
            let px = f32(qx) + f.x;
            let py = f32(qy) + f.y;
            let away = min(px, py) < -0.5 || px > f32(P.w) - 0.5 || py > f32(P.h) - 0.5;
            let r = select(abs(sample_o(px, py) - t), PICK_CAP, away);
            sum += w * min(r, PICK_CAP);
            wsum += w;
        }
        if (sum > enough) {
            break;
        }
    }
    return vec2f(sum, wsum);
}

struct Around {
    w: array<vec3f, 3>,
    u: array<vec3f, 3>,
    v: array<vec3f, 3>,
}

fn around(x: u32, y: u32) -> Around {
    let c = luma_t[y * P.w + x];
    let xs = vec3u(select(x - 1u, 0u, x == 0u), x, min(x + 1u, P.w - 1u));
    let ys = vec3u(select(y - 1u, 0u, y == 0u), y, min(y + 1u, P.h - 1u)) * P.w;
    var k: Around;
    var all = 0.0;
    for (var row = 0; row < 3; row++) {
        let q = xs + ys[row];
        let d = vec3f(luma_t[q.x], luma_t[q.y], luma_t[q.z]) - c;
        let w = exp(-(d * d) / PICK_SIGMA2);
        let a = field[q.x];
        let b = field[q.y];
        let e = field[q.z];
        k.w[row] = w;
        k.u[row] = vec3f(a.x, b.x, e.x);
        k.v[row] = vec3f(a.y, b.y, e.y);
        all += w.x + w.y + w.z;
    }
    for (var row = 0; row < 3; row++) {
        k.w[row] /= all;
    }
    return k;
}

fn alone_row(w: vec3f, u: vec3f, v: vec3f, f: vec2f) -> f32 {
    let du = u - f.x;
    let dv = v - f.y;
    return dot(w, min(sqrt(du * du + dv * dv), vec3f(1.0)));
}

fn alone(k: Around, f: vec2f) -> f32 {
    return alone_row(k.w[0], k.u[0], k.v[0], f) + alone_row(k.w[1], k.u[1], k.v[1], f)
        + alone_row(k.w[2], k.u[2], k.v[2], f);
}

fn ring(n: u32) -> vec2i {
    let reach = select(PICK_FAR, PICK_CLOSE, n < 8u);
    let k = n % 8u;
    let at = i32(select(k, k + 1u, k >= 4u));
    return vec2i(at % 3 - 1, at / 3 - 1) * reach;
}

fn furthest(i: u32, by: u32, own: vec2f) -> f32 {
    let up = i - by * P.w;
    let down = i + by * P.w;
    var most = max(abs(field[up - by] - own), abs(field[up] - own));
    most = max(most, max(abs(field[up + by] - own), abs(field[i - by] - own)));
    most = max(most, max(abs(field[i + by] - own), abs(field[down - by] - own)));
    most = max(most, max(abs(field[down] - own), abs(field[down + by] - own)));
    return max(most.x, most.y);
}

fn moves_alone(x: u32, y: u32, own: vec2f) -> bool {
    let far = u32(PICK_FAR);
    if (min(x, y) < far || x + far >= P.w || y + far >= P.h) {
        return true;
    }
    let i = y * P.w + x;
    return furthest(i, u32(PICK_CLOSE), own) >= PICK_NEAR || furthest(i, far, own) >= PICK_NEAR_FAR;
}

@compute @workgroup_size(8, 8)
fn vr_pick(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let i = y * P.w + x;
    let own = field[i];
    if (!moves_alone(x, y, own)) {
        out_field[i] = own;
        return;
    }
    var best = own;
    var least = -1.0;
    var all = 0.0;
    var fit = 0.0;
    var near: Around;
    for (var n = 0u; n < 16u; n++) {
        let at = vec2i(i32(x), i32(y)) + ring(n);
        if (at.x < 0 || at.y < 0 || at.x >= i32(P.w) || at.y >= i32(P.h)) {
            continue;
        }
        let f = field[u32(at.y) * P.w + u32(at.x)];
        let from_own = abs(f - own);
        let from_best = abs(f - best);
        if (max(from_own.x, from_own.y) < select(PICK_NEAR_FAR, PICK_NEAR, n < 8u)
            || max(from_best.x, from_best.y) < PICK_NEAR) {
            continue;
        }
        if (all == 0.0) {
            near = around(x, y);
            let mine = misfit(x, y, own, 1e9);
            all = mine.y;
            fit = mine.x / all;
            least = (fit + PICK_ALONE * alone(near, own)) * PICK_GAIN - PICK_FLOOR;
        }
        if (least <= 0.0) {
            break;
        }
        let lone = PICK_ALONE * alone(near, f);
        if (lone >= least) {
            continue;
        }
        let missed = misfit(x, y, f, (least - lone) * all);
        let miss = missed.x / all;
        let m = miss + lone;
        if (m < least && miss < fit) {
            least = m;
            best = f;
        }
    }
    out_field[i] = best;
}

// The refined flow, and its validity from the residual it leaves: does this
// flow actually explain these pixels?
@compute @workgroup_size(8, 8)
fn vr_finish(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let i = y * P.w + x;
    let f = field[i];
    let r = sample_o(f32(x) + f.x, f32(y) + f.y) - luma_t[i];
    // Forgiven in proportion to local contrast: a busy region leaves a bigger
    // residual than a flat one even when the flow is right.
    let ag = slopes_t(i);
    let allow = VR_RESIDUAL_FLOOR + VR_RESIDUAL_REL * length(ag);
    out_vec[i] = vec4f(f, select(0.0, 1.0, abs(r) <= allow), 0.0);
}

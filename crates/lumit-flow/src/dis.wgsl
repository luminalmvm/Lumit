// DIS optical flow, compute passes (docs/impl/optical-flow.md §1).
//
// Every arithmetic step here mirrors the CPU oracle in lib.rs exactly —
// same loop orders, same clamps, same constants — so the two backends agree
// within float noise (§6.5: within 1e-3 on the analytic tests). One *thread*
// per patch rather than one workgroup: sums then run in the same sequential
// order as the CPU, and the whole search is still far inside the frame
// budget on any real GPU.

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
@group(0) @binding(3) var<storage, read> grad_t: array<vec4f>;    // template Sobel (xy)
@group(0) @binding(4) var<storage, read> flow_in: array<vec4f>;   // init / smooth input
@group(0) @binding(5) var<storage, read> patch_in: array<vec4f>;
@group(0) @binding(6) var<storage, read_write> out_vec: array<vec4f>;
@group(0) @binding(7) var<storage, read_write> out_f32: array<f32>;

// Constants — identical to the lib.rs values.
const SIGMA2: f32 = 0.08 * 0.08;
const FLOW_SIGMA2: f32 = 1.0;
// Variational refinement (§1 step 5) — the paper's weights, mirroring lib.rs.
const VR_SIGMA: f32 = 5.0;
const VR_GAMMA: f32 = 10.0;
const VR_ALPHA: f32 = 10.0;
const VR_EPS2: f32 = 0.001 * 0.001;
const VR_OMEGA: f32 = 1.6;
const VR_ZETA2: f32 = 0.1 * 0.1;
const VR_RESIDUAL_FLOOR: f32 = 0.12;
const VR_RESIDUAL_REL: f32 = 3.0;
const DET_MIN: f32 = 1e-6;
const COST_VAR_RATIO: f32 = 0.25;
const COST_FLOOR: f32 = 0.05;
const CONV2: f32 = 0.02 * 0.02;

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

// Sobel gradients (÷8), clamped borders — template luma → out_vec.xy.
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
    out_vec[y * P.w + x] = vec4f(gx, gy, 0.0, 0.0);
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

struct Row {
    left: vec4f,
    right: vec4f,
}

struct Columns {
    first: vec4u,
    second: vec4u,
    part_a: vec4f,
    part_b: vec4f,
    run: bool,
}

fn columns(x: u32, by: f32) -> Columns {
    let most = f32(P.w - 1u);
    let a = clamp(vec4f(vec4u(x) + vec4u(0u, 1u, 2u, 3u)) + by, vec4f(0.0), vec4f(most));
    let b = clamp(vec4f(vec4u(x) + vec4u(4u, 5u, 6u, 7u)) + by, vec4f(0.0), vec4f(most));
    let fa = floor(a);
    let fb = floor(b);
    let ia = vec4u(fa);
    let ib = vec4u(fb);
    let run = all(ia == vec4u(0u, 1u, 2u, 3u) + ia.x) && all(ib == vec4u(4u, 5u, 6u, 7u) + ia.x)
        && ib.w + 1u < P.w;
    return Columns(ia, ib, a - fa, b - fb, run);
}

fn other_row(y: u32, c: Columns) -> Row {
    let row = y * P.w;
    let i = c.first + row;
    let j = c.second + row;
    let a = vec4f(luma_o[i.x], luma_o[i.y], luma_o[i.z], luma_o[i.w]);
    let b = vec4f(luma_o[j.x], luma_o[j.y], luma_o[j.z], luma_o[j.w]);
    var a1: vec4f;
    var b1: vec4f;
    if (c.run) {
        a1 = vec4f(a.yzw, b.x);
        b1 = vec4f(b.yzw, luma_o[j.w + 1u]);
    } else {
        let m = min(c.first + 1u, vec4u(P.w - 1u)) + row;
        let n = min(c.second + 1u, vec4u(P.w - 1u)) + row;
        a1 = vec4f(luma_o[m.x], luma_o[m.y], luma_o[m.z], luma_o[m.w]);
        b1 = vec4f(luma_o[n.x], luma_o[n.y], luma_o[n.z], luma_o[n.w]);
    }
    return Row(a * (1.0 - c.part_a) + a1 * c.part_a, b * (1.0 - c.part_b) + b1 * c.part_b);
}

fn template_row(i: u32) -> Row {
    return Row(
        vec4f(luma_t[i], luma_t[i + 1u], luma_t[i + 2u], luma_t[i + 3u]),
        vec4f(luma_t[i + 4u], luma_t[i + 5u], luma_t[i + 6u], luma_t[i + 7u]),
    );
}

// The row under one pixel is the row over the next, so it's read once.
struct Reader {
    columns: Columns,
    below: Row,
    row: u32,
    held: bool,
}

fn next_row(r: ptr<function, Reader>, yf: f32) -> Row {
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let y0 = u32(floor(y));
    let y1 = min(y0 + 1u, P.h - 1u);
    let part = y - f32(y0);
    var above = (*r).below;
    if (!(*r).held || (*r).row != y0) {
        above = other_row(y0, (*r).columns);
    }
    let below = other_row(y1, (*r).columns);
    (*r).below = below;
    (*r).row = y1;
    (*r).held = true;
    return Row(above.left * (1.0 - part) + below.left * part, above.right * (1.0 - part) + below.right * part);
}

// Added in the oracle's order, so near ties between two motions fall its way.
fn added(sum: f32, a: vec4f, b: vec4f) -> f32 {
    var s = sum;
    s += a.x * b.x;
    s += a.y * b.y;
    s += a.z * b.z;
    s += a.w * b.w;
    return s;
}

fn patch_cost(corner: vec2u, by: vec2f, enough: f32) -> f32 {
    var reader: Reader;
    reader.columns = columns(corner.x, by.x);
    var ssd = 0.0;
    for (var dy = 0u; dy < 8u; dy++) {
        let there = next_row(&reader, f32(corner.y + dy) + by.y);
        let own = template_row((corner.y + dy) * P.w + corner.x);
        let e = own.left - there.left;
        let f = own.right - there.right;
        ssd = added(added(ssd, e, e), f, f);
        if (ssd >= enough) {
            break;
        }
    }
    return ssd;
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
    for (var dy = 0u; dy < 8u; dy++) {
        for (var dx = 0u; dx < 8u; dx++) {
            let i = (y0 + dy) * P.w + (x0 + dx);
            let g = grad_t[i].xy;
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
        let ssd = patch_cost(vec2u(x0, y0), cf, cand_best);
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
            var r1 = 0.0;
            var r2 = 0.0;
            var cost = 0.0;
            var reader: Reader;
            reader.columns = columns(x0, u);
            reader.held = false;
            for (var dy = 0u; dy < 8u; dy++) {
                let i = (y0 + dy) * P.w + x0;
                let there = next_row(&reader, f32(y0 + dy) + v);
                let own = template_row(i);
                let e = own.left - there.left;
                let f = own.right - there.right;
                let gx = vec4f(grad_t[i].x, grad_t[i + 1u].x, grad_t[i + 2u].x, grad_t[i + 3u].x);
                let gy = vec4f(grad_t[i].y, grad_t[i + 1u].y, grad_t[i + 2u].y, grad_t[i + 3u].y);
                let hx = vec4f(grad_t[i + 4u].x, grad_t[i + 5u].x, grad_t[i + 6u].x, grad_t[i + 7u].x);
                let hy = vec4f(grad_t[i + 4u].y, grad_t[i + 5u].y, grad_t[i + 6u].y, grad_t[i + 7u].y);
                r1 = added(added(r1, gx, e), hx, f);
                r2 = added(added(r2, gy, e), hy, f);
                cost = added(added(cost, e, e), f, f);
            }
            if (cost >= best) {
                u = bu;
                v = bv;
                break;
            }
            best = cost;
            bu = u;
            bv = v;
            let du = (h22 * r1 - h12 * r2) / det;
            let dv = (h11 * r2 - h12 * r1) / det;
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
@compute @workgroup_size(8, 8)
fn smooth_flow(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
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
    out_vec[i] = vec4f(acc_u / wsum, acc_v / wsum, centre.z, 0.0);
}

// ---------------------------------------------------------------------------
// Variational refinement â€” DIS part three (Â§1 step 5).
//
// Mirrors `refine` in lib.rs: the warp, then the sweeps. On a checkerboard
// every neighbour of a red pixel is black, so a whole colour updates with no
// thread reading a value another thread is writing.
//
// `duv` packs (du, dv, u, v) into one vec4: the increment being solved for
// and the flow it is an increment of travel together.
// ---------------------------------------------------------------------------

fn sample_grad(xf: f32, yf: f32) -> vec2f {
    let x = clamp(xf, 0.0, f32(P.w - 1u));
    let y = clamp(yf, 0.0, f32(P.h - 1u));
    let x0 = u32(floor(x));
    let y0 = u32(floor(y));
    let x1 = min(x0 + 1u, P.w - 1u);
    let y1 = min(y0 + 1u, P.h - 1u);
    let fx = x - f32(x0);
    let fy = y - f32(y0);
    let a = grad_t[y0 * P.w + x0].xy * (1.0 - fx) + grad_t[y0 * P.w + x1].xy * fx;
    let b = grad_t[y1 * P.w + x0].xy * (1.0 - fx) + grad_t[y1 * P.w + x1].xy * fx;
    return a * (1.0 - fy) + b * fy;
}

// Warp B (and its gradients) by the current flow, and pre-form the temporal
// difference. Out: (iz, ix, iy, 0) â€” grad_t is bound to B's Sobel here.
@compute @workgroup_size(8, 8)
fn vr_warp(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let i = y * P.w + x;
    let f = flow_in[i].xy;
    let sx = f32(x) + f.x;
    let sy = f32(y) + f.y;
    let bw = sample_o(sx, sy);
    let bg = sample_grad(sx, sy);
    out_vec[i] = vec4f(bw - luma_t[i], bg.x, bg.y, 0.0);
}

// Each tile's halo is as wide as the half-sweeps one dispatch makes, so its
// core comes out as whole-frame sweeps would leave it.
const TILE: u32 = 32u;
const HALO: u32 = 5u;
const CORE: u32 = 22u;

const SIDE: u32 = TILE + 2u;
var<workgroup> total: array<vec2f, SIDE * SIDE>;

struct Cell {
    warp: vec3f,   // iz, ix, iy
    second: vec4f, // bwxx, bwxy, bwyx, bwyy
    gz: vec2f,
    norms: vec2f,
    flow: vec2f,
    step: vec2f,
}

fn slope(x: u32, y: u32) -> vec2f {
    return flow_in[y * P.w + x].yz;
}

fn cell_at(tile: vec2u, at: vec2u, fresh: bool) -> Cell {
    var c: Cell;
    let g = vec2i(tile * CORE + at) - i32(HALO);
    if (g.x < 0 || g.y < 0 || g.x >= i32(P.w) || g.y >= i32(P.h)) {
        return c;
    }
    let x = u32(g.x);
    let y = u32(g.y);
    let i = y * P.w + x;
    let xm = select(x - 1u, 0u, x == 0u);
    let xp = min(x + 1u, P.w - 1u);
    let ym = select(y - 1u, 0u, y == 0u);
    let yp = min(y + 1u, P.h - 1u);
    let tl = slope(xm, ym);
    let t = slope(x, ym);
    let tr = slope(xp, ym);
    let l = slope(xm, y);
    let r = slope(xp, y);
    let bl = slope(xm, yp);
    let b = slope(x, yp);
    let br = slope(xp, yp);
    let gx = ((tr + 2.0 * r + br) - (tl + 2.0 * l + bl)) / 8.0;
    let gy = ((bl + 2.0 * b + br) - (tl + 2.0 * t + tr)) / 8.0;
    c.second = vec4f(gx.x, gy.x, gx.y, gy.y);
    c.warp = flow_in[i].xyz;
    c.gz = c.warp.yz - grad_t[i].xy;
    c.norms = 0.5 * vec2f(VR_SIGMA, VR_GAMMA)
        / (vec2f(dot(c.warp.yz, c.warp.yz), dot(c.second, c.second)) + VR_ZETA2);
    let held = patch_in[i];
    c.flow = select(held.zw, held.xy, fresh);
    c.step = select(held.xy, vec2f(0.0), fresh);
    return c;
}

fn pull(own: vec2f, near: vec2f, there: bool) -> vec3f {
    let d = near - own;
    let wgt = select(0.0, 0.5 * VR_ALPHA * inverseSqrt(dot(d, d) + VR_EPS2), there);
    return vec3f(wgt * d, wgt);
}

// The oracle's 2x2 system as its residual: the terms that cancel are left out.
fn relaxed(c: Cell, at: vec2u, seen: vec4u) -> vec2f {
    let grad = c.warp.yz;
    let e_i = c.warp.x + dot(grad, c.step);
    let psi_i = c.norms.x * inverseSqrt(e_i * e_i + VR_EPS2);
    let across = c.second.xz;
    let down = c.second.yw;
    let e_g = c.gz + across * c.step.x + down * c.step.y;
    let psi_g = c.norms.y * inverseSqrt(dot(e_g, e_g) + VR_EPS2);

    // Smoothness, four-neighbour, each weighted by how smooth the field already
    // is across that edge. A border pixel is pulled by fewer, as in the oracle.
    let own = c.flow + c.step;
    let i = (at.y + 1u) * SIDE + at.x + 1u;
    var s = pull(own, total[i - 1u], at.x > seen.x);
    s += pull(own, total[i + 1u], at.x + 1u < seen.z);
    s += pull(own, total[i - SIDE], at.y > seen.y);
    s += pull(own, total[i + SIDE], at.y + 1u < seen.w);

    let den_u = psi_i * grad.x * grad.x + psi_g * dot(across, across) + s.z;
    let r_u = s.x - psi_i * grad.x * e_i - psi_g * dot(across, e_g);
    let du = select(0.0, VR_OMEGA * r_u / den_u, den_u > 1e-12);
    // Gauss-Seidel: v steps on u's just-updated value, as the oracle does.
    let den_v = psi_i * grad.y * grad.y + psi_g * dot(down, down) + s.z;
    let r_v = s.y - psi_i * grad.y * (e_i + grad.x * du) - psi_g * dot(down, e_g + across * du);
    let dv = select(0.0, VR_OMEGA * r_v / den_v, den_v > 1e-12);
    return c.step + vec2f(du, dv);
}

fn show(c: Cell, at: vec2u) {
    total[(at.y + 1u) * SIDE + at.x + 1u] = c.flow + c.step;
}

fn keep(c: Cell, tile: vec2u, at: vec2u, last: bool) {
    let inside = all(at >= vec2u(HALO)) && all(at < vec2u(HALO + CORE));
    let g = tile * CORE + at - HALO;
    if (!inside || g.x >= P.w || g.y >= P.h) {
        return;
    }
    let half_solved = vec4f(c.step, c.flow);
    let solved = vec4f(c.flow + c.step, 0.0, 0.0);
    out_vec[g.y * P.w + g.x] = select(half_solved, solved, last);
}

fn sweep_first(tile: vec2u, at: vec2u) {
    let pa = at;
    let pb = at + vec2u(1u, 0u);
    let pc = at + vec2u(0u, 1u);
    let pd = at + vec2u(1u, 1u);
    var a = cell_at(tile, pa, true);
    var b = cell_at(tile, pb, true);
    var c = cell_at(tile, pc, true);
    var d = cell_at(tile, pd, true);
    show(a, pa);
    show(b, pb);
    show(c, pc);
    show(d, pd);
    let seen = vec4u(select(vec2u(0u), vec2u(HALO), tile == vec2u(0u)),
        min(vec2u(P.w, P.h) + HALO - tile * CORE, vec2u(TILE)));
    workgroupBarrier();
    a.step = relaxed(a, pa, seen);
    d.step = relaxed(d, pd, seen);
    show(a, pa);
    show(d, pd);
    workgroupBarrier();
    b.step = relaxed(b, pb, seen);
    c.step = relaxed(c, pc, seen);
    show(b, pb);
    show(c, pc);
    workgroupBarrier();
    a.step = relaxed(a, pa, seen);
    d.step = relaxed(d, pd, seen);
    show(a, pa);
    show(d, pd);
    workgroupBarrier();
    b.step = relaxed(b, pb, seen);
    c.step = relaxed(c, pc, seen);
    show(b, pb);
    show(c, pc);
    workgroupBarrier();
    a.step = relaxed(a, pa, seen);
    d.step = relaxed(d, pd, seen);
    show(a, pa);
    show(d, pd);
    keep(a, tile, pa, false);
    keep(b, tile, pb, false);
    keep(c, tile, pc, false);
    keep(d, tile, pd, false);
}

fn sweep_last(tile: vec2u, at: vec2u) {
    let pa = at;
    let pb = at + vec2u(1u, 0u);
    let pc = at + vec2u(0u, 1u);
    let pd = at + vec2u(1u, 1u);
    var a = cell_at(tile, pa, false);
    var b = cell_at(tile, pb, false);
    var c = cell_at(tile, pc, false);
    var d = cell_at(tile, pd, false);
    show(a, pa);
    show(b, pb);
    show(c, pc);
    show(d, pd);
    let seen = vec4u(select(vec2u(0u), vec2u(HALO), tile == vec2u(0u)),
        min(vec2u(P.w, P.h) + HALO - tile * CORE, vec2u(TILE)));
    workgroupBarrier();
    b.step = relaxed(b, pb, seen);
    c.step = relaxed(c, pc, seen);
    show(b, pb);
    show(c, pc);
    workgroupBarrier();
    a.step = relaxed(a, pa, seen);
    d.step = relaxed(d, pd, seen);
    show(a, pa);
    show(d, pd);
    workgroupBarrier();
    b.step = relaxed(b, pb, seen);
    c.step = relaxed(c, pc, seen);
    show(b, pb);
    show(c, pc);
    workgroupBarrier();
    a.step = relaxed(a, pa, seen);
    d.step = relaxed(d, pd, seen);
    show(a, pa);
    show(d, pd);
    workgroupBarrier();
    b.step = relaxed(b, pb, seen);
    c.step = relaxed(c, pc, seen);
    show(b, pb);
    show(c, pc);
    keep(a, tile, pa, true);
    keep(b, tile, pb, true);
    keep(c, tile, pc, true);
    keep(d, tile, pd, true);
}

@compute @workgroup_size(16, 16)
fn vr_sweep_first(@builtin(workgroup_id) tile: vec3u, @builtin(local_invocation_id) id: vec3u) {
    sweep_first(tile.xy, id.xy * 2u);
}

@compute @workgroup_size(16, 16)
fn vr_sweep_last(@builtin(workgroup_id) tile: vec3u, @builtin(local_invocation_id) id: vec3u) {
    sweep_last(tile.xy, id.xy * 2u);
}

// Validity from the residual of the refined field: does this flow
// actually explain these pixels? Rewrites .z of the dense field in place.
@compute @workgroup_size(8, 8)
fn vr_validity(@builtin(global_invocation_id) gid: vec3u) {
    let x = gid.x;
    let y = gid.y;
    if (x >= P.w || y >= P.h) {
        return;
    }
    let i = y * P.w + x;
    let f = out_vec[i].xy;
    let r = sample_o(f32(x) + f.x, f32(y) + f.y) - luma_t[i];
    // Forgiven in proportion to local contrast: a busy region leaves a bigger
    // residual than a flat one even when the flow is right.
    let ag = grad_t[i].xy;
    let allow = VR_RESIDUAL_FLOOR + VR_RESIDUAL_REL * length(ag);
    out_vec[i] = vec4f(f, select(0.0, 1.0, abs(r) <= allow), 0.0);
}

// Separable gaussian blur (docs/08-EFFECTS.md §3.8) — one pass per axis,
// direction in the uniform. Mirrors lumit_core::fx::cpu::blur_gaussian and
// ::blur_gaussian_matted op-for-op (§1.6: the CPU is the oracle): same
// σ = radius/2, same tap count ceil(radius), weights normalised over the FULL
// kernel regardless of edge policy, fixed tap order.
//
// **The Matte scales the radius, per pixel** (docs/08 §2.6). The
// Gaussian blur is one of the effects that claim the matte inside their own
// maths rather than taking the generic strength dissolve, and this is where:
// each destination pixel's own matte luma multiplies the radius before the
// kernel is built, so grey blurs narrowly and black not at all. That is a
// picture a dissolve cannot make — dissolving a 40 px blur to 50 % is a sharp
// image with a wide halo over it, not a 20 px blur.
//
// Both passes read the DESTINATION pixel's matte, which is what makes the two
// separable halves agree about how wide this pixel's kernel is.
//
// With `matte_on == 0` the radius and σ are used exactly as the host computed
// them, untouched — the byte-for-byte path every project saved before the
// Matte takes.

struct Params {
    dir: vec2<f32>,     // (1,0) horizontal pass, (0,1) vertical pass
    radius: f32,        // kernel half-width, px
    sigma: f32,         // radius * 0.5, clamped ≥ 1e-3
    edge: u32,          // 0 transparent, 1 repeat, 2 mirror
    mix_amt: f32,       // 0..1, blended against `orig` (1 on the h-pass)
    matte_on: f32,      // 1 = scale the radius by the matte's luma, 2 = by `field`
    block: f32,         // texels a block of blur_blocks holds
    // Camera depth of field, the layer seen from the eye with the view down +z:
    // [0].xyz and [1].xyz are one texel's step along x and y, [2].xyz is where
    // texel (0, 0)'s corner is, [0].w is the aperture over twice the focus
    // distance and [1].w is the focus distance.
    field: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
// The generic Matte, bound for every kernel on this layout and read
// only by the ones that claim it. Bound to `src` when there is none, and gated
// by `matte_on` — a texture binding cannot be left empty.
@group(0) @binding(4) var matte: texture_2d<f32>;

// This pixel's matte strength: premultiplied Rec. 709 luma, clamped — the
// same reading `fx_matte_mix.wgsl` and cpu::matte_mix use, so "how much matte
// is here" means one thing across the whole campaign. The Channel pick and
// Invert have already happened, once, in fx_matte_prepare.wgsl.
fn matte_k(xy: vec2<i32>) -> f32 {
    let m = textureLoad(matte, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

// The camera's blur at this texel along this pass, in texels: half its circle
// of confusion on screen over how long one texel step along the pass is on
// screen, so the blur comes out round on screen however the layer is turned.
// Nothing behind the eye, and never past `radius`.
fn dof_radius(xy: vec2<i32>) -> f32 {
    let at = vec2<f32>(xy) + 0.5;
    let q = p.field[2].xyz + p.field[0].xyz * at.x + p.field[1].xyz * at.y;
    let step = select(p.field[1].xyz, p.field[0].xyz, p.dir.x > 0.5);
    let along = length(step.xy * q.z - q.xy * step.z);
    if (q.z <= 0.0 || along <= 0.0) {
        return 0.0;
    }
    return min(p.field[0].w * abs(q.z - p.field[1].w) * q.z / along, p.radius);
}

// Resolve a tap index under the edge policy; -1 means transparent (no tap).
fn edge_idx(i: i32, len: i32) -> i32 {
    if (i >= 0 && i < len) {
        return i;
    }
    if (p.edge == 1u) {
        return clamp(i, 0, len - 1);
    }
    if (p.edge == 2u) {
        var m = i;
        if (m < 0) {
            m = -m;
        } else {
            m = 2 * (len - 1) - m;
        }
        return clamp(m, 0, len - 1);
    }
    return -1;
}

// A workgroup's tile: TILE pixels along the pass, one a thread, on each of
// LINES neighbouring rows (or columns), every thread taking all of them. CHUNK
// is how much of the window sits in workgroup memory at once: 12 KiB of
// texels and 1.25 KiB of weights, inside the 16 KiB every device gives.
const TILE: i32 = 128;
const LINES: i32 = 4;
const CHUNK: i32 = 192;

var<workgroup> line: array<vec4<f32>, 768>; // LINES · CHUNK
// The offsets one chunk can hand the tile's pixels: CHUNK + TILE − 1.
var<workgroup> weight: array<f32, 319>;

// One pixel's blur, blended against the unprocessed input. A radius under
// zero is a pixel past the frame's edge.
fn finish(xy: vec2<i32>, r: i32, acc: vec4<f32>, wsum: f32) {
    if (r < 0) {
        return;
    }
    var v = acc / wsum;
    if (r == 0) {
        v = textureLoad(src, xy, 0);
    }
    textureStore(dst, xy, mix(textureLoad(orig, xy, 0), v, p.mix_amt));
}

// **Each texel fetched once a tile, not once a tap.** The tile's pixels read
// TILE + 2·reach texels a line between them, where reach is the uniform's
// radius: the matte and the camera only ever narrow it. That window goes
// through workgroup memory a chunk at a time, each texel resolved under the
// edge policy and fetched by one thread, and every pixel sums its own taps
// out of it. The four lines make each fetch and store four texels side by side
// and one weight serves four pixels. Every slot is written before it is read.
//
// The host dispatches (ceil(w / TILE), ceil(h / LINES)) for the horizontal
// pass and (ceil(w / LINES), ceil(h / TILE)) for the vertical one.
@compute @workgroup_size(128)
fn blur_pass(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let size = vec2<i32>(textureDimensions(src));
    let across_x = p.dir.x > 0.5;
    let axis_len = select(size.y, size.x, across_x);
    let t = i32(lid);
    let first = i32(select(wg.y, wg.x, across_x)) * TILE;
    let line0 = i32(select(wg.x, wg.y, across_x)) * LINES;
    var xy0 = vec2<i32>(line0, first + t);
    var next = vec2<i32>(1, 0);
    if (across_x) {
        xy0 = vec2<i32>(first + t, line0);
        next = vec2<i32>(0, 1);
    }

    var r = vec4<i32>(-1);
    var sig = vec4<f32>(p.sigma);
    for (var l = 0; l < LINES; l++) {
        let xy = xy0 + next * l;
        if (xy.x < size.x && xy.y < size.y) {
            var rad = p.radius;
            if (p.matte_on > 1.5) {
                rad = dof_radius(xy);
                sig[l] = max(rad * 0.5, 1e-3);
            } else if (p.matte_on != 0.0) {
                rad = p.radius * matte_k(xy);
                sig[l] = max(rad * 0.5, 1e-3);
            }
            r[l] = i32(ceil(rad));
        }
    }
    let r_most = max(max(r.x, r.y), max(r.z, r.w));

    // The same for the whole workgroup, so every thread meets every barrier.
    let reach = i32(ceil(p.radius));
    let span = TILE + 2 * reach;
    let fixed = p.matte_on == 0.0;
    var acc0 = vec4<f32>(0.0);
    var acc1 = vec4<f32>(0.0);
    var acc2 = vec4<f32>(0.0);
    var acc3 = vec4<f32>(0.0);
    var wsum = vec4<f32>(0.0);
    for (var c = 0; c < span; c += CHUNK) {
        let start = first - reach + c;
        for (var k = t; k < min(CHUNK, span - c); k += TILE) {
            let q = edge_idx(start + k, axis_len);
            for (var l = 0; l < LINES; l++) {
                var tap = vec2<i32>(line0 + l, q);
                if (across_x) {
                    tap = vec2<i32>(q, line0 + l);
                }
                var v = vec4<f32>(0.0);
                if (q >= 0 && tap.x < size.x && tap.y < size.y) {
                    v = textureLoad(src, tap, 0);
                }
                line[l * CHUNK + k] = v;
            }
        }
        // Without a matte every pixel takes the same weight at the same
        // offset, so each is worked out once: `weight[u]` is the offset
        // c − reach − (TILE − 1) + u, for the offsets a kernel can reach.
        if (fixed) {
            for (var u = t; u < CHUNK + TILE - 1; u += TILE) {
                let i = c - reach - (TILE - 1) + u;
                if (abs(i) <= reach) {
                    let d = f32(i) / max(p.sigma, 1e-3);
                    weight[u] = exp(-0.5 * d * d);
                }
            }
        }
        workgroupBarrier();
        // The taps inside the chunk: line[j] is offset j + c − reach − t.
        if (fixed) {
            let lo = max(0, t - c);
            let hi = min(CHUNK - 1, t + 2 * reach - c);
            for (var j = lo; j <= hi; j++) {
                let wt = weight[j - t + TILE - 1];
                wsum.x += wt;
                acc0 += line[j] * wt;
                acc1 += line[CHUNK + j] * wt;
                acc2 += line[2 * CHUNK + j] * wt;
                acc3 += line[3 * CHUNK + j] * wt;
            }
        } else {
            let lo = max(0, t + reach - c - r_most);
            let hi = min(CHUNK - 1, t + reach - c + r_most);
            let inv_sig = 1.0 / max(sig, vec4<f32>(1e-3));
            for (var j = lo; j <= hi; j++) {
                let i = j + c - reach - t;
                let d = vec4<f32>(f32(i)) * inv_sig;
                let wt = exp(-0.5 * d * d);
                let take = vec4<i32>(abs(i)) <= r;
                if (take.x) {
                    wsum.x += wt.x;
                    acc0 += line[j] * wt.x;
                }
                if (take.y) {
                    wsum.y += wt.y;
                    acc1 += line[CHUNK + j] * wt.y;
                }
                if (take.z) {
                    wsum.z += wt.z;
                    acc2 += line[2 * CHUNK + j] * wt.z;
                }
                if (take.w) {
                    wsum.w += wt.w;
                    acc3 += line[3 * CHUNK + j] * wt.w;
                }
            }
        }
        workgroupBarrier();
    }
    if (fixed) {
        wsum = vec4<f32>(wsum.x);
    }
    finish(xy0, r.x, acc0, wsum.x);
    finish(xy0 + next, r.y, acc1, wsum.y);
    finish(xy0 + next * 2, r.z, acc2, wsum.z);
    finish(xy0 + next * 3, r.w, acc3, wsum.w);
}

fn tap_at(along: i32, l: i32, line0: i32, across_x: bool, size: vec2<i32>) -> vec4<f32> {
    let q = edge_idx(along, select(size.y, size.x, across_x));
    let tap = select(vec2<i32>(line0 + l, q), vec2<i32>(q, line0 + l), across_x);
    if (q < 0 || tap.x >= size.x || tap.y >= size.y) {
        return vec4<f32>(0.0);
    }
    return clamp(textureLoad(src, tap, 0), vec4<f32>(-1e30), vec4<f32>(1e30));
}

const BLOCKS: i32 = 64;

// A wide kernel read a block at a time. Across a block a quarter of sigma long
// the gaussian is a parabola, so the tile's pixels share each block's sum, slope
// and bend, and sum tap by tap only the part blocks where their kernel ends.
@compute @workgroup_size(128)
fn blur_blocks(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) lid: u32,
) {
    let size = vec2<i32>(textureDimensions(src));
    let across_x = p.dir.x > 0.5;
    let t = i32(lid);
    let first = i32(select(wg.y, wg.x, across_x)) * TILE;
    let line0 = i32(select(wg.x, wg.y, across_x)) * LINES;
    let at = first + t;
    let r = i32(ceil(p.radius));
    let s = i32(p.block);
    let inv_sig = 1.0 / p.sigma;
    let lo = i32(ceil(f32(at - r) / p.block));
    let hi = i32(floor(f32(at + r + 1) / p.block));

    var acc = array<vec4<f32>, 4>();
    var wsum = 0.0;
    for (var end = 0; end < 2; end++) {
        let start = select(first - r, first + r + 1 - s, end == 1);
        for (var k = t; k < TILE + s - 1; k += TILE) {
            line[k] = tap_at(start + k, 0, line0, across_x, size);
            line[CHUNK + k] = tap_at(start + k, 1, line0, across_x, size);
            line[2 * CHUNK + k] = tap_at(start + k, 2, line0, across_x, size);
            line[3 * CHUNK + k] = tap_at(start + k, 3, line0, across_x, size);
        }
        workgroupBarrier();
        let left = select(at - r, hi * s, end == 1);
        let right = select(lo * s, at + r + 1, end == 1);
        for (var i = left; i < right; i++) {
            let d = f32(i - at) * inv_sig;
            let wt = exp(-0.5 * d * d);
            let j = i - start;
            wsum += wt;
            acc[0] += line[j] * wt;
            acc[1] += line[CHUNK + j] * wt;
            acc[2] += line[2 * CHUNK + j] * wt;
            acc[3] += line[3 * CHUNK + j] * wt;
        }
        workgroupBarrier();
    }

    let q = 1.0 / (p.block * p.block);
    let m2 = (1.0 - q) / 12.0;
    let m4 = (1.0 - q) * (3.0 - 7.0 * q) / 240.0;
    let m6 = (1.0 - q) * (3.0 - 18.0 * q + 31.0 * q * q) / 1344.0;
    let e = p.block * inv_sig;
    let e2 = e * e;
    let slope3 = e2 * m4 / m2;
    let bend4 = e2 * (m6 - m2 * m4) / (m4 - m2 * m2);

    let block0 = i32(floor(f32(first - r) / p.block));
    let block1 = i32(ceil(f32(first + TILE + r) / p.block));
    for (var c = block0; c < block1; c += BLOCKS) {
        let here = min(BLOCKS, block1 - c);
        for (var k = t; k < here * LINES; k += TILE) {
            let start = (c + k / LINES) * s;
            var sum = vec4<f32>(0.0);
            var slope = vec4<f32>(0.0);
            var bend = vec4<f32>(0.0);
            for (var i = 0; i < s; i++) {
                let v = tap_at(start + i, k % LINES, line0, across_x, size);
                let u = (f32(i) + 0.5) / p.block - 0.5;
                sum += v;
                slope += v * u;
                bend += v * (u * u - m2);
            }
            line[k * 3] = sum;
            line[k * 3 + 1] = slope;
            line[k * 3 + 2] = bend;
        }
        workgroupBarrier();
        for (var b = max(lo, c); b < min(hi, c + BLOCKS); b++) {
            let x = ((f32(b) + 0.5) * p.block - 0.5 - f32(at)) * inv_sig;
            let x2 = x * x;
            let g = exp(-0.5 * x2);
            let h2 = 0.5 * (x2 - 1.0);
            let h4 = (x2 * (x2 - 6.0) + 3.0) / 24.0;
            let w0 = g * (1.0 + e2 * (h2 * m2 + e2 * h4 * m4));
            let w1 = g * e * x * (-1.0 - slope3 * (x2 - 3.0) / 6.0);
            let w2 = g * e2 * (h2 + bend4 * h4);
            let k = (b - c) * 12;
            wsum += w0 * p.block;
            acc[0] += line[k] * w0 + line[k + 1] * w1 + line[k + 2] * w2;
            acc[1] += line[k + 3] * w0 + line[k + 4] * w1 + line[k + 5] * w2;
            acc[2] += line[k + 6] * w0 + line[k + 7] * w1 + line[k + 8] * w2;
            acc[3] += line[k + 9] * w0 + line[k + 10] * w1 + line[k + 11] * w2;
        }
        workgroupBarrier();
    }
    for (var l = 0; l < LINES; l++) {
        let xy = select(vec2<i32>(line0 + l, at), vec2<i32>(at, line0 + l), across_x);
        if (xy.x < size.x && xy.y < size.y) {
            finish(xy, r, acc[l], wsum);
        }
    }
}

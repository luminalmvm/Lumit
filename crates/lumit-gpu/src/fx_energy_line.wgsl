// Energy line. Mirrors lumit_core::fx::effects::energy_line::draw op for op
// (the CPU is the oracle).
//
// THE PATH IS NOT BUILT HERE. It arrives as straight pieces in raster pixels,
// two vec4s each (the ends; then how far along the lit stretch each end sits,
// the shutter moment it belongs to and how present its stretch is), with
// every piece already filed into the 16 px tiles it can reach.
// A pixel measures only its own tile's pieces, so the cost follows how much
// path is near it rather than how long the path is.
//
// Two kernels: el_core writes the core's coverage and heat, which the shared
// exponential glow then spreads into a halo, and el_combine lays the light
// over the picture.

const TILE: u32 = 16u;
const MAX_SAMPLES: u32 = 16u;
const HALO_REACH: f32 = 8.0;
const HALO_FALL: f32 = 1.2;

struct Params {
    core_colour: vec4<f32>,
    glow_colour: vec4<f32>,
    w: u32,
    h: u32,
    cols: u32,
    rows: u32,
    core_half: f32,
    taper0: f32,
    taper1: f32,
    softness: f32,
    core_warp: f32,
    glow_warp: f32,
    inv_size: f32,
    evolution: f32,
    drift_x: f32,
    drift_y: f32,
    glow_gain: f32,
    flicker: f32,
    composite: u32,
    mix_amt: f32,
    seed: u32,
    octaves: u32,
    gain: f32,
    lacunarity: f32,
    flags: u32,
    items_at: u32,
    // Always 0. From the uniform rather than a literal, since FXC rejects the
    // noise core's modulo by a constant zero.
    cycle: i32,
    samples: u32,
    halo: f32,
    _pad0: u32,
};

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> pieces: array<vec4<f32>>;
// The first cols * rows + 1 words are where each tile's list starts; the
// lists follow from `items_at`.
@group(0) @binding(2) var<storage, read> bins: array<u32>;
@group(0) @binding(3) var core_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(4) var src: texture_2d<f32>;
@group(0) @binding(5) var core_in: texture_2d<f32>;
@group(0) @binding(6) var halo: texture_2d<f32>;
@group(0) @binding(7) var dst: texture_storage_2d<rgba16float, write>;

fn tap(i: u32) -> vec2<f32> {
    switch i {
        case 1u: { return vec2<f32>(17.31, -9.73); }
        case 2u: { return vec2<f32>(41.2, 23.9); }
        case 3u: { return vec2<f32>(-28.6, 57.1); }
        default: { return vec2<f32>(0.0, 0.0); }
    }
}

const NT_ROWS: u32 = 20u;

fn field() -> NcTiles {
    let base = select(NC_NOISE_VALUE, NC_NOISE_PERLIN, (p.flags & 1u) != 0u);
    return NcTiles(p.seed, base, p.octaves, p.cycle, p.evolution, p.lacunarity, vec2<f32>(0.0));
}

fn warp_place(at: vec2<f32>, i: u32) -> vec2<f32> {
    return at * p.inv_size + vec2<f32>(p.drift_x, p.drift_y) + tap(i);
}

fn warp_fill(tile: vec2<u32>, lane: u32, pair: u32) {
    let low = vec2<f32>(tile * 8u) + 0.5;
    for (var i = 0u; i < 2u; i = i + 1u) {
        nt_fill(field(), i, lane, warp_place(low, pair + i), warp_place(low + 7.0, pair + i));
    }
}

fn warp(at: vec2<f32>, amount: f32, pair: u32) -> vec2<f32> {
    let folded = (p.flags & 2u) != 0u;
    let n = vec2<f32>(nt_fractal(field(), 0u, warp_place(at, pair), p.gain, folded),
                      nt_fractal(field(), 1u, warp_place(at, pair + 1u), p.gain, folded));
    return clamp(n, vec2<f32>(-1.0), vec2<f32>(1.0)) * amount;
}

fn halo_at(out: f32, r: f32) -> f32 {
    let floor_v = exp(-HALO_REACH / HALO_FALL);
    return clamp((exp(-out / (r * HALO_FALL)) - floor_v) / (1.0 - floor_v), 0.0, 1.0);
}

fn piece(q: vec2<f32>, k: u32) -> vec4<f32> {
    let s = pieces[k * 2u];
    let u = pieces[k * 2u + 1u];
    let d = s.zw - s.xy;
    let rv = q - s.xy;
    let len2 = max(d.x * d.x + d.y * d.y, 1e-6);
    let t = clamp((rv.x * d.x + rv.y * d.y) / len2, 0.0, 1.0);
    let o = rv - t * d;
    let dist = sqrt(o.x * o.x + o.y * o.y);
    let along = u.x + (u.y - u.x) * t;
    let rad = p.core_half * (p.taper0 + (p.taper1 - p.taper0) * along);
    if (rad <= 0.0) {
        return vec4<f32>(0.0);
    }
    let band = max(p.softness * rad, 1.0);
    let whole = clamp((max(rad, 0.5) - dist) / band + 0.5, 0.0, 1.0);
    let cv = whole * min(2.0 * rad, 1.0) * u.w;
    return vec4<f32>(cv, clamp(1.0 - dist / max(rad, 1.0), 0.0, 1.0) * cv, halo_at(max(dist - rad, 0.0), rad) * u.w, u.z);
}

fn listed(gid: vec2<u32>) -> vec2<u32> {
    let c = gid.x / TILE;
    let r = gid.y / TILE;
    if (c >= p.cols || r >= p.rows) {
        return vec2<u32>(0u);
    }
    let tile = r * p.cols + c;
    return vec2<u32>(bins[tile], bins[tile + 1u]);
}

fn draw_core(gid: vec2<u32>, push: vec2<f32>) {
    if (gid.x >= p.w || gid.y >= p.h) {
        return;
    }
    let q = vec2<f32>(gid) + 0.5 + push;
    let list = listed(gid);
    var sum = vec3<f32>(0.0);
    let n = clamp(p.samples, 1u, MAX_SAMPLES);
    if (n == 1u) {
        for (var i = list.x; i < list.y; i = i + 1u) {
            sum = max(sum, piece(q, bins[p.items_at + i]).xyz);
        }
    } else if (list.x < list.y) {
        var moments: array<vec3<f32>, 16>;
        for (var i = 0u; i < MAX_SAMPLES; i = i + 1u) {
            moments[i] = vec3<f32>(0.0);
        }
        for (var i = list.x; i < list.y; i = i + 1u) {
            let v = piece(q, bins[p.items_at + i]);
            let m = min(u32(v.w), MAX_SAMPLES - 1u);
            moments[m] = max(moments[m], v.xyz);
        }
        for (var i = 0u; i < n; i = i + 1u) {
            sum = sum + moments[i] / f32(n);
        }
    }
    textureStore(core_out, vec2<i32>(gid), vec4<f32>(sum, 0.0));
}

@compute @workgroup_size(8, 8)
fn el_core(@builtin(global_invocation_id) gid: vec3<u32>) {
    draw_core(gid.xy, vec2<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn el_core_warped(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let list = listed(tile.xy * 8u);
    let near = list.x < list.y;
    if (near) {
        warp_fill(tile.xy, lane, 0u);
    }
    workgroupBarrier();
    var push = vec2<f32>(0.0);
    if (near) {
        push = warp(vec2<f32>(gid.xy) + 0.5, p.core_warp, 0u);
    }
    draw_core(gid.xy, push);
}

fn sample(x: f32, y: f32) -> f32 {
    let fx = x - 0.5;
    let fy = y - 0.5;
    let x0 = floor(fx);
    let y0 = floor(fy);
    let tx = fx - x0;
    let ty = fy - y0;
    let hi = vec2<i32>(i32(p.w) - 1, i32(p.h) - 1);
    let a = textureLoad(halo, clamp(vec2<i32>(i32(x0), i32(y0)), vec2<i32>(0), hi), 0).r;
    let b = textureLoad(halo, clamp(vec2<i32>(i32(x0 + 1.0), i32(y0)), vec2<i32>(0), hi), 0).r;
    let c = textureLoad(halo, clamp(vec2<i32>(i32(x0), i32(y0 + 1.0)), vec2<i32>(0), hi), 0).r;
    let d = textureLoad(halo, clamp(vec2<i32>(i32(x0 + 1.0), i32(y0 + 1.0)), vec2<i32>(0), hi), 0).r;
    let top = a + (b - a) * tx;
    let bottom = c + (d - c) * tx;
    return top + (bottom - top) * ty;
}

fn combine(gid: vec2<u32>, push: vec2<f32>) {
    if (gid.x >= p.w || gid.y >= p.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    let px = f32(gid.x) + 0.5;
    let py = f32(gid.y) + 0.5;
    var glow = 0.0;
    if (p.glow_gain > 0.0) {
        glow = sample(px + push.x, py + push.y);
    }
    let core = textureLoad(core_in, xy, 0);
    let s = textureLoad(src, xy, 0);
    let t = clamp(core.y * 1.6, 0.0, 1.0);
    let hot = t * t * (3.0 - 2.0 * t);
    let rim = p.glow_colour.rgb * (1.0 - hot) + p.core_colour.rgb * hot;
    let near = p.glow_colour.rgb * (max(glow, 0.0) * p.glow_gain + core.z * p.halo);
    let light = (core.x * rim + near) * p.flicker;
    let alpha = clamp(max(light.r, max(light.g, light.b)), 0.0, 1.0);
    // Premultiplied in and out, as the compositor reads a stack's picture (draw::combine).
    let before = s;
    var under = vec4<f32>(0.0);
    if (p.composite != 0u) {
        under = before;
    }
    let lit = vec4<f32>(under.rgb + light, under.a + alpha * (1.0 - under.a));
    let m = p.mix_amt;
    let o = before * (1.0 - m) + lit * m;
    textureStore(dst, xy, o);
}

@compute @workgroup_size(8, 8)
fn el_combine(@builtin(global_invocation_id) gid: vec3<u32>) {
    combine(gid.xy, vec2<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn el_combine_warped(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) tile: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    warp_fill(tile.xy, lane, 2u);
    workgroupBarrier();
    combine(gid.xy, warp(vec2<f32>(gid.xy) + 0.5, p.glow_warp, 2u));
}

// Film's passes (lumit_core::fx::film): exposure, the spreading passes'
// sums, the couplers, the grain's draw, development and the gate. Mirrors
// lumit_core::fx::film::cpu op for op; that is the oracle.
//
// fx_noise_core.wgsl is prepended at pipeline build, for the grain's hash.
//
// The tables (curves, grain, the two cubes) are one storage buffer laid out as
// lumit_core::fx::film::tables says, at the offsets the uniform carries.

struct Params {
    cam0: vec4<f32>,
    cam1: vec4<f32>,
    cam2: vec4<f32>,
    inv0: vec4<f32>,
    inv1: vec4<f32>,
    inv2: vec4<f32>,
    cpl0: vec4<f32>,    // the couplers, donor by row
    cpl1: vec4<f32>,
    cpl2: vec4<f32>,
    out0: vec4<f32>,    // XYZ to linear Rec. 709
    out1: vec4<f32>,
    out2: vec4<f32>,
    top: vec4<f32>,
    grey: vec4<f32>,
    slope: vec4<f32>,
    print_gain: vec4<f32>,
    scan_low: vec4<f32>,
    scan_top: vec4<f32>,
    k0: vec4<f32>,      // film_acc: what orig is scaled by
    k1: vec4<f32>,      // then src, aux_a and aux_b, each a blur of orig's stage
    k2: vec4<f32>,
    k3: vec4<f32>,
    weave: vec4<f32>,   // x and y px, then the Mix
    gamma: f32,
    grain: f32,
    grain_colour: f32,
    print_gamma: f32,
    shown: u32,         // 0 print, 1 scan, 2 slide, 3 the picture's own
    flags: u32,         // 1 couplers, 2 a slide's silver, 4 grain
    seed: u32,
    tick: i32,
    at_curve: u32,
    at_curve0: u32,
    at_print_curve: u32,
    at_grain: u32,
    at_lut_print: u32,
    at_lut_scan: u32,
    curve_n: u32,
    grain_n: u32,
    lut_n: u32,
    dfloor: f32,        // the lowest density the print cube covers
    boost: f32,         // stops Clipped highlights lifts by
    grain_x: f32,
    dust: array<vec4<f32>, 16>,
    dust_depth: array<vec4<f32>, 4>,
    origin: vec4<i32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var orig: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: Params;
@group(0) @binding(4) var aux_a: texture_2d<f32>;
@group(0) @binding(5) var aux_b: texture_2d<f32>;
@group(0) @binding(6) var<storage, read> tables: array<f32>;
@group(0) @binding(7) var<storage, read> cubes: array<vec4<f32>>;

fn three(at: u32, i: vec3<u32>) -> vec3<f32> {
    let k = at + i * 3u + vec3<u32>(0u, 1u, 2u);
    return vec3<f32>(tables[k.x], tables[k.y], tables[k.z]);
}

// == tables::curve_at. Log exposure -3 to 4 across the samples.
fn curve_at(at: u32, x: vec3<f32>) -> vec3<f32> {
    let n = f32(p.curve_n - 1u);
    let t = clamp((x - -3.0) / 7.0 * n, vec3<f32>(0.0), vec3<f32>(n));
    let i = min(vec3<u32>(floor(t)), vec3<u32>(p.curve_n - 2u));
    let a = three(at, i);
    return a + (three(at, i + 1u) - a) * (t - vec3<f32>(i));
}

fn grain_at(d: vec3<f32>) -> vec3<f32> {
    let n = f32(p.grain_n - 1u);
    let t = clamp(d / max(p.top.xyz, vec3<f32>(1e-6)) * n, vec3<f32>(0.0), vec3<f32>(n));
    let i = min(vec3<u32>(floor(t)), vec3<u32>(p.grain_n - 2u));
    let a = three(p.at_grain, i);
    return a + (three(p.at_grain, i + 1u) - a) * (t - vec3<f32>(i));
}

fn cube_row(k: u32, f: f32) -> vec3<f32> {
    return mix(cubes[k].rgb, cubes[k + 1u].rgb, f);
}

// == tables::cube_at: trilinear, red fastest.
fn cube_at(at: u32, low: vec3<f32>, top: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let n = f32(p.lut_n - 1u);
    let t = clamp((d - low) / max(top - low, vec3<f32>(1e-6)) * n, vec3<f32>(0.0), vec3<f32>(n));
    let i = min(vec3<u32>(floor(t)), vec3<u32>(p.lut_n - 2u));
    let f = t - vec3<f32>(i);
    let k = at + (i.z * p.lut_n + i.y) * p.lut_n + i.x;
    let next = k + p.lut_n * p.lut_n;
    let near = mix(cube_row(k, f.x), cube_row(k + p.lut_n, f.x), f.y);
    let far = mix(cube_row(next, f.x), cube_row(next + p.lut_n, f.x), f.y);
    return mix(near, far, f.z);
}

fn log_e(v: vec3<f32>) -> vec3<f32> {
    return log(max(v, vec3<f32>(0.0)) + 1e-10) * 0.4342944819;
}

fn inside(xy: vec2<i32>) -> bool {
    let size = vec2<i32>(textureDimensions(src));
    return xy.x < size.x && xy.y < size.y;
}

fn lift(u: vec3<f32>) -> f32 {
    let m = max(max(u.x, u.y), u.z);
    if (p.boost <= 0.0 || m <= 0.75) {
        return 1.0;
    }
    let t = min((m - 0.75) / (1.0 - 0.75), 1.0);
    return exp2(p.boost * t * t);
}

fn in_gamut(rgb: vec3<f32>) -> vec3<f32> {
    let low = min(min(rgb.x, rgb.y), rgb.z);
    if (low >= 0.0) {
        return rgb;
    }
    let luma = 0.2126 * rgb.x + 0.7152 * rgb.y + 0.0722 * rgb.z;
    if (luma <= 0.0) {
        return vec3<f32>(0.0);
    }
    let t = luma / (luma - low);
    return max(vec3<f32>(luma) + (rgb - vec3<f32>(luma)) * t, vec3<f32>(0.0));
}

@compute @workgroup_size(8, 8)
fn film_expose(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let s = textureLoad(src, xy, 0);
    var u = vec3<f32>(0.0);
    if (s.a > 0.0) {
        u = s.rgb / s.a;
    }
    let pos = vec2<f32>(xy) + vec2<f32>(0.5);
    var d = 1.0;
    let spots = select(0u, 16u, p.dust_depth[0].x > 0.0);
    for (var i = 0u; i < spots; i = i + 1u) {
        let depth = p.dust_depth[i >> 2u][i & 3u];
        if (depth > 0.0) {
            let q = p.dust[i];
            let t = clamp((q.z - distance(pos, q.xy)) * q.w, 0.0, 1.0);
            d = d * (1.0 - depth * t * t * (3.0 - 2.0 * t));
        }
    }
    u = u * lift(u) * d;
    let e = vec3<f32>(
        p.cam0.x * u.x + p.cam0.y * u.y + p.cam0.z * u.z,
        p.cam1.x * u.x + p.cam1.y * u.y + p.cam1.z * u.z,
        p.cam2.x * u.x + p.cam2.y * u.y + p.cam2.z * u.z,
    );
    textureStore(dst, xy, vec4<f32>(e, s.a));
}

// Up to three terms of cpu::spread at once, added in its order, orig's alpha.
@compute @workgroup_size(8, 8)
fn film_acc(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let o = textureLoad(orig, xy, 0);
    var sum = o.rgb * p.k0.xyz + textureLoad(src, xy, 0).rgb * p.k1.xyz;
    sum += textureLoad(aux_a, xy, 0).rgb * p.k2.xyz;
    sum += textureLoad(aux_b, xy, 0).rgb * p.k3.xyz;
    textureStore(dst, xy, vec4<f32>(sum, o.a));
}

@compute @workgroup_size(8, 8)
fn film_couple(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let e = textureLoad(src, xy, 0);
    let d = curve_at(p.at_curve, log_e(e.rgb) * p.gamma);
    let silver = select(d, p.top.xyz - d, (p.flags & 2u) != 0u);
    let held = silver.x * p.cpl0.xyz + silver.y * p.cpl1.xyz + silver.z * p.cpl2.xyz;
    textureStore(dst, xy, vec4<f32>(held, 1.0));
}

fn normal(lane: u32, x: i32, y: i32) -> f32 {
    let u1 = max(nc_hash01(p.seed, lane * 2u, x, y, p.tick), 1e-7);
    let u2 = nc_hash01(p.seed, lane * 2u + 1u, x, y, p.tick);
    return sqrt(-2.0 * log(u1)) * cos(6.2831853 * u2);
}

@compute @workgroup_size(8, 8)
fn film_noise(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let own = sqrt(p.grain_colour);
    let mono = sqrt(1.0 - p.grain_colour);
    let at = xy - p.origin.xy;
    let gx = i32(floor(f32(at.x) * p.grain_x));
    var n = vec3<f32>(0.0);
    if (own > 0.0) {
        n = own * vec3<f32>(normal(0u, gx, at.y), normal(1u, gx, at.y), normal(2u, gx, at.y));
    }
    if (mono > 0.0) {
        n += mono * normal(3u, gx, at.y);
    }
    textureStore(dst, xy, vec4<f32>(n, 1.0));
}

fn sigma(d: vec3<f32>) -> vec3<f32> {
    return sqrt(max(grain_at(d), vec3<f32>(0.0))) * p.grain;
}

fn to_rec709(m0: vec4<f32>, m1: vec4<f32>, m2: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        m0.x * v.x + m0.y * v.y + m0.z * v.z,
        m1.x * v.x + m1.y * v.y + m1.z * v.z,
        m2.x * v.x + m2.y * v.y + m2.z * v.z,
    );
}

fn shown(e: vec3<f32>, corr: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let grain_on = (p.flags & 4u) != 0u;
    let slope = max(abs(p.slope.xyz), vec3<f32>(1e-3));
    if (p.shown == 3u) {
        var out = e * 0.184;
        if (grain_on) {
            let d = p.grey.xyz + p.slope.xyz * (log(max(e, vec3<f32>(1e-10))) * 0.4342944819);
            out *= pow(vec3<f32>(10.0), sigma(d) * n / slope);
        }
        return out;
    }
    let x = log_e(e);
    var d = vec3<f32>(0.0);
    if ((p.flags & 1u) != 0u) {
        d = curve_at(p.at_curve0, (x - corr) * p.gamma);
    } else {
        d = curve_at(p.at_curve, x * p.gamma);
    }
    if (grain_on) {
        d += sigma(d) * n;
    }
    var out = vec3<f32>(0.0);
    if (p.shown == 1u) {
        out = to_rec709(p.inv0, p.inv1, p.inv2, pow(vec3<f32>(10.0), (d - p.grey.xyz) / slope));
    } else {
        if (p.shown == 0u) {
            let lp = cube_at(0u, vec3<f32>(p.dfloor), p.top.xyz, d);
            d = curve_at(p.at_print_curve, (lp + p.print_gain.xyz) * p.print_gamma);
        }
        let xyz = pow(vec3<f32>(10.0), cube_at(p.lut_n * p.lut_n * p.lut_n, p.scan_low.xyz, p.scan_top.xyz, d));
        out = to_rec709(p.out0, p.out1, p.out2, xyz);
    }
    return in_gamut(out);
}

fn weaving() -> bool {
    return p.weave.x != 0.0 || p.weave.y != 0.0;
}

fn mixed(xy: vec2<i32>, px: vec4<f32>) -> vec4<f32> {
    return textureLoad(orig, xy, 0) * (1.0 - p.weave.z) + px * p.weave.z;
}

// == cpu::develop, and cpu::finish too while the gate is still. aux_a is the
// couplers' hold, aux_b the grain's draw; bound to src and unread when off.
@compute @workgroup_size(8, 8)
fn film_develop(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let e = textureLoad(src, xy, 0);
    var corr = vec3<f32>(0.0);
    if ((p.flags & 1u) != 0u) {
        corr = textureLoad(aux_a, xy, 0).rgb;
    }
    var n = vec3<f32>(0.0);
    if ((p.flags & 4u) != 0u) {
        n = textureLoad(aux_b, xy, 0).rgb;
    }
    var px = vec4<f32>(shown(e.rgb, corr, n) * e.a, e.a);
    if (!weaving()) {
        px = mixed(xy, px);
    }
    textureStore(dst, xy, px);
}

// == cpu::finish: the gate's place, edges held, then the Mix.
@compute @workgroup_size(8, 8)
fn film_finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (!inside(xy)) {
        return;
    }
    let size = vec2<i32>(textureDimensions(src));
    var out = vec4<f32>(0.0);
    if (!weaving()) {
        out = textureLoad(src, xy, 0);
    } else {
        let s = vec2<f32>(xy) - p.weave.xy;
        let f0 = floor(s);
        let f = s - f0;
        let i0 = vec2<i32>(f0);
        let hi = size - 1;
        let a = textureLoad(src, clamp(i0, vec2<i32>(0), hi), 0);
        let b = textureLoad(src, clamp(i0 + vec2<i32>(1, 0), vec2<i32>(0), hi), 0);
        let c = textureLoad(src, clamp(i0 + vec2<i32>(0, 1), vec2<i32>(0), hi), 0);
        let d = textureLoad(src, clamp(i0 + vec2<i32>(1, 1), vec2<i32>(0), hi), 0);
        let top = a + (b - a) * f.x;
        let bottom = c + (d - c) * f.x;
        out = mixed(xy, top + (bottom - top) * f.y);
    }
    textureStore(dst, xy, out);
}

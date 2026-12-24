struct P {
    wg1: vec4<f32>,
    wg2: vec4<f32>,
    wf: vec4<f32>,
    tint: vec4<f32>,
    light: vec4<f32>,
    amt: vec4<f32>,
    flags: vec4<u32>,
    taps: vec4<i32>,
    dims: vec4<i32>,
    slots: vec4<i32>,
};

const MATTE: u32 = 1u;
const KARIS: u32 = 2u;
const EXTRA: u32 = 4u;
const SCATTER_ONLY: u32 = 8u;
const DOWN: u32 = 16u;
const NO_COARSE: u32 = 32u;
const NO_NEAR: u32 = 64u;
const STREAK: u32 = 128u;
const MAP: u32 = 256u;
const WEAKEST: u32 = 512u;
const CORE_SOFT: f32 = 2.0;

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var aux: texture_2d<f32>;
@group(0) @binding(4) var third: texture_2d<f32>;
@group(0) @binding(7) var streaks: texture_2d<f32>;
@group(0) @binding(8) var mapped: texture_2d<f32>;
@group(0) @binding(9) var grid: texture_storage_2d<rgba32float, write>;
@group(0) @binding(5) var lvl: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var keep: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> p: P;
@group(0) @binding(10) var lines: texture_2d<f32>;
@group(0) @binding(11) var between: sampler;

fn at(t: texture_2d<f32>, origin: vec2<i32>, x: i32, y: i32, lw: i32, lh: i32, side: i32) -> vec4<f32> {
    return textureLoad(t, origin + vec2<i32>(clamp(x, 0, lw - 1) + side * lw, clamp(y, 0, lh - 1)), 0);
}

fn gate(xy: vec2<i32>) -> f32 {
    if ((p.flags.w & MATTE) == 0u) {
        return 1.0;
    }
    let m = textureLoad(third, xy, 0);
    return clamp(m.r * 0.2126 + m.g * 0.7152 + m.b * 0.0722, 0.0, 1.0);
}

fn gauss(i: i32, r: i32, sigma: f32) -> f32 {
    if (abs(i) > r) {
        return 0.0;
    }
    if (sigma <= 0.0) {
        return 1.0;
    }
    return exp(-f32(i * i) / (2.0 * sigma * sigma));
}

fn karis(c: vec4<f32>) -> f32 {
    if ((p.flags.w & KARIS) == 0u) {
        return 1.0;
    }
    return 1.0 / (1.0 + max(max(max(c.r, c.g), c.b), 0.0));
}

struct Lift {
    light: vec4<f32>,
    lifted: vec4<f32>,
};

fn held(v: vec4<f32>) -> vec4<f32> {
    return clamp(v, vec4<f32>(-65504.0), vec4<f32>(65504.0));
}

fn lift(read: vec4<f32>) -> Lift {
    let c = held(read);
    let stops = p.light.x;
    let threshold = p.light.y;
    let knee = p.light.z;
    let response = p.light.w;
    var m = max(max(c.r, c.g), c.b);
    if ((p.flags.w & WEAKEST) != 0u) {
        m = min(min(c.r, c.g), c.b);
    }
    var s = 0.0;
    if (knee > 0.0) {
        let t = clamp((m - threshold + knee) / knee, 0.0, 1.0);
        s = t * t * (3.0 - 2.0 * t);
    } else if (m >= threshold) {
        s = 1.0;
    }
    let gain = exp2(stops * s);
    let lifted = vec4<f32>(c.rgb * gain, c.a);
    var light = vec4<f32>(lifted.rgb * s, c.a * s);
    let peak = max(max(light.r, light.g), light.b);
    if (peak > 1.0) {
        light = vec4<f32>(light.rgb * pow(peak, response - 1.0), light.a);
    }
    return Lift(light, lifted);
}

fn bilinear(t: texture_2d<f32>, origin: vec2<i32>, lw: i32, lh: i32, x: i32, y: i32, side: i32) -> vec4<f32> {
    let s = (vec2<f32>(f32(x), f32(y)) + 0.5) * 0.5 - 0.5;
    let f0 = floor(s);
    let f = s - f0;
    let x0 = i32(f0.x);
    let y0 = i32(f0.y);
    let a = at(t, origin, x0, y0, lw, lh, side);
    let b = at(t, origin, x0 + 1, y0, lw, lh, side);
    let d = at(t, origin, x0, y0 + 1, lw, lh, side);
    let e = at(t, origin, x0 + 1, y0 + 1, lw, lh, side);
    let top = a + (b - a) * f.x;
    let bottom = d + (e - d) * f.x;
    return top + (bottom - top) * f.y;
}

fn place(gid: vec3<u32>) -> vec3<i32> {
    let xy = vec2<i32>(gid.xy);
    let ow = p.dims.z;
    let side = xy.x / max(ow, 1);
    if (side >= i32(p.flags.x) || xy.y >= p.dims.w) {
        return vec3<i32>(-1);
    }
    return vec3<i32>(xy.x - side * ow, xy.y, side);
}

@compute @workgroup_size(8, 8)
fn ls_bright(@builtin(global_invocation_id) gid: vec3<u32>) {
    let q = place(gid);
    if (q.z < 0) {
        return;
    }
    let full = vec2<i32>(textureDimensions(src));
    let glow = u32(q.z) + p.flags.y == 0u;
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k = k + 1) {
        let at_xy = vec2<i32>(min(2 * q.x + (k & 1), full.x - 1), min(2 * q.y + (k >> 1u), full.y - 1));
        let l = lift(textureLoad(src, at_xy, 0) * gate(at_xy));
        var c = l.lifted;
        if (glow) {
            c = l.light;
        }
        let wt = karis(c);
        total = total + wt;
        acc = acc + wt * c;
    }
    textureStore(lvl, vec2<i32>(gid.xy), held(acc / total));
}

fn across(x: i32, y: i32, side: i32) -> vec4<f32> {
    let o = vec2<i32>(0);
    if ((p.flags.w & DOWN) == 0u) {
        return at(src, o, x, y, p.dims.x, p.dims.y, side);
    }
    let xc = clamp(x, 0, p.dims.z - 1);
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < 4; k = k + 1) {
        acc = acc + at(src, o, 2 * xc + (k & 1), 2 * y + (k >> 1u), p.dims.x, p.dims.y, side);
    }
    return acc / 4.0;
}

@compute @workgroup_size(64, 1)
fn ls_h(@builtin(global_invocation_id) gid: vec3<u32>) {
    let q = place(gid);
    if (q.z < 0) {
        return;
    }
    let r = max(p.taps.x, p.taps.y);
    var a1 = vec4<f32>(0.0);
    var a2 = vec4<f32>(0.0);
    var s1 = 0.0;
    var s2 = 0.0;
    for (var i = -r; i <= r; i = i + 1) {
        let c = across(q.x + i, q.y, q.z);
        let w1 = gauss(i, p.taps.x, p.wf.z);
        let w2 = gauss(i, p.taps.y, p.wf.w);
        s1 = s1 + w1;
        s2 = s2 + w2;
        a1 = a1 + w1 * c;
        a2 = a2 + w2 * c;
    }
    textureStore(lvl, vec2<i32>(gid.xy), a1 / s1);
    textureStore(keep, vec2<i32>(gid.xy), a2 / s2);
}

@compute @workgroup_size(8, 8)
fn ls_v(@builtin(global_invocation_id) gid: vec3<u32>) {
    let q = place(gid);
    if (q.z < 0) {
        return;
    }
    let o = vec2<i32>(0);
    let r = max(p.taps.x, p.taps.y);
    var a1 = vec4<f32>(0.0);
    var a2 = vec4<f32>(0.0);
    var s1 = 0.0;
    var s2 = 0.0;
    for (var i = -r; i <= r; i = i + 1) {
        let w1 = gauss(i, p.taps.x, p.wf.z);
        let w2 = gauss(i, p.taps.y, p.wf.w);
        s1 = s1 + w1;
        s2 = s2 + w2;
        if (abs(i) <= p.taps.x) {
            a1 = a1 + w1 * at(src, o, q.x, q.y + i, p.dims.z, p.dims.w, q.z);
        }
        if (abs(i) <= p.taps.y) {
            a2 = a2 + w2 * at(aux, o, q.x, q.y + i, p.dims.z, p.dims.w, q.z);
        }
    }
    let g1 = a1 / s1;
    let g2 = a2 / s2;
    var w1 = p.wg1;
    var w2 = p.wg2;
    if (u32(q.z) + p.flags.y != 0u) {
        w1 = vec4<f32>(p.wf.x);
        w2 = vec4<f32>(p.wf.y);
    }
    textureStore(lvl, vec2<i32>(gid.xy), g2);
    textureStore(keep, p.slots.xy + vec2<i32>(gid.xy), w1 * g1 + w2 * g2);
}

@compute @workgroup_size(8, 8)
fn ls_up(@builtin(global_invocation_id) gid: vec3<u32>) {
    let q = place(gid);
    if (q.z < 0) {
        return;
    }
    var res = vec4<f32>(0.0);
    if ((p.flags.w & NO_NEAR) == 0u) {
        res = textureLoad(aux, p.slots.xy + vec2<i32>(gid.xy), 0);
    }
    if ((p.flags.w & EXTRA) != 0u) {
        res = res + textureLoad(aux, p.taps.xy + vec2<i32>(gid.xy), 0);
    }
    if ((p.flags.w & NO_COARSE) == 0u) {
        res = bilinear(src, p.slots.zw, p.dims.x, p.dims.y, q.x, q.y, q.z) + res;
    }
    textureStore(lvl, vec2<i32>(gid.xy), held(res));
}

@compute @workgroup_size(8, 8)
fn ls_combine(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(src));
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= size.x || xy.y >= size.y) {
        return;
    }
    let o = textureLoad(src, xy, 0);
    let halves = i32(p.flags.x);
    var add = vec4<f32>(0.0);
    for (var side = 0; side < halves; side = side + 1) {
        let v = bilinear(aux, p.slots.zw, p.dims.x, p.dims.y, xy.x, xy.y, side);
        if (u32(side) + p.flags.y == 0u) {
            add = add + p.amt.x * v;
        } else {
            let k = gate(xy);
            add = add + p.amt.y * (vec4<f32>(p.tint.rgb, 1.0) * v - k * o);
        }
    }
    if ((p.flags.w & STREAK) != 0u) {
        add = add + p.wg1 * bilinear(streaks, vec2<i32>(0), p.dims.x, p.dims.y, xy.x, xy.y, 0);
    }
    if ((p.flags.w & MAP) != 0u) {
        let s = (vec2<f32>(xy) + 0.5) / p.wg2.y - 0.5;
        add = add + p.wg2.x * max(tap_at(mapped, 0, p.taps.x, p.taps.y, s), vec4<f32>(0.0));
    }
    var result = vec4<f32>(o.rgb + add.rgb, clamp(o.a + add.a, 0.0, 1.0));
    if ((p.flags.w & SCATTER_ONLY) != 0u) {
        result = vec4<f32>(add.rgb, clamp(add.a, 0.0, 1.0));
    }
    textureStore(dst, xy, o + (result - o) * p.amt.z);
}

fn tap_at(t: texture_2d<f32>, side: i32, lw: i32, lh: i32, pos: vec2<f32>) -> vec4<f32> {
    let f0 = floor(pos);
    let f = pos - f0;
    let x0 = i32(f0.x);
    let y0 = i32(f0.y);
    let o = vec2<i32>(0);
    let a = at(t, o, x0, y0, lw, lh, side);
    let b = at(t, o, x0 + 1, y0, lw, lh, side);
    let d = at(t, o, x0, y0 + 1, lw, lh, side);
    let e = at(t, o, x0 + 1, y0 + 1, lw, lh, side);
    let top = a + (b - a) * f.x;
    let bottom = d + (e - d) * f.x;
    return top + (bottom - top) * f.y;
}

fn line_at(side: i32, lw: i32, lh: i32, pos: vec2<f32>) -> vec4<f32> {
    let in_own_half = clamp(pos, vec2<f32>(0.0), vec2<f32>(f32(lw), f32(lh)) - 1.0);
    let at = in_own_half + vec2<f32>(f32(side * lw), 0.0) + 0.5;
    return textureSampleLevel(lines, between, at / vec2<f32>(textureDimensions(lines)), 0.0);
}

fn streak_tap(side: i32, lw: i32, lh: i32, pos: vec2<f32>, off: vec2<f32>) -> vec4<f32> {
    let rainbow = p.wg2.y;
    let g = line_at(side, lw, lh, pos - off);
    if (rainbow == 0.0) {
        return g;
    }
    let r = line_at(side, lw, lh, pos - off * (1.0 + rainbow));
    let b = line_at(side, lw, lh, pos - off * (1.0 - rainbow));
    return vec4<f32>(r.r, g.g, b.b, g.a);
}

fn streak_across(side: i32, lw: i32, lh: i32, first: bool, pos: vec2<f32>, off: vec2<f32>, perp: vec2<f32>) -> vec4<f32> {
    let n = i32(p.tint.x);
    if (!first || n == 0) {
        return streak_tap(side, lw, lh, pos, off);
    }
    var acc = vec4<f32>(0.0);
    var total = 0.0;
    let sigma = p.tint.z;
    for (var i = -n; i <= n; i = i + 1) {
        let d = f32(i) * p.tint.y;
        let g = exp(-(d * d) / (2.0 * sigma * sigma));
        total = total + g;
        acc = acc + g * streak_tap(side, lw, lh, pos + d * perp, off);
    }
    return acc / total;
}

fn streak_weight(t: i32) -> f32 {
    if (t >= 4) {
        return p.wg2.w;
    }
    return p.wf[t];
}

fn streak_gather(side: i32, lw: i32, lh: i32, first: bool, pos: vec2<f32>, dir: vec2<f32>, perp: vec2<f32>) -> vec4<f32> {
    var read = side;
    var start = 0;
    if (first) {
        read = 0;
        start = side;
    }
    var acc = vec4<f32>(0.0);
    for (var t = start; t < start + 4; t = t + 1) {
        let off = f32(t) * p.wg2.x * dir;
        acc = acc + streak_weight(t) * streak_across(read, lw, lh, first, pos, off, perp);
    }
    return acc;
}

fn streak_dir(pos: vec2<f32>, lw: i32, lh: i32) -> vec2<f32> {
    var b = vec2<f32>(1.0, 0.0);
    let mode = i32(p.wg1.w);
    if (mode != 0) {
        let v = pos - (vec2<f32>(f32(lw), f32(lh)) - 1.0) * 0.5;
        let len = sqrt(v.x * v.x + v.y * v.y);
        if (len > 1e-3) {
            b = v / len;
        }
        if (mode == 2) {
            b = vec2<f32>(-b.y, b.x);
        }
    }
    let c = p.wg1.x;
    let s = p.wg1.y;
    return vec2<f32>(b.x * c + b.y * s, -b.x * s + b.y * c);
}

@compute @workgroup_size(8, 8)
fn ls_streak(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lw = p.dims.x;
    let lh = p.dims.y;
    let fin = p.dims.z == 1;
    let xy = vec2<i32>(gid.xy);
    var sides = 2;
    if (p.dims.z != 0) {
        sides = 1;
    }
    if (xy.x >= sides * lw || xy.y >= lh) {
        return;
    }
    let side = xy.x / lw;
    let pos = vec2<f32>(f32(xy.x - side * lw), f32(xy.y));
    let d = streak_dir(pos, lw, lh);
    let dir = vec2<f32>(d.x * p.wg1.z, d.y);
    let perp = vec2<f32>(-d.y, d.x);
    let first = p.tint.w > 0.5;
    if (p.dims.z == 2) {
        textureStore(lvl, xy, held(streak_across(0, lw, lh, true, pos, vec2<f32>(0.0), perp)));
        return;
    }
    if (fin) {
        var acc = vec4<f32>(0.0);
        if (p.dims.w == 0) {
            acc = textureLoad(aux, xy, 0);
        }
        let s = streak_gather(0, lw, lh, first, pos, dir, perp) + streak_gather(1, lw, lh, first, pos, -dir, perp);
        textureStore(lvl, xy, held(acc + p.wg2.z * s));
        return;
    }
    var along = dir;
    if (side == 1) {
        along = -dir;
    }
    textureStore(lvl, xy, held(streak_gather(side, lw, lh, first, pos, along, perp)));
}

@compute @workgroup_size(8, 8)
fn ls_map_seed(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    if (xy.x >= p.dims.x || xy.y >= p.dims.y) {
        return;
    }
    var acc = vec4<f32>(0.0);
    if (xy.x < p.dims.z && xy.y < p.dims.w) {
        let q = p.taps.x;
        let full = vec2<i32>(textureDimensions(src));
        for (var j = 0; j < q; j = j + 1) {
            for (var i = 0; i < q; i = i + 1) {
                let at_xy = min(xy * q + vec2<i32>(i, j), full - 1);
                acc = acc + lift(textureLoad(src, at_xy, 0) * gate(at_xy)).light;
            }
        }
        acc = acc / f32(q * q);
    }
    textureStore(grid, xy, acc);
}

fn psf_texel(x: i32, y: i32) -> vec3<f32> {
    if (x < 0 || y < 0 || x >= p.taps.x || y >= p.taps.y) {
        return vec3<f32>(0.0);
    }
    return textureLoad(src, vec2<i32>(x, y), 0).rgb;
}

fn psf_at(pos: vec2<f32>) -> vec3<f32> {
    let f0 = floor(pos);
    let f = pos - f0;
    let x0 = i32(f0.x);
    let y0 = i32(f0.y);
    let a = psf_texel(x0, y0);
    let b = psf_texel(x0 + 1, y0);
    let d = psf_texel(x0, y0 + 1);
    let e = psf_texel(x0 + 1, y0 + 1);
    let top = a + (b - a) * f.x;
    let bottom = d + (e - d) * f.x;
    return top + (bottom - top) * f.y;
}

fn core_weight(r: f32, core: f32) -> f32 {
    if (core <= 0.0) {
        return 1.0;
    }
    let u = (r - core) / CORE_SOFT;
    if (u <= 0.0) {
        return 0.0;
    }
    if (u >= 1.0) {
        return 1.0;
    }
    return u * u * (3.0 - 2.0 * u);
}

@compute @workgroup_size(8, 8)
fn ls_map_place(@builtin(global_invocation_id) gid: vec3<u32>) {
    let xy = vec2<i32>(gid.xy);
    let n = p.dims.x;
    let m = p.dims.y;
    if (xy.x >= n || xy.y >= m) {
        return;
    }
    var d = xy;
    if (d.x > p.dims.z) {
        d.x = d.x - n;
    }
    if (d.y > p.dims.w) {
        d.y = d.y - m;
    }
    var v = vec3<f32>(0.0);
    if (abs(d.x) <= p.dims.z && abs(d.y) <= p.dims.w) {
        let t = max(p.taps.z, 1);
        for (var j = 0; j < t; j = j + 1) {
            for (var i = 0; i < t; i = i + 1) {
                let o = vec2<f32>(f32(d.x), f32(d.y)) + (vec2<f32>(f32(i), f32(j)) + 0.5) / f32(t) - 0.5;
                let s = p.wg2.xy + vec2<f32>(p.wg1.x * o.x + p.wg1.y * o.y, p.wg1.z * o.x + p.wg1.w * o.y);
                v = v + psf_at(s);
            }
        }
        let r = sqrt(f32(d.x * d.x + d.y * d.y)) * p.wg2.w;
        v = v * (core_weight(r, p.wg2.z) / f32(t * t));
    }
    textureStore(grid, xy, vec4<f32>(v, 0.0));
}

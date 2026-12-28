struct Strip {
    size: vec2<f32>,
    view: f32,
    run: f32,
    open: f32,
    close: f32,
    base: i32,
    low: i32,
    film: vec4<f32>,
    hole: vec4<f32>,
    gate: vec4<f32>,
    band: vec4<f32>,
    track: vec4<f32>,
    look: vec4<f32>,
    kind: vec4<i32>,
    count: vec4<i32>,
    cell: vec4<f32>,
    slots: array<vec4<i32>, 8>,
    bend: array<vec4<f32>, 256>,
};

@group(0) @binding(0) var pictures: texture_2d<f32>;
@group(0) @binding(1) var lettering: texture_2d<f32>;
@group(0) @binding(2) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var<uniform> s: Strip;
@group(0) @binding(5) var smp: sampler;

const SLOPE: f32 = 0.43958333;
const STILL_TAPS: f32 = 2.0;
const MOST_TAPS: f32 = 32.0;
const FADE: f32 = 0.4;

fn sane(c: vec3<f32>) -> vec3<f32> {
    return min(select(vec3<f32>(0.0), c, c > vec3<f32>(0.0)), vec3<f32>(4096.0));
}

fn shown(c: vec3<f32>) -> vec3<f32> {
    let v = sane(c);
    let low = v * 12.92;
    let mid = 1.055 * pow(max(v, vec3<f32>(1e-6)), vec3<f32>(1.0 / 2.4)) - 0.055;
    let high = 1.0 + (v - 1.0) * SLOPE;
    return select(select(low, mid, v > vec3<f32>(0.0031308)), high, v > vec3<f32>(1.0));
}

fn light(c: vec3<f32>) -> vec3<f32> {
    let v = sane(c);
    let low = v / 12.92;
    let mid = pow((v + 0.055) / 1.055, vec3<f32>(2.4));
    let high = 1.0 + (v - 1.0) / SLOPE;
    return select(select(low, mid, v > vec3<f32>(0.04045)), high, v > vec3<f32>(1.0));
}

fn hash(x: i32, y: i32, k: u32) -> f32 {
    var h = (bitcast<u32>(x) * 0x9e3779b1u) ^ (bitcast<u32>(y) * 0x85ebca77u) ^ (k * 0xc2b2ae3du);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0;
}

struct Spot {
    n: i32,
    u: f32,
    x: f32,
};

struct Along {
    at: i32,
    part: f32,
    per: f32,
};

fn along(m: Spot, freq: f32) -> Along {
    let per = max(round(freq * s.film.y), 1.0);
    let v = m.u * per;
    let whole = floor(v);
    return Along(m.n * i32(per) + i32(whole), v - whole, per / s.film.y);
}

fn ease(t: f32) -> f32 {
    return t * t * (3.0 - 2.0 * t);
}

fn kept(freq: f32, px: f32) -> f32 {
    return clamp(1.5 - freq * px, 0.0, 1.0);
}

fn line(m: Spot, freq: f32, y: i32, k: u32, px: f32) -> f32 {
    let a = along(m, freq);
    let v = mix(hash(a.at, y, k), hash(a.at + 1, y, k), ease(a.part));
    return mix(0.5, v, kept(freq, px));
}

fn grain(m: Spot, freq: vec2<f32>, k: u32, px: f32) -> f32 {
    let left = kept(max(freq.x, freq.y), px);
    if (left <= 0.0) {
        return 0.5;
    }
    let a = along(m, freq.y);
    let x = m.x * freq.x;
    let i = i32(floor(x));
    let f = ease(x - floor(x));
    let g = ease(a.part);
    let top = mix(hash(i, a.at, k), hash(i + 1, a.at, k), f);
    let low = mix(hash(i, a.at + 1, k), hash(i + 1, a.at + 1, k), f);
    return mix(0.5, mix(top, low, g), left);
}

fn box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + r;
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn hole(m: Spot) -> f32 {
    let pitch = s.film.z;
    let y = m.u * s.film.y - s.film.w + pitch * 0.5;
    let q = y - floor(y / pitch) * pitch - pitch * 0.5;
    let half = s.hole.xy * 0.5;
    let in_from = s.hole.w + half.x;
    var d = box(vec2<f32>(m.x - in_from, q), half, s.hole.z);
    if (s.kind.w != 0) {
        d = min(d, box(vec2<f32>(m.x - s.film.x + in_from, q), half, s.hole.z));
    }
    return d;
}

fn picture(n: i32, uv: vec2<f32>) -> vec3<f32> {
    let i = clamp(n - s.base - s.low, 0, s.count.y - 1);
    let slot = s.slots[i / 4][i % 4];
    let at = vec2<f32>(f32(slot % s.count.z), f32(slot / s.count.z));
    let half = 0.5 / s.cell.xy;
    let p = (at + clamp(uv, half, 1.0 - half)) * s.cell.xy / s.cell.zw;
    return shown(textureSampleLevel(pictures, smp, p, 0.0).rgb);
}

fn letter(m: Spot, v: f32, side: i32) -> f32 {
    let row = clamp(m.n - s.base - s.low, 0, s.count.y - 1) + side * s.count.y;
    let size = vec2<i32>(textureDimensions(lettering));
    let tall = size.y / (2 * s.count.y);
    let room = vec2<f32>(f32(size.x), f32(tall));
    let at = clamp(vec2<f32>(m.u, v) * room - 0.5, vec2<f32>(0.0), max(room - 1.0, vec2<f32>(0.0)));
    let a = vec2<i32>(at);
    let b = min(a + 1, max(vec2<i32>(size.x, tall) - 1, vec2<i32>(0)));
    let f = at - floor(at);
    let down = vec2<i32>(0, row * tall);
    let top = mix(
        textureLoad(lettering, down + a, 0).r,
        textureLoad(lettering, down + vec2<i32>(b.x, a.y), 0).r,
        f.x,
    );
    let low = mix(
        textureLoad(lettering, down + vec2<i32>(a.x, b.y), 0).r,
        textureLoad(lettering, down + b, 0).r,
        f.x,
    );
    return mix(top, low, f.y);
}

fn lit(c: vec3<f32>) -> vec3<f32> {
    return c * (0.35 + 0.65 * s.look.z);
}

fn frame(m: Spot, px: f32, rebate: vec3<f32>, bare: vec3<f32>) -> vec3<f32> {
    let fine = s.gate.z / 16.0;
    let jog = (vec2<f32>(hash(m.n, 0, 3u), hash(m.n, 0, 9u)) - 0.5) * s.look.x * 0.012 * s.gate.z;
    let g = vec2<f32>(m.x - s.gate.x, (m.u - 0.5) * s.film.y) - jog;
    var d = box(g, s.gate.yz * 0.5, s.gate.w);
    let soft = 0.035 * fine + px * 0.5;
    if (d > soft + 0.02 * fine) {
        return bare;
    }
    d += (grain(m, vec2<f32>(9.0), 1u, px) - 0.5) * 0.035 * fine;
    let ink = 1.0 - smoothstep(-soft, soft, d);
    var uv = g / s.gate.yz + 0.5;
    if (s.kind.x != 0) {
        uv = uv.yx;
    }
    var p = picture(m.n, uv);
    p *= 1.0 + (hash(m.n, 0, 40u) - 0.5) * 0.10 * s.look.x;
    let v = uv - 0.5;
    p *= 1.0 - 0.30 * dot(v, v);
    if (s.kind.y == 1) {
        p = max(mix(vec3<f32>(dot(p, vec3<f32>(0.3, 0.6, 0.1))), p, 1.18), vec3<f32>(0.0));
    }
    if (s.kind.y == 2) {
        let left = 1.0 - clamp(p, vec3<f32>(0.0), vec3<f32>(1.0));
        p = rebate * (0.05 + 0.98 * pow(left, vec3<f32>(1.15, 1.25, 1.35)));
    } else {
        p = p * (0.35 + 0.85 * s.look.z) + 0.004;
    }
    return mix(bare, p, ink);
}

fn wave(m: Spot, fine: f32) -> f32 {
    let px = max(fine, abs(s.close - s.open) * 0.8);
    let cycles = max(round(11.0 * s.film.y / 6.2831853), 1.0);
    let turn = (m.u * cycles + 0.6366198 * line(m, 2.0, 0, 12u, px)) * 6.2831853;
    let beat = mix(0.6366198, abs(sin(turn)), kept(2.0 * cycles / s.film.y, px));
    let loud = line(m, 0.35, 0, 180u, px);
    return (0.10 + 0.90 * loud * loud * (0.35 + 0.65 * beat * line(m, 5.0, 0, 13u, px))) * s.track.y;
}

fn sound(m: Spot, px: f32, rebate: vec3<f32>, under: vec3<f32>) -> vec3<f32> {
    let half = px * 0.5;
    if (s.kind.z == 2) {
        let e = min(m.x, s.film.x - m.x);
        let outer = smoothstep(0.20 - half, 0.20 + half, e) * (1.0 - smoothstep(5.28 - half, 5.28 + half, e));
        let inner = smoothstep(8.38 - half, 8.38 + half, e) * (1.0 - smoothstep(10.54 - half, 10.54 + half, e));
        let brown = vec3<f32>(0.215, 0.115, 0.075) * (0.95 + 0.07 * grain(m, vec2<f32>(16.0), 14u, px));
        return mix(under, brown, max(outer, inner));
    }
    let a = abs(m.x - s.track.x);
    let bed = 1.0 - smoothstep(-half, half, a - s.track.y * 1.08);
    if (bed <= 0.0) {
        return under;
    }
    let t = 1.0 - smoothstep(-half, half, a - wave(m, px));
    return mix(mix(under, rebate * 0.5, bed), lit(vec3<f32>(0.93, 0.90, 0.82)), t * bed);
}

fn printed(m: Spot, px: f32, under: vec3<f32>) -> vec3<f32> {
    var c = under;
    for (var side = 0; side < 2; side++) {
        let left = select(s.band.x, s.band.z, side == 1);
        var v = (m.x - left) / s.band.y;
        if (left < 0.0 || v <= 0.0 || v >= 1.0) {
            continue;
        }
        if (s.kind.x == 0) {
            v = 1.0 - v;
        }
        let t = letter(m, v, side) * (0.72 + 0.28 * grain(m, vec2<f32>(3.0), 15u, px));
        var ink = lit(vec3<f32>(1.0, 0.60, 0.16));
        if (s.kind.y == 0 || s.kind.z == 2) {
            ink = lit(vec3<f32>(0.86, 0.84, 0.74));
        } else if (s.kind.y == 2) {
            ink = vec3<f32>(0.30, 0.12, 0.05);
        }
        c = mix(c, ink, t);
    }
    return c;
}

fn scratched(m: Spot, px: f32, size: f32, wear: f32, under: vec3<f32>) -> vec3<f32> {
    var sc = 0.0;
    for (var k = 0; k < 3; k++) {
        let per = (1.4 + f32(k) * 1.7) * size;
        let col = i32(floor(m.x * per));
        let id = u32(k) * 4u + 20u;
        let r = hash(col, 0, id);
        let on = smoothstep(
            1.0 - 0.42 * wear,
            1.0,
            r * 0.55 + 0.45 * line(m, size * 0.07, col, id + 1u, px) + 0.10,
        );
        if (on <= 0.0) {
            continue;
        }
        let at = (f32(col) + 0.5 + 0.55 * (line(m, size * 0.05, col, id + 2u, px) - 0.5)) / per;
        let wide = 0.028 / size;
        let edge = max(px, wide);
        sc += on * clamp(wide / edge, 0.0, 1.0) * (1.0 - smoothstep(0.0, edge, abs(m.x - at)));
    }
    if (sc <= 0.0) {
        return under;
    }
    let ink = select(vec3<f32>(0.80, 0.84, 0.72), vec3<f32>(0.25, 0.10, 0.04), s.kind.y == 2);
    let worn = 0.4 + grain(m, vec2<f32>(3.0, 0.6), 32u, px);
    return mix(under, ink, clamp(sc, 0.0, 1.0) * 0.42 * wear * worn);
}

fn dusty(m: Spot, px: f32, size: f32, wear: f32, under: vec3<f32>) -> vec3<f32> {
    var c = under;
    for (var k = 0; k < 2; k++) {
        let per = select(1.25, 0.38, k == 0) * size;
        let a = along(m, per);
        let x = m.x * per;
        let i = i32(floor(x));
        let id = u32(k) * 10u + 40u;
        if (hash(i, a.at, id) >= wear * 0.20) {
            continue;
        }
        let spot = 0.2 + 0.6 * vec2<f32>(hash(i, a.at, id + 1u), hash(i, a.at, id + 2u));
        let e = (vec2<f32>(x - floor(x), a.part) - spot) / vec2<f32>(per, a.per);
        let turn = hash(i, a.at, id + 3u) * 6.28;
        let way = vec2<f32>(cos(turn), sin(turn));
        let q = vec2<f32>(e.x * way.x + e.y * way.y, e.y * way.x - e.x * way.y);
        let big = hash(i, a.at, id + 4u) * hash(i, a.at, id + 5u);
        let true_size = min((0.035 + 0.26 * big * big) / size, 0.15 / per);
        let seen = max(true_size, px * 0.5);
        let rough = 0.7 + 0.6 * grain(m, vec2<f32>(14.0 * size), 60u, px);
        let long = 1.0 + 2.0 * hash(i, a.at, id + 6u);
        let d = length(q * vec2<f32>(1.0, long)) - seen * rough;
        let soft = max(px * 0.6, min(abs(s.close - s.open) * 0.2, seen));
        let cover = (1.0 - smoothstep(-soft, soft, d)) * (true_size / seen) * (true_size / seen);
        let bright = vec3<f32>(0.9, 0.88, 0.8) * (0.3 + 0.6 * s.look.z);
        let ink = select(bright, vec3<f32>(0.02), hash(i, a.at, id + 7u) > 0.35);
        c = mix(c, ink, cover * 0.85);
    }
    return c;
}

fn film(x: f32, y: f32, px: f32) -> vec4<f32> {
    let turns = floor(y / s.film.y);
    let m = Spot(s.base + i32(turns), y / s.film.y - turns, x);
    let hd = hole(m);
    let ed = min(x, s.film.x - x);
    let cover = clamp(ed / px + 0.5, 0.0, 1.0) * clamp(hd / px + 0.5, 0.0, 1.0);
    if (cover <= 0.0) {
        return vec4<f32>(0.0);
    }
    let negative = s.kind.y == 2;
    let rebate = select(vec3<f32>(0.030, 0.026, 0.025), vec3<f32>(0.93, 0.50, 0.235), negative);
    var c = frame(m, px, rebate, rebate);
    if (s.kind.z != 0) {
        c = sound(m, px, rebate, c);
    }
    if (s.count.x != 0) {
        c = printed(m, px, c);
    }
    let un = s.hole.y;
    if (!negative) {
        c += vec3<f32>(1.0, 0.42, 0.16) * exp(-max(hd, 0.0) / (un * 0.16)) * 0.10 * s.look.z * s.look.z;
    }
    let rim = max(hd, 0.0) / (un * 0.045 + px * 0.4);
    let cut = max(ed, 0.0) / (un * 0.05 + px * 0.4);
    c += select(vec3<f32>(0.20, 0.19, 0.18), vec3<f32>(0.05), negative) * exp(-rim * rim);
    c += vec3<f32>(0.14) * exp(-cut * cut);
    let wear = s.look.y;
    if (wear > 0.0) {
        let size = 34.975 / s.film.x;
        c = scratched(m, px, size, wear, c);
        c = dusty(m, px, size, wear, c);
        let stain = grain(m, vec2<f32>(0.35, 0.10) * size, 61u, px);
        c *= 1.0 - 0.16 * wear * smoothstep(0.55, 0.8, stain);
    }
    return vec4<f32>(light(c) * cover, cover);
}

fn jitter(p: vec2<f32>) -> f32 {
    return fract(52.982919 * fract(dot(p, vec2<f32>(0.06711056, 0.00583715))));
}

@compute @workgroup_size(8, 8)
fn film_strip(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = vec2<f32>(id.xy) + 0.5;
    if (any(p > s.size)) {
        return;
    }
    let across = s.kind.x != 0;
    let long = select(s.size.y, s.size.x, across);
    let l = select(p.y, p.x, across) / long;
    let off = select(p.x - s.size.x * 0.5, p.y - s.size.y * 0.5, across) / long * s.view;
    let t = clamp(l, 0.0, 1.0) * 255.0;
    let i = min(i32(t), 254);
    let near = s.bend[i];
    let next = s.bend[i + 1];
    let b = mix(near, next, t - f32(i));
    let px = s.view / (long * b.y);
    let x = off / b.y + s.film.x * 0.5;
    var out = vec4<f32>(0.0);
    if (x > -px && x < s.film.x + px) {
        let deep = max((next.x - near.x) * 255.0 / long, px);
        let moved = abs(s.close - s.open) * (1.0 + FADE);
        let wanted = ceil((moved + deep) / px);
        let taps = clamp(wanted, STILL_TAPS, MOST_TAPS);
        let shake = select(0.5, jitter(p), wanted > MOST_TAPS);
        let ramp = FADE / (1.0 + FADE);
        var sum = 0.0;
        for (var k = 0.0; k < taps; k += 1.0) {
            let at = (k + shake) / taps;
            let share = smoothstep(0.0, ramp, 0.5 - abs(at - 0.5));
            let y = b.x + s.run + (s.open + s.close) * 0.5 + (at - 0.5) * (moved + deep);
            out += film(x, y, px) * share;
            sum += share;
        }
        out /= sum;
        if (out.a > 0.0) {
            let y = b.x + s.run;
            let turns = floor(y / s.film.y);
            let m = Spot(s.base + i32(turns), y / s.film.y - turns, x);
            let wide = s.film.x;
            let cup = (x / wide - 0.5) * 0.55;
            let warp = grain(m, vec2<f32>(1.3, 1.6) / wide, 70u, px);
            let lean = b.z + (warp - 0.5) * 0.16;
            var c = shown(out.rgb / out.a);
            c *= 1.0 - 0.38 * clamp(b.z * 1.1, 0.0, 1.0) - 0.10 * abs(cup);
            let g = vec2<f32>((lean + 0.36) / 0.105, (cup - 0.05) / 0.34);
            let h = (lean - 0.52) / 0.22;
            c += vec3<f32>(1.0, 0.97, 0.92) * exp(-dot(g, g)) * 0.34;
            c += vec3<f32>(0.62, 0.72, 0.85) * exp(-h * h) * 0.07;
            c += vec3<f32>(0.020) * (1.0 - abs(cup) * 2.0);
            out = vec4<f32>(light(c) * out.a, out.a);
        }
    }
    textureStore(dst, vec2<i32>(id.xy), out);
}

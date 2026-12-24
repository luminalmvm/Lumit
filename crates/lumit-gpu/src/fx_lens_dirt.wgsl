struct P {
    w: u32,
    h: u32,
    qw: u32,
    qh: u32,
    seed: u32,
    blades: u32,
    no_cycle: i32,
    alone: u32,
    k: f32,
    scale: f32,
    rd: f32,
    rotation: f32,
    roundness: f32,
    dust: f32,
    smudges: f32,
    haze: f32,
    scratches: f32,
    droplets: f32,
    refraction: f32,
    intensity: f32,
    threshold: f32,
    sigma: f32,
    mix_amt: f32,
    ambient: f32,
    grit: f32,
    hairs: f32,
    curvature: f32,
    variation: f32,
    tint: vec4<f32>,
    tint_2: vec4<f32>,
    gradient: u32,
    pattern: u32,
    listed: u32,
    soft_pattern: u32,
    norm: vec4<f32>,
    corner: vec4<f32>,
}

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> p: P;
@group(0) @binding(2) var bright_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var light: texture_2d<f32>;
@group(0) @binding(4) var light_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(5) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var pattern_tex: texture_2d<f32>;
@group(0) @binding(7) var wide_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var mid_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(9) var tight_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(10) var wide: texture_2d<f32>;
@group(0) @binding(11) var mid: texture_2d<f32>;
@group(0) @binding(12) var tight: texture_2d<f32>;
@group(0) @binding(13) var film_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(14) var film: texture_2d<f32>;
@group(0) @binding(15) var smooth_at: sampler;

const TAU: f32 = 6.2831853;
const PI: f32 = 3.14159265;
const DUST_CELL: f32 = 24.0;
const GRIT_CELL: f32 = 5.0;
const HAIR_CELL: f32 = 260.0;
const HAIR_STEPS: i32 = 18;
const SCRATCH_CELL: f32 = 120.0;
const FULL_DEFOCUS: f32 = 40.0;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

var<workgroup> parts: array<vec3<f32>, 256>;

@compute @workgroup_size(8, 8)
fn ld_bright(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let last = vec2<u32>(p.w - 1u, p.h - 1u);
    for (var quarter = 0u; quarter < 4u; quarter++) {
        let from_px = vec2<u32>(quarter & 1u, quarter >> 1u) * 32u + lid.xy * 4u;
        var sum = vec3<f32>(0.0);
        for (var i = 0u; i < 16u; i++) {
            let at = wid.xy * 64u + from_px + vec2<u32>(i & 3u, i >> 2u);
            let c = textureLoad(src, vec2<i32>(min(at, last)), 0).rgb;
            let l = luma(c);
            if (l > p.threshold) {
                sum += c * ((l - p.threshold) / l);
            }
        }
        let texel = from_px / 8u;
        let part = (lid.x & 1u) + (lid.y & 1u) * 2u;
        parts[(texel.y * 8u + texel.x) * 4u + part] = sum;
    }
    workgroupBarrier();
    let size = textureDimensions(bright_out);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let sum = parts[li * 4u] + parts[li * 4u + 1u] + parts[li * 4u + 2u] + parts[li * 4u + 3u];
    textureStore(bright_out, vec2<i32>(gid.xy), vec4<f32>(sum / 64.0, 1.0));
}

const SPREADS: vec3<f32> = vec3<f32>(1.0, 0.2857143, 0.0833333);

fn spread_weight(i: i32) -> vec3<f32> {
    let sigma = max(p.sigma * SPREADS, vec3<f32>(0.5));
    let reach = floor(sigma * 4.0) + 1.0;
    let x = f32(i);
    let e = max(1.0 - (x / reach) * (x / reach), vec3<f32>(0.0));
    let t = x / sigma;
    return exp(-0.5 * t * t) * e * e * p.norm.xyz;
}

fn spread_reach(which: f32) -> i32 {
    return i32(floor(max(p.sigma * which, 0.5) * 4.0));
}

@compute @workgroup_size(8, 8)
fn ld_spread_h(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(light));
    let xy = vec2<i32>(gid.xy);
    if (any(xy >= size)) {
        return;
    }
    let reach = spread_reach(1.0);
    var a = vec3<f32>(0.0);
    var b = vec3<f32>(0.0);
    var c = vec3<f32>(0.0);
    for (var x = max(xy.x - reach, 0); x <= min(xy.x + reach, size.x - 1); x++) {
        let v = textureLoad(light, vec2<i32>(x, xy.y), 0).rgb;
        let w = spread_weight(x - xy.x);
        a += v * w.x;
        b += v * w.y;
        c += v * w.z;
    }
    textureStore(wide_out, xy, vec4<f32>(a, 1.0));
    textureStore(mid_out, xy, vec4<f32>(b, 1.0));
    textureStore(tight_out, xy, vec4<f32>(c, 1.0));
}

@compute @workgroup_size(8, 8)
fn ld_spread_v(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = vec2<i32>(textureDimensions(wide));
    let xy = vec2<i32>(gid.xy);
    if (any(xy >= size)) {
        return;
    }
    let reach = spread_reach(1.0);
    let reach_mid = spread_reach(SPREADS.y);
    let reach_tight = spread_reach(SPREADS.z);
    var sum = vec3<f32>(0.0);
    for (var y = max(xy.y - reach, 0); y <= min(xy.y + reach, size.y - 1); y++) {
        let away = abs(y - xy.y);
        let w = spread_weight(y - xy.y);
        let at = vec2<i32>(xy.x, y);
        sum += textureLoad(wide, at, 0).rgb * (w.x * 0.35);
        if (away <= reach_mid) {
            sum += textureLoad(mid, at, 0).rgb * (w.y * 0.4);
        }
        if (away <= reach_tight) {
            sum += textureLoad(tight, at, 0).rgb * (w.z * 0.25);
        }
    }
    textureStore(light_out, xy, vec4<f32>(sum, 1.0));
}

fn reached(l: vec3<f32>) -> vec3<f32> {
    let raw = 22.0 * pow(max(l, vec3<f32>(0.0)), vec3<f32>(0.9));
    return 3.5 * (vec3<f32>(1.0) - exp(-raw / 3.5)) + vec3<f32>(p.ambient);
}

fn h01(c: vec2<i32>, channel: u32, i: i32) -> f32 {
    return nc_hash01(p.seed, channel, c.x, c.y, i);
}

fn field(channel: u32, at: vec2<f32>) -> f32 {
    return nc_perlin3(p.seed, channel, at.x, at.y, 0.0, p.no_cycle);
}

fn tinted(d: vec4<f32>) -> vec3<f32> {
    var col = p.tint.rgb;
    if (p.gradient == 1u) {
        col = mix(p.tint.rgb, p.tint_2.rgb, d.x);
    }
    if (p.variation <= 0.0) {
        return col;
    }
    let amount = p.variation * d.z;
    let turn = (d.y - 0.5) * 2.0 * amount * PI;
    let g = vec3<f32>(0.57735027);
    let ct = cos(turn);
    col = col * ct + cross(g, col) * sin(turn) + g * dot(g, col) * (1.0 - ct);
    let hue = cos(TAU * (d.y + vec3<f32>(0.0, 0.33333333, 0.66666667)));
    col += hue * luma(col) * amount * 0.6;
    return max(col, vec3<f32>(0.0)) * (1.0 + (d.w - 0.5) * p.variation);
}

fn speck_colour(c: vec2<i32>, channel: u32, i: i32) -> vec3<f32> {
    if (p.variation <= 0.0 && p.gradient == 0u) {
        return p.tint.rgb;
    }
    return tinted(vec4<f32>(
        h01(c, channel, i),
        h01(c, channel + 1u, i),
        h01(c, channel + 2u, i),
        h01(c, channel + 3u, i),
    ));
}

fn colour_at(q: vec2<f32>, channel: u32) -> vec3<f32> {
    if (p.variation <= 0.0 && p.gradient == 0u) {
        return p.tint.rgb;
    }
    let f = q / 300.0;
    let draw = vec4<f32>(
        field(channel, f),
        field(channel + 1u, f),
        field(channel + 2u, f),
        field(channel + 3u, f),
    );
    return tinted(clamp(vec4<f32>(0.5) + 0.6 * draw, vec4<f32>(0.0), vec4<f32>(1.0)));
}

fn glass_stretch(r: f32) -> f32 {
    let c = abs(p.curvature);
    let x = min(c, 0.999) * r;
    if (x < 1e-4) {
        return 1.0;
    }
    let s = asin(x) / x * (1.0 + max(c - 1.0, 0.0) * 1.5 * r * r);
    return select(1.0 / s, s, p.curvature > 0.0);
}

fn on_glass(v: vec2<f32>) -> vec2<f32> {
    return v * glass_stretch(min(length(v) / 500.0, 1.0));
}

fn off_glass(v: vec2<f32>) -> vec2<f32> {
    var u = v;
    for (var i = 0; i < 4; i++) {
        u = v / glass_stretch(min(length(u) / 500.0, 1.0));
    }
    return u;
}

fn half_frame() -> vec2<f32> {
    return vec2<f32>(f32(p.w), f32(p.h)) * 0.5;
}

fn glass_at(px: vec2<f32>) -> vec2<f32> {
    return (on_glass((px - half_frame()) / p.k) + p.corner.xy) / p.scale;
}

fn frame_of(q: vec2<f32>) -> vec2<f32> {
    return off_glass(q * p.scale - p.corner.xy);
}

fn light_at(px: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(light)) * 8.0;
    return textureSampleLevel(light, smooth_at, px / size, 0.0).rgb;
}

fn iris_bound(d: vec2<f32>) -> f32 {
    if (p.roundness >= 1.0) {
        return 1.0;
    }
    let sector = TAU / f32(max(p.blades, 3u));
    var a = (atan2(d.y, d.x) - p.rotation) % sector;
    if (a < 0.0) {
        a += sector;
    }
    let poly = cos(sector * 0.5) / cos(a - sector * 0.5);
    return poly + (1.0 - poly) * p.roundness;
}

struct Speck {
    at: vec2<f32>,
    rr: f32,
    soft: f32,
    eye: vec2<f32>,
    rim: f32,
    split: f32,
    colour: vec3<f32>,
}

fn pixel_units() -> f32 {
    return 1.0 / (p.k * p.scale);
}

fn speck_there(c: vec2<i32>, i: i32) -> bool {
    let thin = min(1.0, (FULL_DEFOCUS / max(p.rd, 1.0)) * (FULL_DEFOCUS / max(p.rd, 1.0)));
    let draw = h01(c, 1u, i);
    if (draw > p.dust * thin * 1.5) {
        return false;
    }
    let gather = clamp(0.75 + 1.5 * field(70u, (vec2<f32>(c) + 0.5) * DUST_CELL / 210.0), 0.15, 1.5);
    return draw <= p.dust * thin * gather;
}

fn speck_size(c: vec2<i32>, i: i32) -> f32 {
    let s = h01(c, 4u, i);
    return 0.25 + 3.2 * s * s * s * s;
}

fn speck_place(c: vec2<i32>, i: i32) -> vec3<f32> {
    let at = (vec2<f32>(c) + vec2<f32>(h01(c, 2u, i), h01(c, 3u, i))) * DUST_CELL;
    let glass = h01(c, 8u, i);
    let a = h01(c, 6u, i);
    var far = 1.08 + 0.27 * a;
    if (glass < 0.22) {
        far = 0.03 + 0.1 * a;
    } else if (glass < 0.5) {
        far = 0.22 + 0.36 * a;
    } else if (glass < 0.93) {
        far = 0.66 + 0.34 * a;
    }
    return vec3<f32>(at, length(vec2<f32>(speck_size(c, i), p.rd * far)));
}

fn speck(c: vec2<i32>, i: i32) -> Speck {
    let place = speck_place(c, i);
    let size = speck_size(c, i);
    let there = frame_of(place.xy);
    let out = length(there);
    let lean = clamp(out / 500.0, 0.0, 1.0);
    var s: Speck;
    s.at = place.xy;
    s.rr = place.z;
    s.soft = clamp(size * 0.7, 0.75 * pixel_units(), max(place.z * 0.6, 0.75 * pixel_units()));
    s.eye = there / max(out, 1e-3) * (0.75 * lean * lean * min(p.rd / 4.0, 1.0));
    s.rim = 0.25 + 0.75 * h01(c, 9u, i);
    s.split = 0.018 * min(p.rd / 4.0, 1.0);
    let caught = h01(c, 5u, i);
    let gain = clamp(3.0 * size / place.z, 0.1, 1.6) * (0.07 + 0.93 * caught * caught * caught);
    s.colour = speck_colour(c, 80u, i) * gain * reached(light_at(there * p.k + half_frame()));
    return s;
}

fn disc(t: vec3<f32>, eye: f32, s: Speck) -> vec3<f32> {
    let edge = clamp((vec3<f32>(1.0) - t) * s.rr / s.soft, vec3<f32>(0.0), vec3<f32>(1.0));
    let cut = clamp((1.0 - eye) * s.rr / s.soft, 0.0, 1.0);
    let ring = smoothstep(vec3<f32>(0.72), vec3<f32>(0.97), t);
    return edge * edge * (3.0 - 2.0 * edge) * cut * (vec3<f32>(1.0 - 0.35 * s.rim) + 0.6 * s.rim * ring);
}

fn draw_speck(q: vec2<f32>, s: Speck) -> vec3<f32> {
    let d = q - s.at;
    let l2 = dot(d, d);
    if (l2 >= s.rr * s.rr) {
        return vec3<f32>(0.0);
    }
    let bound = iris_bound(d) * s.rr;
    let t = sqrt(l2) / bound;
    let eye = length(d / s.rr + s.eye);
    return disc(t * vec3<f32>(1.0 + s.split, 1.0, 1.0 - s.split), eye, s) * s.colour;
}

struct Grain {
    at: vec2<f32>,
    r: f32,
    colour: vec3<f32>,
}

fn grain(c: vec2<i32>) -> Grain {
    var g: Grain;
    let draw = h01(c, 50u, 0);
    if (draw > p.grit * 0.9) {
        return g;
    }
    let at = (vec2<f32>(c) + vec2<f32>(h01(c, 51u, 0), h01(c, 52u, 0))) * GRIT_CELL;
    if (draw > p.grit * clamp(0.3 + 1.6 * field(55u, at / 160.0), 0.02, 0.9)) {
        return g;
    }
    let s = h01(c, 53u, 0);
    let b = h01(c, 54u, 0);
    g.at = at;
    g.r = 0.1 + 0.55 * s * s * s;
    g.colour = speck_colour(c, 84u, 0) * (0.1 + 1.1 * b * b * b);
    return g;
}

fn grain_soft() -> f32 {
    return max(0.14, 0.6 * pixel_units());
}

fn draw_grain(q: vec2<f32>, g: Grain) -> vec3<f32> {
    let soft = grain_soft();
    return g.colour * clamp((g.r + soft - length(q - g.at)) / soft, 0.0, 1.0);
}

fn hair_there(c: vec2<i32>) -> bool {
    return h01(c, 60u, 0) <= p.hairs;
}

fn hair_start(c: vec2<i32>) -> vec2<f32> {
    return (vec2<f32>(c) + vec2<f32>(h01(c, 61u, 0), h01(c, 62u, 0))) * HAIR_CELL;
}

fn hair_step(c: vec2<i32>, s: i32, turn: f32) -> f32 {
    return turn + (h01(c, 64u, 0) - 0.5) * 0.5 + (h01(c, 65u, s) - 0.5) * 0.8;
}

fn hair_width(c: vec2<i32>) -> f32 {
    return length(vec3<f32>(0.55, 0.7 * pixel_units(), p.rd * (0.03 + 0.2 * h01(c, 66u, 0))));
}

fn hair_gain(c: vec2<i32>) -> vec3<f32> {
    return speck_colour(c, 88u, 0) * clamp(1.1 / hair_width(c), 0.0, 1.0);
}

fn to_segment(q: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let t = clamp(dot(q - a, ab) / max(dot(ab, ab), 1e-6), 0.0, 1.0);
    return length(q - a - ab * t);
}

fn fibre(best: f32, width: f32) -> f32 {
    let t = best / width;
    return exp(-t * t);
}

struct Scratch {
    a: vec2<f32>,
    b: vec2<f32>,
    colour: vec3<f32>,
}

fn scratch_width() -> f32 {
    return max(max(0.15, 0.5 * pixel_units()), p.rd * 0.4);
}

fn scratch(c: vec2<i32>) -> Scratch {
    var s: Scratch;
    if (h01(c, 30u, 0) > p.scratches) {
        return s;
    }
    let a = (vec2<f32>(c) + vec2<f32>(h01(c, 31u, 0), h01(c, 32u, 0))) * SCRATCH_CELL;
    let turn = h01(c, 33u, 0) * TAU;
    s.a = a;
    s.b = a + vec2<f32>(cos(turn), sin(turn)) * (12.0 + 90.0 * h01(c, 34u, 0) * h01(c, 34u, 0));
    s.colour = speck_colour(c, 92u, 0) * (0.3 + 1.2 * h01(c, 35u, 0)) * min(0.3 / scratch_width(), 1.0);
    return s;
}

fn draw_scratch(q: vec2<f32>, s: Scratch) -> vec3<f32> {
    let d = to_segment(q, s.a, s.b);
    let along = length(q - s.a) / max(length(s.b - s.a), 1e-3);
    return s.colour * fibre(d, scratch_width()) * (1.0 - 0.7 * clamp(along, 0.0, 1.0));
}

fn scratches_show() -> bool {
    return p.scratches > 0.0 && scratch_width() < 14.0;
}

fn waves(channel: u32, at: vec2<f32>, stretch: vec2<f32>, longest: f32, octaves: u32) -> f32 {
    var n = 0.0;
    var amp = 0.62;
    var wave = longest;
    for (var o = 0u; o < octaves; o++) {
        if (wave < max(p.rd * 0.8, 4.0 * pixel_units())) {
            break;
        }
        n += amp * field(channel + o, at / (wave * stretch));
        amp *= 0.6;
        wave *= 0.5;
    }
    return n;
}

fn smears(q: vec2<f32>) -> f32 {
    let cell = 190.0;
    let base = vec2<i32>(floor(q / cell));
    var sum = 0.0;
    for (var i = 0; i < 9; i++) {
        let c = base + vec2<i32>(i % 3 - 1, i / 3 - 1);
        if (h01(c, 10u, 0) > p.smudges * 0.85) {
            continue;
        }
        let at = (vec2<f32>(c) + vec2<f32>(h01(c, 11u, 0), h01(c, 12u, 0))) * cell;
        let long = 38.0 + 85.0 * h01(c, 14u, 0);
        let across = 13.0 + 24.0 * h01(c, 15u, 0);
        let d = q - at;
        if (dot(d, d) > long * long * 1.7) {
            continue;
        }
        let turn = h01(c, 13u, 0) * TAU;
        let bow = (h01(c, 18u, 0) - 0.5) * 0.012;
        let u = dot(d, vec2<f32>(cos(turn), sin(turn)));
        let v = dot(d, vec2<f32>(-sin(turn), cos(turn))) + bow * u * u;
        let edge = 0.35 * field(19u, q / 34.0);
        let e = 1.0 - (u * u) / (long * long) - (v * v) / (across * across) + edge;
        if (e <= 0.0) {
            continue;
        }
        let drag = waves(23u, vec2<f32>(u, v) + at, vec2<f32>(7.0, 1.0), 15.0, 3u);
        let fade = 0.45 + 0.55 * smoothstep(-long, long, u);
        sum += smoothstep(0.0, 1.15, e) * clamp(0.62 + 1.3 * drag, 0.0, 1.3) * fade
            * (0.35 + 0.65 * h01(c, 17u, 0));
    }
    return p.smudges * (1.0 - exp(-1.4 * sum));
}

fn wiped(q: vec2<f32>) -> f32 {
    let hub = vec2<f32>(h01(vec2<i32>(0), 26u, 0) * 900.0 - 20.0, 760.0 + 500.0 * h01(vec2<i32>(0), 27u, 0));
    let d = q - hub;
    let arc = vec2<f32>(length(d), atan2(d.x, -d.y) * 600.0);
    let n = waves(28u, arc, vec2<f32>(1.0, 9.0), 34.0, 3u);
    let where_ = clamp(0.5 + 1.2 * field(32u, q / 330.0), 0.0, 1.0);
    return p.smudges * clamp(0.22 + 0.7 * n, 0.0, 1.0) * where_ * 0.22;
}

fn ridges(q: vec2<f32>) -> f32 {
    let period = 2.5;
    if (p.rd >= period || pixel_units() > 0.8) {
        return 1.0;
    }
    let c = (floor(q / 160.0) + vec2<f32>(0.5)) * 160.0;
    let ring = length(q - c) + 3.0 * field(16u, q / 30.0);
    return 1.0 + (0.8 * sin(ring * TAU / period)) * (1.0 - p.rd / period);
}

fn haze(q: vec2<f32>, tint: vec3<f32>) -> vec3<f32> {
    if (p.haze <= 0.0) {
        return vec3<f32>(0.0);
    }
    let n = field(20u, q / 500.0) + 0.5 * field(21u, q / 250.0);
    let coat = 0.5 + 0.5 * field(22u, q / 700.0);
    let colour = mix(vec3<f32>(1.0), vec3<f32>(0.78, 0.8, 1.18), coat);
    return p.haze * 0.55 * clamp(0.5 + 0.5 * n, 0.0, 1.0) * colour * tint;
}

fn picture(frame_q: vec2<f32>) -> vec3<f32> {
    let dims = vec2<f32>(textureDimensions(pattern_tex));
    let frame = vec2<f32>(f32(p.w), f32(p.h));
    let at = frame * 0.5 + on_glass(frame_q) / p.scale * p.k;
    let reach = p.rd * p.k;
    var sum = vec3<f32>(0.0);
    var n = 0.0;
    let taps = clamp(i32(ceil(reach * reach * 2.0)), 8, 64);
    for (var i = 0; i < taps; i++) {
        let r = sqrt((f32(i) + 0.5) / f32(taps));
        let a = f32(i) * 2.39996323;
        let d = vec2<f32>(cos(a), sin(a)) * r;
        if (r > iris_bound(d)) {
            continue;
        }
        n += 1.0;
        let uv = (at + d * reach) / frame;
        if (any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0))) {
            continue;
        }
        sum += textureLoad(pattern_tex, vec2<i32>(uv * dims), 0).rgb;
    }
    return max(sum, vec3<f32>(0.0)) / max(n, 1.0) * p.tint.rgb;
}

@compute @workgroup_size(8, 8)
fn ld_film(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= p.qw || gid.y >= p.qh) {
        return;
    }
    let px = (vec2<f32>(gid.xy) + 0.5) * 4.0;
    var out = vec4<f32>(0.0);
    if (p.pattern == 1u) {
        if (p.soft_pattern == 1u) {
            out = vec4<f32>(picture((px - half_frame()) / p.k), 0.0);
        }
    } else {
        let q = glass_at(px);
        let tint = colour_at(q, 96u);
        out = vec4<f32>(haze(q, tint), 0.0);
        if (p.smudges > 0.0) {
            out = vec4<f32>(out.rgb + tint * wiped(q), smears(q));
        }
    }
    textureStore(film_out, vec2<i32>(gid.xy), out);
}

fn droplet(q: vec2<f32>) -> vec3<f32> {
    if (p.droplets <= 0.0) {
        return vec3<f32>(0.0);
    }
    let cell = 40.0;
    let base = vec2<i32>(floor(q / cell));
    var best = vec3<f32>(0.0);
    for (var cy = -1; cy <= 1; cy++) {
        for (var cx = -1; cx <= 1; cx++) {
            let c = base + vec2<i32>(cx, cy);
            if (h01(c, 40u, 0) > p.droplets) {
                continue;
            }
            let at = (vec2<f32>(c) + vec2<f32>(h01(c, 41u, 0), h01(c, 42u, 0))) * cell;
            let r = 3.0 + 11.0 * h01(c, 43u, 0);
            let d = (q - at) / r;
            let l = length(d);
            let soft = max(p.rd * 0.5 / r, 0.05);
            let cover = clamp((1.0 - l) / soft, 0.0, 1.0);
            if (cover > best.z) {
                best = vec3<f32>(d, cover);
            }
        }
    }
    return best;
}

fn bilinear_src(at: vec2<f32>) -> vec4<f32> {
    let q = at - 0.5;
    let f = fract(q);
    let i = vec2<i32>(floor(q));
    let last = vec2<i32>(i32(p.w) - 1, i32(p.h) - 1);
    let a = textureLoad(src, clamp(i, vec2<i32>(0), last), 0);
    let b = textureLoad(src, clamp(i + vec2<i32>(1, 0), vec2<i32>(0), last), 0);
    let c = textureLoad(src, clamp(i + vec2<i32>(0, 1), vec2<i32>(0), last), 0);
    let d = textureLoad(src, clamp(i + vec2<i32>(1, 1), vec2<i32>(0), last), 0);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

const SIDE: u32 = 16u;
const LANES: u32 = 256u;
const SPECKS: u32 = 128u;
const WORDS: u32 = 192u;
const LIST_DUST: u32 = 1u;
const LIST_REST: u32 = 2u;
const GRAINS: u32 = 128u;
const HAIRS: u32 = 4u;
const SCRATCHES: u32 = 32u;

var<workgroup> marks: array<atomic<u32>, WORDS>;
var<workgroup> specks: array<Speck, SPECKS>;
var<workgroup> speck_n: atomic<u32>;
var<workgroup> grains: array<Grain, GRAINS>;
var<workgroup> grain_marks: array<atomic<u32>, 4>;
var<workgroup> hair_at: array<array<vec2<f32>, 19>, HAIRS>;
var<workgroup> hair_marks: array<u32, HAIRS>;
var<workgroup> hair_look: array<vec4<f32>, HAIRS>;
var<workgroup> marked: array<Scratch, SCRATCHES>;
var<workgroup> scratch_marks: atomic<u32>;
var<workgroup> corners: array<vec2<f32>, 4>;

struct Cells {
    first: vec2<i32>,
    size: vec2<i32>,
}

fn cells(lo: vec2<f32>, hi: vec2<f32>, reach: f32, cell: f32) -> Cells {
    let a = vec2<i32>(floor((lo - reach) / cell));
    let b = vec2<i32>(floor((hi + reach) / cell));
    return Cells(a, b - a + vec2<i32>(1));
}

fn speck_cells(lo: vec2<f32>, hi: vec2<f32>) -> Cells {
    return cells(lo, hi, p.rd * 1.35 + 3.5, DUST_CELL);
}

fn grain_cells(lo: vec2<f32>, hi: vec2<f32>) -> Cells {
    return cells(lo, hi, 0.65 + grain_soft(), GRIT_CELL);
}

fn hair_cells(lo: vec2<f32>, hi: vec2<f32>) -> Cells {
    return cells(lo, hi, 0.5 * HAIR_CELL - 40.0, HAIR_CELL);
}

fn scratch_cells(lo: vec2<f32>, hi: vec2<f32>) -> Cells {
    return cells(lo, hi, 102.0 + scratch_width() * 2.6, SCRATCH_CELL);
}

fn fits(g: Cells, most: u32) -> bool {
    return u32(g.size.x * g.size.y) <= most;
}

fn lists_for(lo: vec2<f32>, hi: vec2<f32>) -> u32 {
    var listed = p.listed;
    if (!fits(speck_cells(lo, hi), WORDS * 8u)) {
        listed &= ~LIST_DUST;
    }
    if ((p.grit > 0.0 && !fits(grain_cells(lo, hi), GRAINS))
        || (p.hairs > 0.0 && !fits(hair_cells(lo, hi), HAIRS))
        || (scratches_show() && !fits(scratch_cells(lo, hi), SCRATCHES))) {
        listed &= ~LIST_REST;
    }
    return listed;
}

fn outside(at: vec2<f32>, lo: vec2<f32>, hi: vec2<f32>) -> f32 {
    return length(at - clamp(at, lo, hi));
}

fn clear(li: u32) {
    if (li < WORDS) {
        atomicStore(&marks[li], 0u);
    }
    if (li < 4u) {
        hair_marks[li] = 0u;
        atomicStore(&grain_marks[li], 0u);
    }
    if (li == 0u) {
        atomicStore(&scratch_marks, 0u);
        atomicStore(&speck_n, 0u);
    }
}

fn collect(li: u32, lo: vec2<f32>, hi: vec2<f32>, listed: u32) {
    if (p.dust > 0.0 && (listed & LIST_DUST) != 0u) {
        let g = speck_cells(lo, hi);
        let total = u32(g.size.x * g.size.y) * 4u;
        for (var n = li; n < total; n += LANES) {
            let at = i32(n >> 2u);
            let c = g.first + vec2<i32>(at % g.size.x, at / g.size.x);
            let i = i32(n & 3u);
            if (speck_there(c, i)) {
                let s = speck_place(c, i);
                if (outside(s.xy, lo, hi) < s.z) {
                    atomicOr(&marks[n >> 5u], 1u << (n & 31u));
                }
            }
        }
    }
    if ((listed & LIST_REST) == 0u) {
        return;
    }
    if (p.grit > 0.0) {
        let g = grain_cells(lo, hi);
        if (li < u32(g.size.x * g.size.y)) {
            let s = grain(g.first + vec2<i32>(i32(li) % g.size.x, i32(li) / g.size.x));
            if (s.r > 0.0 && outside(s.at, lo, hi) < s.r + grain_soft()) {
                grains[li] = s;
                atomicOr(&grain_marks[li >> 5u], 1u << (li & 31u));
            }
        }
    }
    if (p.hairs > 0.0 && li < HAIRS) {
        let g = hair_cells(lo, hi);
        if (li < u32(g.size.x * g.size.y)) {
            let c = g.first + vec2<i32>(i32(li) % g.size.x, i32(li) / g.size.x);
            let width = hair_width(c);
            var a = hair_start(c);
            if (hair_there(c) && outside(a, lo, hi) < f32(HAIR_STEPS) * 3.0 + 1.5 + width * 2.6) {
                var turn = h01(c, 63u, 0) * TAU;
                var bits = 0u;
                hair_at[li][0] = a;
                for (var s = 0; s < HAIR_STEPS; s++) {
                    turn = hair_step(c, s, turn);
                    let b = a + vec2<f32>(cos(turn), sin(turn)) * 3.0;
                    hair_at[li][s + 1] = b;
                    if (outside((a + b) * 0.5, lo, hi) < 1.5 + width * 2.6) {
                        bits |= 1u << u32(s);
                    }
                    a = b;
                }
                hair_marks[li] = bits;
                hair_look[li] = vec4<f32>(hair_gain(c), width);
            }
        }
    }
    if (scratches_show() && li < SCRATCHES) {
        let reach = scratch_width() * 2.6;
        let g = scratch_cells(lo, hi);
        if (li < u32(g.size.x * g.size.y)) {
            let s = scratch(g.first + vec2<i32>(i32(li) % g.size.x, i32(li) / g.size.x));
            let half = length(hi - lo) * 0.5;
            if (s.colour.g > 0.0 && to_segment((lo + hi) * 0.5, s.a, s.b) < half + reach) {
                marked[li] = s;
                atomicOr(&scratch_marks, 1u << li);
            }
        }
    }
}

fn place_specks(li: u32, lo: vec2<f32>, hi: vec2<f32>) {
    let g = speck_cells(lo, hi);
    let words = (u32(g.size.x * g.size.y) * 4u + 31u) / 32u;
    var before = 0u;
    for (var w = 0u; w < words; w++) {
        var bits = atomicLoad(&marks[w]);
        let n = countOneBits(bits);
        for (var slot = li + (((before + LANES - 1u - li) / LANES) * LANES); slot < min(before + n, SPECKS); slot += LANES) {
            var left = bits;
            for (var skip = before; skip < slot; skip++) {
                left &= left - 1u;
            }
            let id = w * 32u + firstTrailingBit(left);
            let at = i32(id >> 2u);
            specks[slot] = speck(g.first + vec2<i32>(at % g.size.x, at / g.size.x), i32(id & 3u));
        }
        before += n;
    }
    if (li == 0u) {
        atomicStore(&speck_n, before);
    }
}

fn listed_rest(q: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        for (var bits = atomicLoad(&grain_marks[i]); bits != 0u; bits &= bits - 1u) {
            sum += draw_grain(q, grains[i * 32u + firstTrailingBit(bits)]);
        }
    }
    for (var i = 0u; i < 4u; i++) {
        var best = 1e9;
        for (var bits = hair_marks[i]; bits != 0u; bits &= bits - 1u) {
            let s = firstTrailingBit(bits);
            best = min(best, to_segment(q, hair_at[i][s], hair_at[i][s + 1u]));
        }
        if (best < 1e8) {
            sum += hair_look[i].rgb * fibre(best, hair_look[i].w);
        }
    }
    for (var bits = atomicLoad(&scratch_marks); bits != 0u; bits &= bits - 1u) {
        sum += draw_scratch(q, marked[firstTrailingBit(bits)]);
    }
    return sum;
}

fn listed_dust(q: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let n = atomicLoad(&speck_n);
    for (var i = 0u; i < n; i++) {
        sum += draw_speck(q, specks[i]);
    }
    return sum;
}

fn near_cell(q: vec2<f32>, cell: f32, i: i32) -> vec2<i32> {
    return vec2<i32>(floor(q / cell)) + vec2<i32>(i % 3 - 1, i / 3 - 1);
}

fn searched_rest(q: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < 9; i++) {
        if (p.grit > 0.0) {
            let g = grain(near_cell(q, GRIT_CELL, i));
            if (g.r > 0.0) {
                sum += draw_grain(q, g);
            }
        }
        if (scratches_show()) {
            let s = scratch(near_cell(q, SCRATCH_CELL, i));
            if (s.colour.g > 0.0) {
                sum += draw_scratch(q, s);
            }
        }
        let c = near_cell(q, HAIR_CELL, i);
        if (p.hairs > 0.0 && hair_there(c)) {
            var a = hair_start(c);
            var turn = h01(c, 63u, 0) * TAU;
            var best = 1e9;
            for (var s = 0; s < HAIR_STEPS; s++) {
                turn = hair_step(c, s, turn);
                let b = a + vec2<f32>(cos(turn), sin(turn)) * 3.0;
                best = min(best, to_segment(q, a, b));
                a = b;
            }
            sum += hair_gain(c) * fibre(best, hair_width(c));
        }
    }
    return sum;
}

fn searched_dust(q: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    if (p.dust > 0.0) {
        let g = speck_cells(q, q);
        for (var n = 0; n < g.size.x * g.size.y * 4; n++) {
            let c = g.first + vec2<i32>((n >> 2u) % g.size.x, (n >> 2u) / g.size.x);
            if (speck_there(c, n & 3)) {
                let s = speck_place(c, n & 3);
                if (distance(q, s.xy) < s.z) {
                    sum += draw_speck(q, speck(c, n & 3));
                }
            }
        }
    }
    return sum;
}

@compute @workgroup_size(16, 16)
fn ld_dirt(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    if (wid.x * SIDE >= p.w || wid.y * SIDE >= p.h) {
        return;
    }
    let painted = p.pattern == 1u;
    var listed = 0u;
    if (p.listed != 0u && !painted) {
        if (li < 4u) {
            corners[li] = glass_at(vec2<f32>((wid.xy + vec2<u32>(li & 1u, li >> 1u)) * SIDE));
        }
        workgroupBarrier();
        let a = corners[0];
        let b = corners[1];
        let c = corners[2];
        let d = corners[3];
        let pad = 0.25 * pixel_units();
        let lo = min(min(a, b), min(c, d)) - pad;
        let hi = max(max(a, b), max(c, d)) + pad;
        listed = lists_for(lo, hi);
        clear(li);
        workgroupBarrier();
        collect(li, lo, hi, listed);
        workgroupBarrier();
        if (p.dust > 0.0 && (listed & LIST_DUST) != 0u) {
            place_specks(li, lo, hi);
        }
    }
    workgroupBarrier();
    if (gid.x >= p.w || gid.y >= p.h) {
        return;
    }
    let xy = vec2<i32>(gid.xy);
    let px = vec2<f32>(xy) + 0.5;
    let frame_q = (px - half_frame()) / p.k;
    let q = glass_at(px);
    let o = textureLoad(src, xy, 0);

    let drop = droplet(q);
    var base = o;
    if (drop.z > 0.0) {
        let bent = bilinear_src(px - drop.xy * p.refraction * 14.0 * p.k * p.scale);
        base = mix(o, bent, drop.z * min(p.refraction * 2.0, 1.0));
    }
    let here = reached(light_at(px));
    let soft = textureSampleLevel(film, smooth_at, px / (vec2<f32>(textureDimensions(film)) * 4.0), 0.0);
    var lit = soft.rgb;
    if (painted) {
        if (p.soft_pattern == 0u) {
            lit = picture(frame_q);
        }
        lit *= here;
    } else {
        lit += soft.a * p.tint.rgb * ridges(q) * 0.7;
        if (drop.z > 0.0) {
            let l = clamp(length(drop.xy), 0.0, 1.0);
            lit += drop.z * l * l * l * l * 0.6 * p.tint.rgb;
        }
        if ((listed & LIST_REST) != 0u) {
            lit += listed_rest(q);
        } else {
            lit += searched_rest(q);
        }
        lit *= here;
        if ((listed & LIST_DUST) != 0u && atomicLoad(&speck_n) <= SPECKS) {
            lit += listed_dust(q);
        } else {
            lit += searched_dust(q);
        }
    }
    let add = lit * p.intensity;
    if (p.alone == 1u) {
        textureStore(dst, xy, vec4<f32>(add, 1.0));
        return;
    }
    let shown = vec4<f32>(base.rgb + add, min(base.a + luma(add), 1.0));
    textureStore(dst, xy, mix(o, shown, p.mix_amt));
}

// Wave pattern: bands or rings of a repeating wave, as Blender's Wave
// texture and Octane's Wave pattern. The profile shapes one wave (Sine,
// Saw, Triangle, Square); Distortion bends the waves with noise, which with
// a Sine profile and a few Detail octaves is marble. Phase offset slides the
// waves along and loops every 360 degrees.

struct Params {
    /// @choice("Bands", "Rings") @default("Bands") Type
    kind: u32,
    /// @choice("Sine", "Saw", "Triangle", "Square") @default("Sine") Profile
    profile: u32,
    /// @slider(2, 2000) @default(120) @unit(px) Wavelength
    wavelength: f32,
    /// @dial @default(0) @enabled_if(kind=0) Angle
    angle: f32,
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @dial @default(0) Phase offset
    phase: f32,
    /// @slider(0, 20) @default(0) Distortion
    distortion: f32,
    /// @counter(0, 8) @default(2) Detail
    detail: i32,
    /// @slider(4, 2000) @default(240) @unit(px) Detail scale
    detail_scale: f32,
    /// @bounded(0, 100) @default(50) Roughness
    roughness: f32,
    /// @seed Seed
    seed: u32,
    /// @choice("Inside layer", "Whole frame") @default("Inside layer") Paint
    paint: u32,
    /// @choice("Linear", "Smooth", "Constant") @default("Linear") Interpolation
    interpolation: u32,
    /// @choice("Linear", "Quadratic", "Easing") @default("Linear") Progression
    progression: u32,
    /// @counter(2, 5) @default(3) Stops
    stops: i32,
    /// @default(1, 1, 1, 1) Colour 1
    colour_1: vec4<f32>,
    /// @bounded(0, 100) @default(0) Position 1
    position_1: f32,
    /// @default(0.9, 0.55, 0.02, 1) Colour 2
    colour_2: vec4<f32>,
    /// @bounded(0, 100) @default(50) Position 2
    position_2: f32,
    /// @default(0.0, 0.08, 0.6, 1) Colour 3
    colour_3: vec4<f32>,
    /// @bounded(0, 100) @default(100) Position 3
    position_3: f32,
    /// @default(0.6, 0.0, 0.3, 1) Colour 4
    colour_4: vec4<f32>,
    /// @bounded(0, 100) @default(100) Position 4
    position_4: f32,
    /// @default(0, 0, 0, 1) Colour 5
    colour_5: vec4<f32>,
    /// @bounded(0, 100) @default(100) Position 5
    position_5: f32,
};

// A point in layer pixels turned by -angle about centre: the pattern turns.
fn sx_turn(px: vec2<f32>, centre: vec2<f32>, degrees: f32) -> vec2<f32> {
    let d = px - centre;
    let a = -radians(degrees);
    return vec2<f32>(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a));
}

fn sx_paint(c: vec4<f32>, uv: vec2<f32>) -> vec4<f32> {
    if (p.paint == 0u) {
        return c * lumit_load(vec2<i32>(floor(uv * lumit_size()))).a;
    }
    return c;
}

// A hash of a lattice cell and a salt, 0 to 1, seeded by Seed and the layer.
fn sx_hash(c: vec2<i32>, salt: u32) -> f32 {
    return sx_salted(sx_key(c), salt);
}

fn sx_key(c: vec2<i32>) -> u32 {
    return (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u) ^ (p.seed * 0x9e3779b9u) ^ lumit.seed;
}

fn sx_salted(key: u32, salt: u32) -> f32 {
    var h = key ^ (salt * 0xcb1ab31fu);
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    return f32(h >> 8u) / 16777216.0;
}

// Gradient noise, about -1 to 1, with its slope along x and y in yz.
fn sx_perlin(q: vec2<f32>, salt: u32) -> vec3<f32> {
    let i = floor(q);
    let f = q - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let cx = vec2<u32>(bitcast<u32>(i32(i.x)), bitcast<u32>(i32(i.x) + 1)) * 0x8da6b343u;
    let cy = vec2<u32>(bitcast<u32>(i32(i.y)), bitcast<u32>(i32(i.y) + 1)) * 0xd8163841u;
    var h = cx.xyxy ^ cy.xxyy ^ vec4<u32>((salt * 0xcb1ab31fu) ^ (p.seed * 0x9e3779b9u) ^ lumit.seed);
    h ^= h >> vec4<u32>(16u);
    h *= 0x7feb352du;
    h ^= h >> vec4<u32>(15u);
    h *= 0x846ca68bu;
    h ^= h >> vec4<u32>(16u);
    let a = 6.2831853 * (vec4<f32>(h >> vec4<u32>(8u)) / 16777216.0);
    let gx = cos(a);
    let gy = sin(a);
    let v = gx * (f.xxxx - vec4<f32>(0.0, 1.0, 0.0, 1.0)) + gy * (f.yyyy - vec4<f32>(0.0, 0.0, 1.0, 1.0));
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let n = mix(mix(v.x, v.y, u.x), mix(v.z, v.w, u.x), u.y);
    let sx = mix(mix(gx.x, gx.y, u.x), mix(gx.z, gx.w, u.x), u.y) + du.x * mix(v.y - v.x, v.w - v.z, u.y);
    let sy = mix(mix(gy.x, gy.y, u.x), mix(gy.z, gy.w, u.x), u.y) + du.y * mix(v.z - v.x, v.w - v.y, u.x);
    return vec3<f32>(n, sx, sy) * 1.4142135;
}

// Octaves of gradient noise, each twice as fine and `rough` times as strong,
// normalised to about -1 to 1. Each octave is shifted so no lattice lines meet.
fn sx_fbm(q: vec2<f32>, octaves: i32, rough: f32, salt: u32) -> vec3<f32> {
    var amp = 1.0;
    var freq = 1.0;
    var sum = vec3<f32>(0.0);
    var norm = 0.0;
    for (var o = 0; o <= clamp(octaves, 0, 8); o += 1) {
        let shift = vec2<f32>(f32(o) * 0.7548777, f32(o) * 0.5698403);
        sum += sx_perlin(q * freq + shift, salt + u32(o) * 17u) * vec3<f32>(amp, amp * freq, amp * freq);
        norm += amp;
        amp *= rough;
        freq *= 2.0;
    }
    return sum / max(norm, 1e-6);
}
// Progression bends t: Quadratic squares it, Easing eases it in and out.
fn sc_bend(t_in: f32) -> f32 {
    if (p.progression == 0u) {
        return t_in;
    }
    let t = clamp(t_in, 0.0, 1.0);
    return select(t * t * (3.0 - 2.0 * t), t * t, p.progression == 1u);
}

// The stops either side of t. Of several at one Position, the last counts
// from above and the first from below.
struct ScStops {
    low: vec4<f32>,
    high: vec4<f32>,
    low_at: f32,
    high_at: f32,
};

fn sc_stop(s: ScStops, t: f32, position: f32, colour: vec4<f32>) -> ScStops {
    var o = s;
    let at = position / 100.0;
    if (at < t) {
        if (at >= s.low_at) {
            o.low = colour;
            o.low_at = at;
        }
    } else if (at < s.high_at) {
        o.high = colour;
        o.high_at = at;
    }
    return o;
}

fn sc_stops(t: f32) -> ScStops {
    var s = ScStops(p.colour_1, p.colour_1, -1e9, 1e9);
    s = sc_stop(s, t, p.position_1, p.colour_1);
    s = sc_stop(s, t, p.position_2, p.colour_2);
    if (p.stops > 2) {
        s = sc_stop(s, t, p.position_3, p.colour_3);
    }
    if (p.stops > 3) {
        s = sc_stop(s, t, p.position_4, p.colour_4);
    }
    if (p.stops > 4) {
        s = sc_stop(s, t, p.position_5, p.colour_5);
    }
    if (s.low_at < -1e8) {
        s.low = s.high;
    }
    if (s.high_at > 1e8) {
        s.high = s.low;
    }
    s.low = lumit_premult(s.low);
    s.high = lumit_premult(s.high);
    return s;
}

// Colours are mixed premultiplied, so a clear stop fades without a fringe.
fn sc_ramp(t_in: f32) -> vec4<f32> {
    let t = sc_bend(t_in);
    let s = sc_stops(t);
    if (p.interpolation == 2u) {
        return s.low;
    }
    var f = clamp((t - s.low_at) / max(s.high_at - s.low_at, 1e-6), 0.0, 1.0);
    if (p.interpolation == 1u) {
        f = f * f * (3.0 - 2.0 * f);
    }
    return mix(s.low, s.high, f);
}

// Constant's steps smoothed over one pixel, which spans `w` of the ramp.
fn sc_ramp_over(t: f32, w: f32) -> vec4<f32> {
    if (p.interpolation != 2u) {
        return sc_ramp(t);
    }
    let from_t = sc_bend(clamp(t - w * 0.5, 0.0, 1.0));
    let to_t = sc_bend(clamp(t + w * 0.5, 0.0, 1.0));
    var end = to_t;
    var s = sc_stops(end);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4 && s.low_at > from_t; i += 1) {
        sum += s.low * (end - s.low_at);
        end = s.low_at;
        s = sc_stops(end);
    }
    return (sum + s.low * max(end - from_t, 1e-6)) / max(to_t - from_t, 1e-6);
}

fn wp_mean() -> vec4<f32> {
    let n = select(8, 16, p.interpolation == 2u);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < n; i += 1) {
        let x = (f32(i) + 0.5) / f32(n);
        sum += sc_ramp(select(x, 0.5 - 0.5 * cos(3.1415927 * x), p.profile == 0u));
    }
    return sum / f32(n);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = sx_turn(lumit_px(uv), p.centre, select(0.0, p.angle, p.kind == 0u));
    let len = max(p.wavelength, 1.0);
    var n = q.x / len;
    var slope = vec2<f32>(1.0 / len, 0.0);
    if (p.kind == 1u) {
        n = length(q) / len;
        slope = q / max(length(q), 1e-3) / len;
    }
    if (p.distortion > 0.0) {
        let scale = max(p.detail_scale, 1.0);
        let bend = p.distortion * sx_fbm(q / scale, p.detail, p.roughness / 100.0, 5u);
        n += bend.x;
        slope += bend.yz / scale;
    }
    n += p.phase / 360.0;
    let f = fract(n);
    // One pixel of the wave, in waves: hard edges are smoothed over it and
    // finer waves even out, so they never shimmer.
    let w = max(length(slope) / max(lumit.comp_scale, 1e-3), 1e-6);
    let blur = select(sin(3.1415927 * w) / (3.1415927 * w), 0.0, w >= 1.0);
    var c: vec4<f32>;
    switch p.profile {
        case 1u: {
            let ends = clamp(0.5 - vec2<f32>(f, 1.0 - f) / w, vec2<f32>(0.0), vec2<f32>(0.5));
            c = sc_ramp_over(f, w);
            if (ends.x + ends.y > 0.0) {
                c = c * (1.0 - ends.x - ends.y) + sc_ramp(1.0) * ends.x + sc_ramp(1e-6) * ends.y;
            }
        }
        case 2u: {
            c = sc_ramp_over(1.0 - abs(f * 2.0 - 1.0), w * 2.0);
        }
        case 3u: {
            let a = n - w * 0.5;
            let b = n + w * 0.5;
            let up = (floor(b) - floor(a)) * 0.5 + min(fract(b), 0.5) - min(fract(a), 0.5);
            c = mix(sc_ramp(0.0), sc_ramp(1.0), clamp(up / w, 0.0, 1.0));
        }
        default: {
            c = sc_ramp_over(0.5 - 0.5 * cos(6.2831853 * n), 3.1415927 * abs(sin(6.2831853 * n)) * w);
        }
    }
    if (blur < 0.97 && p.profile != 3u) {
        c = mix(wp_mean(), c, blur / 0.97);
    }
    return sx_paint(c, uv);
}

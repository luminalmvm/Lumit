// Pixel flow: square pixels streaming along lanes, as Octane's Pixel flow.
// Each lane runs at its own pace in Direction; along it, pixels are lit at
// random with Density and coloured from the ramp. It runs with the comp's
// time; Speed 0 holds it still.

struct Params {
    /// @slider(1, 200) @default(12) @unit(px) Pixel size
    pixel_size: f32,
    /// @slider(0, 100) @default(10) Speed
    speed: f32,
    /// @bounded(0, 100) @default(35) Speed variation
    variation: f32,
    /// @bounded(0, 100) @default(30) Density
    density: f32,
    /// @bounded(0, 100) @default(10) Gap
    gap: f32,
    /// @dial @default(0) Direction
    direction: f32,
    /// @default(0, 0, 0, 1) Background colour
    background: vec4<f32>,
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
fn pf_cover(x: f32, half: f32, gap: f32) -> f32 {
    return clamp((min(x + half, 1.0 - gap) - max(x - half, gap)) / (2.0 * half), 0.0, 1.0);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let size = max(p.pixel_size, 1.0);
    let q = sx_turn(lumit_px(uv), vec2<f32>(0.0), p.direction) / size;
    let gap = min(p.gap / 200.0, 0.4999);
    let half = min(0.5 / (size * max(lumit.comp_scale, 1e-3)), 0.5);
    // Squares count by how much of the pixel they cover, so they glide, not
    // hop. It reaches at most the next lane and the next square.
    let near = floor(q.y);
    let side = select(1.0, -1.0, q.y - near < 0.5);
    var sum = vec4<f32>(0.0);
    var taken = 0.0;
    for (var j = 0; j < 2; j += 1) {
        let lane = near + side * f32(j);
        let across = pf_cover(q.y - lane, half, gap);
        if (across <= 0.0) {
            continue;
        }
        let pace = p.speed * (1.0 + (sx_hash(vec2<i32>(i32(lane), 0), 1u) - 0.5) * 2.0 * p.variation / 100.0);
        let s = q.x - lumit.time * pace;
        let first = floor(s);
        let way = select(1.0, -1.0, s - first < 0.5);
        for (var i = 0; i < 2; i += 1) {
            let at = first + way * f32(i);
            let share = across * pf_cover(s - at, half, gap);
            if (share <= 0.0) {
                continue;
            }
            let key = sx_key(vec2<i32>(i32(at), i32(lane)));
            if (sx_salted(key, 2u) < p.density / 100.0) {
                sum += sc_ramp(sx_salted(key, 3u)) * share;
                taken += share;
            }
        }
    }
    return sx_paint(lumit_premult(p.background) * (1.0 - min(taken, 1.0)) + sum, uv);
}

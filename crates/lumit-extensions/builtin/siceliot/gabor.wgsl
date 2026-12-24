// Gabor: directional noise made of many small wave packets, as Blender's
// Gabor texture. Each cell scatters a few packets: a short burst of stripes
// Frequency waves to a packet, faded by a bell. Anisotropy lines the packets
// up with Orientation; at nought each turns its own way and the noise has no
// direction. Value is the summed stripes, Intensity their strength, Phase
// where along a stripe the point is.

struct Params {
    /// @slider(4, 1000) @default(80) @unit(px) Packet size
    size: f32,
    /// @slider(0.25, 8) @default(2) Frequency
    frequency: f32,
    /// @bounded(0, 100) @default(100) Anisotropy
    anisotropy: f32,
    /// @dial @default(45) Orientation
    orientation: f32,
    /// @choice("Value", "Intensity", "Phase") @default("Value") Output
    output: u32,
    /// @dial @default(0) Evolution
    evolution: f32,
    /// @point @default(0, 0) Offset
    offset: vec2<f32>,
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
const GB_IMPULSES: i32 = 8;

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = (lumit_px(uv) - p.offset) / max(p.size, 1.0);
    let base = vec2<i32>(floor(q));
    let f = q - floor(q);
    let lined_up = p.anisotropy >= 100.0;
    let orient = radians(p.orientation);
    let lined = vec2<f32>(cos(orient), sin(orient));
    var sum = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j += 1) {
        for (var i = -1; i <= 1; i += 1) {
            // Past 0.8 of a packet the bell is too faint to show.
            let o = f - vec2<f32>(f32(i), f32(j));
            let away = max(max(-o, o - 1.0), vec2<f32>(0.0));
            if (dot(away, away) >= 0.64) {
                continue;
            }
            let key = sx_key(base + vec2<i32>(i, j));
            for (var k = 0; k < GB_IMPULSES; k += 1) {
                let s = u32(k) * 8u;
                let dx = o.x - sx_salted(key, s + 1u);
                if (dx * dx >= 0.64) {
                    continue;
                }
                let d = vec2<f32>(dx, o.y - sx_salted(key, s + 2u));
                let r2 = dot(d, d);
                if (r2 >= 0.64) {
                    continue;
                }
                let bell = exp(-3.1415927 * r2 * 4.0) * (1.0 - r2);
                var dir = lined;
                if (!lined_up) {
                    let a = mix(6.2831853 * sx_salted(key, s + 3u), orient, p.anisotropy / 100.0);
                    dir = vec2<f32>(cos(a), sin(a));
                }
                let w = select(-1.0, 1.0, sx_salted(key, s + 4u) < 0.5);
                // Evolution slides every packet's stripes along: one turn,
                // one wave, so it loops.
                let phase = 6.2831853 * (p.frequency * dot(d, dir) + p.evolution / 360.0 * w);
                sum.x += w * bell * cos(phase);
                if (p.output != 0u) {
                    sum.y += w * bell * sin(phase);
                }
            }
        }
    }
    // Packets add like a random walk: their spread grows as the root of
    // their number in reach, about eight times the bell's area here.
    let norm = sum / 1.6;
    var t = clamp(0.5 + 0.5 * norm.x, 0.0, 1.0);
    if (p.output == 1u) {
        t = clamp(length(norm), 0.0, 1.0);
    }
    if (p.output == 2u) {
        t = atan2(norm.y, norm.x) / 6.2831853 + 0.5;
    }
    return sx_paint(sc_ramp(t), uv);
}

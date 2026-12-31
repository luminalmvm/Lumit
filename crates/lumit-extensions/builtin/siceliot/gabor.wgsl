// Gabor: directional noise made of many small wave packets, eight to a cell.
// Each is a short burst of stripes, Frequency waves to a packet, faded by a
// bell. Anisotropy lines them up with Orientation.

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
const GB_TEXELS: i32 = 6;

fn sx_texel(uv: vec2<f32>) -> vec2<i32> {
    let at = (uv * lumit_size() + vec2<f32>(lumit.roi_offset)) / lumit_raster();
    return vec2<i32>(floor(at * vec2<f32>(textureDimensions(dst))));
}

fn sx_ends() -> vec4<f32> {
    let from_ = vec2<f32>(lumit.roi_offset);
    return vec4<f32>(-from_, lumit_raster() - from_) / lumit_size().xyxy;
}

fn gb_spot(uv: vec2<f32>) -> vec2<f32> {
    return (lumit_px(uv) - p.offset) / max(p.size, 1.0);
}

fn gb_first() -> vec2<i32> {
    return vec2<i32>(floor(gb_spot(sx_ends().xy))) - 1;
}

// Where a packet is in its cell, down from the middle. Its sign rides on x.
fn gb_packet(key: u32, s: u32) -> vec2<f32> {
    let x = max(sx_salted(key, s + 1u), 1e-4);
    return vec2<f32>(select(-x, x, sx_salted(key, s + 4u) < 0.5), sx_salted(key, s + 2u) - 0.5);
}

// Six texels to a cell: four of two places each, then two of four turns each.
fn packets(uv: vec2<f32>) -> vec4<f32> {
    let at = sx_texel(uv);
    let key = sx_key(gb_first() + vec2<i32>(at.x / GB_TEXELS, at.y));
    let slot = u32(at.x % GB_TEXELS);
    if (slot < 4u) {
        return vec4<f32>(gb_packet(key, slot * 16u), gb_packet(key, slot * 16u + 8u));
    }
    let s = (slot - 4u) * 32u + 3u;
    return vec4<f32>(sx_salted(key, s), sx_salted(key, s + 8u), sx_salted(key, s + 16u), sx_salted(key, s + 24u)) - 0.5;
}

fn gb_four(o: vec2<f32>, a: vec4<f32>, b: vec4<f32>, turn: vec4<f32>, lined_up: bool) -> vec2<f32> {
    let side = vec4<f32>(a.xz, b.xz);
    let dx = o.x - abs(side);
    let dy = o.y - 0.5 - vec4<f32>(a.yw, b.yw);
    let r2 = dx * dx + dy * dy;
    let near = r2 < vec4<f32>(0.64);
    if (!any(near)) {
        return vec2<f32>(0.0);
    }
    let orient = radians(p.orientation);
    var along = dx * cos(orient) + dy * sin(orient);
    if (!lined_up) {
        let angle = mix(6.2831853 * (turn + 0.5), vec4<f32>(orient), p.anisotropy / 100.0);
        along = dx * cos(angle) + dy * sin(angle);
    }
    let w = sign(side);
    let bell = w * select(vec4<f32>(0.0), exp(-3.1415927 * r2 * 4.0) * (1.0 - r2), near);
    // Evolution slides every packet's stripes along: one turn, one wave, so
    // it loops.
    let phase = 6.2831853 * (p.frequency * along + p.evolution / 360.0 * w);
    if (p.output == 0u) {
        return vec2<f32>(dot(bell, cos(phase)), 0.0);
    }
    return vec2<f32>(dot(bell, cos(phase)), dot(bell, sin(phase)));
}

// A cell past the packets pass, as when the packets are very small.
fn gb_searched(o: vec2<f32>, cell: vec2<i32>, lined_up: bool) -> vec2<f32> {
    let key = sx_key(cell);
    var sum = vec2<f32>(0.0);
    for (var half = 0u; half < 2u; half += 1u) {
        let s = half * 32u;
        var turn = vec4<f32>(0.0);
        if (!lined_up) {
            turn = vec4<f32>(sx_salted(key, s + 3u), sx_salted(key, s + 11u), sx_salted(key, s + 19u), sx_salted(key, s + 27u)) - 0.5;
        }
        sum += gb_four(o, vec4<f32>(gb_packet(key, s), gb_packet(key, s + 8u)),
            vec4<f32>(gb_packet(key, s + 16u), gb_packet(key, s + 24u)), turn, lined_up);
    }
    return sum;
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = gb_spot(uv);
    let base = vec2<i32>(floor(q));
    let f = q - floor(q);
    let lined_up = p.anisotropy >= 100.0;
    let first = gb_first();
    let size = vec2<i32>(textureDimensions(pass_packets));
    var sum = vec2<f32>(0.0);
    for (var j = -1; j <= 1; j += 1) {
        for (var i = -1; i <= 1; i += 1) {
            // Past 0.8 of a packet the bell is too faint to show.
            let o = f - vec2<f32>(f32(i), f32(j));
            let away = max(max(-o, o - 1.0), vec2<f32>(0.0));
            if (dot(away, away) >= 0.64) {
                continue;
            }
            let cell = base + vec2<i32>(i, j);
            let at = (cell - first) * vec2<i32>(GB_TEXELS, 1);
            if (any(at < vec2<i32>(0)) || at.x + GB_TEXELS > size.x || at.y >= size.y) {
                sum += gb_searched(o, cell, lined_up);
                continue;
            }
            let a = textureLoad(pass_packets, at, 0);
            let b = textureLoad(pass_packets, at + vec2<i32>(1, 0), 0);
            let c = textureLoad(pass_packets, at + vec2<i32>(2, 0), 0);
            let d = textureLoad(pass_packets, at + vec2<i32>(3, 0), 0);
            var turn = vec4<f32>(0.0);
            var turn_2 = vec4<f32>(0.0);
            if (!lined_up) {
                turn = textureLoad(pass_packets, at + vec2<i32>(4, 0), 0);
                turn_2 = textureLoad(pass_packets, at + vec2<i32>(5, 0), 0);
            }
            sum += gb_four(o, a, b, turn, lined_up) + gb_four(o, c, d, turn_2, lined_up);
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

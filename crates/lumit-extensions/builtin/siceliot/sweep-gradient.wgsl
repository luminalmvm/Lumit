// Sweep gradient: the ramp turns round a centre, like a radar or a colour
// wheel. Arc limits the turn and Repetitions repeats the ramp inside it.

struct Params {
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @dial @default(0) Rotation
    rotation: f32,
    /// @slider(1, 360) @default(360) @unit(deg) Arc
    arc: f32,
    /// @counter(1, 64) @default(1) Repetitions
    repetitions: i32,
    /// @choice("Edge repeat", "Repeat", "Mirror repeat") @default("Edge repeat") Spread
    spread: u32,
    /// @choice("Inside layer", "Whole frame") @default("Inside layer") Paint
    paint: u32,
    /// @slider(0, 100) @default(0) Scatter
    scatter: f32,
    /// @seed Seed
    seed: u32,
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

fn sc_spread(t: f32) -> f32 {
    if (p.spread == 1u) {
        return fract(t);
    }
    if (p.spread == 2u) {
        let m = t - 2.0 * floor(t * 0.5);
        return select(m, 2.0 - m, m > 1.0);
    }
    return clamp(t, 0.0, 1.0);
}

fn sc_paint(uv: vec2<f32>, c: vec4<f32>) -> vec4<f32> {
    if (p.paint == 0u) {
        return c * lumit_load(vec2<i32>(floor(uv * lumit_size()))).a;
    }
    return c;
}

// Scatter jiggles t by a hair per pixel, per cent of the ramp: grain, and
// the cure for the bands a long, shallow ramp shows on an 8-bit display.
fn sc_scatter(t: f32, q: vec2<f32>) -> f32 {
    if (p.scatter <= 0.0) {
        return t;
    }
    let c = vec2<i32>(floor(q));
    var h = (bitcast<u32>(c.x) * 0x8da6b343u) ^ (bitcast<u32>(c.y) * 0xd8163841u);
    h ^= (p.seed * 0x9e3779b9u) ^ lumit.seed;
    h ^= h >> 16u;
    h *= 0x7feb352du;
    h ^= h >> 15u;
    h *= 0x846ca68bu;
    h ^= h >> 16u;
    let r = f32(h >> 8u) / 16777216.0;
    return t + (r - 0.5) * p.scatter / 100.0;
}

// Progression bends t: Quadratic squares it, Easing eases it in and out.
fn sc_bend(t_in: f32) -> f32 {
    if (p.progression == 0u) {
        return t_in;
    }
    let t = clamp(t_in, 0.0, 1.0);
    return select(t * t * (3.0 - 2.0 * t), t * t, p.progression == 1u);
}

// The stops either side of t. Of several in one place, the last counts from above.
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

fn sc_mean_when_fine(c: vec4<f32>, w: f32) -> vec4<f32> {
    let turn = 3.1415927 * w * select(1.0, 0.5, p.spread == 2u);
    if (p.spread == 0u || turn < 0.43) {
        return c;
    }
    let n = select(8, 16, p.interpolation == 2u);
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < n; i += 1) {
        sum += sc_ramp((f32(i) + 0.5) / f32(n));
    }
    let own = select(min(sin(turn) / turn / 0.97, 1.0), 0.0, turn >= 3.1415927);
    return mix(sum / f32(n), c, own);
}

fn sc_repeated(t: f32, w: f32) -> vec4<f32> {
    let c = sc_ramp_over(sc_spread(t), w);
    let to_jump = t - round(t);
    let share = 0.5 - abs(to_jump) / max(w, 1e-6);
    if (p.spread != 1u || share <= 0.0) {
        return sc_mean_when_fine(c, w);
    }
    return sc_mean_when_fine(mix(c, sc_ramp(select(1e-6, 1.0, to_jump >= 0.0)), min(share, 0.5)), w);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = lumit_px(uv);
    let d = q - p.centre;
    var a = degrees(atan2(d.y, select(d.x, 1.0, all(d == vec2<f32>(0.0))))) - p.rotation;
    a = a - 360.0 * floor(a / 360.0);
    let turns = f32(max(p.repetitions, 1)) / max(p.arc, 1e-3);
    let t = a * turns;
    let px = degrees(1.0 / max(length(d) * max(lumit.comp_scale, 1e-3), 0.5));
    let share = 0.5 - min(a, 360.0 - a) / px;
    if (share > 0.0) {
        let other = sc_spread(sc_scatter(select(1e-4, 360.0 * turns - 1e-4, a < 180.0), q));
        let c = sc_ramp_over(sc_spread(sc_scatter(t, q)), px * turns);
        return sc_paint(uv, sc_mean_when_fine(mix(c, sc_ramp_over(other, px * turns), min(share, 0.5)), px * turns));
    }
    return sc_paint(uv, sc_repeated(sc_scatter(t, q), px * turns));
}

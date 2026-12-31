// Voronoi: a cellular pattern. Points are scattered one per cell; each pixel is
// measured against the nearest ones. Cells paints each cell one colour from the
// ramp, Distance shades from the nearest point outwards (F1), Edges draws the
// borders between cells. F2 shades from the second nearest point, Smooth F1
// blends the nearest few so the creases round off, Distance to edge is the
// true distance to the nearest border, N-sphere radius is half the gap from
// a cell's point to its nearest neighbour. Flagstone sets each cell in a line
// as stones (or leather, with a soft line), Chess cells splits each cell in
// four by turns, Plasma is F1 over F2. Evolution moves the points round,
// so it loops every 360 degrees.

struct Params {
    /// @choice("Cells", "Distance", "Edges", "F2", "Smooth F1", "Distance to edge", "N-sphere radius", "Flagstone", "Chess cells", "Plasma") @default("Cells") Mode
    mode: u32,
    /// @slider(4, 1000) @default(160) @unit(px) Cell size
    cell_size: f32,
    /// @bounded(0, 100) @default(100) Randomness
    randomness: f32,
    /// @dial @default(0) Evolution
    evolution: f32,
    /// @point @default(0, 0) Offset
    offset: vec2<f32>,
    /// @slider(0, 100) @default(4) @unit(px) @enabled_if(mode=2, mode=7) Edge width
    edge_width: f32,
    /// @default(0.08, 0.075, 0.07, 1) @enabled_if(mode=7) Line colour
    line_colour: vec4<f32>,
    /// @choice("Euclidean", "Manhattan", "Chebychev", "Minkowski") @default("Euclidean") Distance metric
    metric: u32,
    /// @slider(0.1, 10) @default(0.5) @enabled_if(metric=3) Exponent
    exponent: f32,
    /// @bounded(0, 100) @default(100) @enabled_if(mode=4, mode=7) Smoothness
    smoothness: f32,
    /// @counter(0, 8) @default(0) @enabled_if(mode=1, mode=3, mode=4) Detail
    detail: i32,
    /// @bounded(0, 100) @default(50) @enabled_if(mode=1, mode=3, mode=4) Roughness
    roughness: f32,
    /// @slider(1, 8) @default(2) @enabled_if(mode=1, mode=3, mode=4) Lacunarity
    lacunarity: f32,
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

fn sx_texel(uv: vec2<f32>) -> vec2<i32> {
    let at = (uv * lumit_size() + vec2<f32>(lumit.roi_offset)) / lumit_raster();
    return vec2<i32>(floor(at * vec2<f32>(textureDimensions(dst))));
}

fn sx_ends() -> vec4<f32> {
    let from_ = vec2<f32>(lumit.roi_offset);
    return vec4<f32>(-from_, lumit_raster() - from_) / lumit_size().xyxy;
}

var<private> vo_first: vec2<i32>;

fn vo_spot(uv: vec2<f32>) -> vec2<f32> {
    return (lumit_px(uv) - p.offset) / max(p.cell_size, 1.0);
}

fn vo_start() -> vec2<i32> {
    return vec2<i32>(floor(vo_spot(sx_ends().xy))) - 2;
}

// A cell's point, moving round a circle as Evolution turns.
fn vo_drawn(c: vec2<i32>) -> vec2<f32> {
    let key = sx_key(c);
    let phase = radians(p.evolution) + 6.2831853 * sx_salted(key, 3u);
    let home = vec2<f32>(sx_salted(key, 1u), sx_salted(key, 2u));
    let wander = 0.5 + 0.35 * vec2<f32>(cos(phase), sin(phase));
    return mix(vec2<f32>(0.5), mix(home, wander, 0.5), p.randomness / 100.0);
}

// Each half of a point in two parts, so that none of it is rounded away.
fn points(uv: vec2<f32>) -> vec4<f32> {
    let at = vo_drawn(vo_start() + sx_texel(uv));
    let high = unpack2x16float(pack2x16float(at));
    return vec4<f32>(high, at - high);
}

fn vo_point(c: vec2<i32>) -> vec2<f32> {
    let at = c - vo_first;
    if (all(at >= vec2<i32>(0)) && all(at < vec2<i32>(textureDimensions(pass_points)))) {
        let point = textureLoad(pass_points, at, 0);
        return vec2<f32>(c) + (point.xy + point.zw);
    }
    return vec2<f32>(c) + vo_drawn(c);
}

fn vo_margin() -> f32 {
    return 0.4999 - 0.425 * p.randomness / 100.0;
}

// The distance by the chosen metric.
fn vo_dist(a: vec2<f32>, b: vec2<f32>, metric: u32) -> f32 {
    let d = abs(a - b);
    switch metric {
        case 1u: { return d.x + d.y; }
        case 2u: { return max(d.x, d.y); }
        case 3u: {
            let e = max(p.exponent, 0.1);
            return pow(pow(d.x, e) + pow(d.y, e), 1.0 / e);
        }
        default: { return distance(a, b); }
    }
}

struct VoNear {
    f1: f32,
    f2: f32,
    cell: vec2<i32>,
    cell_2: vec2<i32>,
    at: vec2<f32>,
    at_2: vec2<f32>,
};

// Skips the cell `o` away from q's own if all of it is too far to matter.
fn vo_try(n: VoNear, q: vec2<f32>, o: vec2<i32>, metric: u32, one: bool) -> VoNear {
    if (vo_least(q, o, metric) >= select(n.f2, n.f1, one)) {
        return n;
    }
    let c = vec2<i32>(floor(q)) + o;
    let at = vo_point(c);
    let d = vo_dist(q, at, metric);
    if (d < n.f1) {
        return VoNear(d, n.f1, c, n.cell, at, n.at);
    }
    if (d < n.f2) {
        return VoNear(n.f1, d, n.cell, c, n.at, at);
    }
    return n;
}

fn vo_away(q: vec2<f32>, o: vec2<i32>) -> vec2<f32> {
    let f = q - floor(q) - vec2<f32>(o);
    let m = vo_margin();
    return max(max(m - f, f - 1.0 + m), vec2<f32>(0.0));
}

fn vo_least(q: vec2<f32>, o: vec2<i32>, metric: u32) -> f32 {
    let away = vo_away(q, o);
    return select(max(away.x, away.y), length(away), metric == 0u);
}

fn vo_near(q: vec2<f32>, metric: u32, one: bool) -> VoNear {
    let c = vec2<i32>(floor(q));
    var n = VoNear(1e9, 1e9, c, c, vec2<f32>(0.0), vec2<f32>(0.0));
    n = vo_try(n, q, vec2<i32>(0, 0), metric, one);
    n = vo_try(n, q, vec2<i32>(-1, 0), metric, one);
    n = vo_try(n, q, vec2<i32>(1, 0), metric, one);
    n = vo_try(n, q, vec2<i32>(0, -1), metric, one);
    n = vo_try(n, q, vec2<i32>(0, 1), metric, one);
    n = vo_try(n, q, vec2<i32>(-1, -1), metric, one);
    n = vo_try(n, q, vec2<i32>(1, -1), metric, one);
    n = vo_try(n, q, vec2<i32>(-1, 1), metric, one);
    n = vo_try(n, q, vec2<i32>(1, 1), metric, one);
    if (vo_ring(q) < select(n.f2, n.f1, one)) {
        for (var k = 0; k < 16; k += 1) {
            n = vo_try(n, q, vo_ring_cell(k), metric, one);
        }
    }
    return n;
}

// The least distance to any point two cells off, and those 16 cells.
fn vo_ring(q: vec2<f32>) -> f32 {
    let f = q - floor(q);
    let side = min(f, 1.0 - f);
    return 1.0 + vo_margin() + min(side.x, side.y);
}

fn vo_ring_cell(k: i32) -> vec2<i32> {
    let run = (k & 3) - 2;
    let flip = 1 - (k >> 2 & 1) * 2;
    let o = vec2<i32>(run, -2) * flip;
    return select(o, vec2<i32>(-o.y, o.x), k > 7);
}

// Each point pulls the value toward itself by how close the two are.
fn vo_smooth(q: vec2<f32>) -> f32 {
    let base = vec2<i32>(floor(q));
    let k = max(p.smoothness / 100.0, 1e-4) * 0.5;
    var v = 8.0;
    for (var y = -2; y <= 2; y += 1) {
        for (var x = -2; x <= 2; x += 1) {
            if (vo_least(q, vec2<i32>(x, y), p.metric) < v + k) {
                let d = vo_dist(q, vo_point(base + vec2<i32>(x, y)), p.metric);
                let h = smoothstep(0.0, 1.0, 0.5 + 0.5 * (v - d) / k);
                v = mix(v, d, h) - k * h * (1.0 - h);
            }
        }
    }
    return v;
}

fn vo_wall(edge: f32, q: vec2<f32>, n: VoNear, o: vec2<i32>) -> f32 {
    if ((length(vo_away(q, o)) - n.f1) * 0.5 >= edge) {
        return edge;
    }
    let pt = vo_point(vec2<i32>(floor(q)) + o);
    let gap = pt - n.at;
    if (dot(gap, gap) <= 1e-8) {
        return edge;
    }
    return min(edge, dot((pt + n.at) * 0.5 - q, normalize(gap)));
}

// The true distance from q to the nearest border, in cell units: the
// shortest way to any bisector between the nearest point and another.
fn vo_edge(q: vec2<f32>, near: VoNear) -> f32 {
    var n = near;
    if (p.metric != 0u) {
        n = vo_near(q, 0u, true);
    }
    var edge = 1e9;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            edge = vo_wall(edge, q, n, vec2<i32>(x, y));
        }
    }
    if ((vo_ring(q) - n.f1) * 0.5 < edge) {
        for (var k = 0; k < 16; k += 1) {
            edge = vo_wall(edge, q, n, vo_ring_cell(k));
        }
    }
    return edge;
}

fn vo_radius(cell: vec2<i32>, pt: vec2<f32>) -> f32 {
    var gap = 1e9;
    for (var y = -1; y <= 1; y += 1) {
        for (var x = -1; x <= 1; x += 1) {
            if (x != 0 || y != 0) {
                gap = min(gap, distance(pt, vo_point(cell + vec2<i32>(x, y))));
            }
        }
    }
    if (vo_ring(pt) < gap) {
        for (var k = 0; k < 16; k += 1) {
            gap = min(gap, distance(pt, vo_point(cell + vo_ring_cell(k))));
        }
    }
    return gap * 0.5;
}

// How much of a pixel, `px` cells wide, is in the nearest cell, not the next.
fn vo_share(q: vec2<f32>, n: VoNear, px: f32) -> f32 {
    var to_edge = (n.f2 * n.f2 - n.f1 * n.f1) * 0.5 / max(distance(n.at, n.at_2), 1e-6);
    if (p.metric != 0u) {
        let far = n.f2 - n.f1;
        let x = q + vec2<f32>(0.01, 0.0);
        let y = q + vec2<f32>(0.0, 0.01);
        let slope = vec2<f32>(
            vo_dist(x, n.at_2, p.metric) - vo_dist(x, n.at, p.metric) - far,
            vo_dist(y, n.at_2, p.metric) - vo_dist(y, n.at, p.metric) - far) * 100.0;
        to_edge = far / max(length(slope), 1e-3);
    }
    return clamp(0.5 + to_edge / px, 0.0, 1.0);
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
fn vo_colour(cell: vec2<i32>, at: vec2<f32>) -> vec4<f32> {
    if (p.mode == 6u) {
        return sc_ramp(clamp(vo_radius(cell, at) * 2.0, 0.0, 1.0));
    }
    return sc_ramp(sx_hash(cell, 7u));
}

// Chess cells: each split in four through its point, light and dark by turns.
fn vo_quarter(q: vec2<f32>, cell: vec2<i32>, at: vec2<f32>, px: f32) -> f32 {
    let w = clamp((q - at) / px + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
    let k = w.x * w.y + (1.0 - w.x) * (1.0 - w.y);
    return select(k, 1.0 - k, sx_hash(cell, 11u) < 0.5);
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let size = max(p.cell_size, 1.0);
    let q = vo_spot(uv);
    vo_first = vo_start();
    let pixel = 1.0 / max(lumit.comp_scale, 1e-3);
    let px = pixel / size;
    var near: VoNear;
    if (p.mode != 4u) {
        near = vo_near(q, p.metric, p.mode == 1u || p.mode == 5u || p.mode == 7u);
    }
    var c = vec4<f32>(0.0);
    switch p.mode {
        case 1u, 3u, 4u: {
            // Distance, F2 and Smooth F1, with Detail finer layers laid over:
            // each Lacunarity times smaller and Roughness times fainter.
            var amp = 1.0;
            var freq = 1.0;
            var sum = 0.0;
            var norm = 0.0;
            for (var o = 0; o <= clamp(p.detail, 0, 8); o += 1) {
                // Shifted per layer, so the lattices never line up.
                let at = q * freq + vec2<f32>(f32(o) * 0.7548777, f32(o) * 0.5698403);
                var v = 0.0;
                if (p.mode == 4u) {
                    v = vo_smooth(at);
                } else {
                    if (o > 0) {
                        near = vo_near(at, p.metric, p.mode == 1u);
                    }
                    // F2 runs to about 1.4 cells; scaled so most of it reads.
                    v = select(near.f1, near.f2 * 0.75, p.mode == 3u);
                }
                sum += clamp(v, 0.0, 1.0) * amp;
                norm += amp;
                amp *= p.roughness / 100.0;
                freq *= max(p.lacunarity, 1.0);
            }
            c = sc_ramp(sum / max(norm, 1e-6));
        }
        case 2u: {
            // The border sits where the two nearest points are the same distance
            // away; (f2 - f1) * size is roughly twice the pixels to it.
            let to_edge = (near.f2 - near.f1) * size * 0.5;
            let t = 1.0 - smoothstep(p.edge_width * 0.5, p.edge_width * 0.5 + pixel, to_edge);
            c = mix(sc_ramp(0.0), sc_ramp(1.0), t);
        }
        case 5u: {
            c = sc_ramp(clamp(vo_edge(q, near) * 2.0, 0.0, 1.0));
        }
        case 7u: {
            // Flagstone: each cell a stone of its own colour, bevelled toward
            // its edge, set in a line Edge width wide; Smoothness softens the
            // line into a crease, as leather.
            let stone = vo_colour(near.cell, near.at);
            let edge = vo_edge(q, near) * size;
            let half = p.edge_width * 0.5;
            let soft = max(half * p.smoothness / 100.0, pixel);
            let k = smoothstep(half - soft * 0.5, half + soft * 0.5, edge);
            let bevel = mix(0.7, 1.0, smoothstep(half, half + size * 0.15, edge));
            c = mix(lumit_premult(p.line_colour), vec4<f32>(stone.rgb * bevel, stone.a), k);
        }
        case 8u: {
            let k = vo_quarter(q, near.cell, near.at, px);
            let k_2 = vo_quarter(q, near.cell_2, near.at_2, px);
            c = mix(sc_ramp(0.0), sc_ramp(1.0), mix(k_2, k, vo_share(q, near, px)));
        }
        case 9u: {
            // Plasma: the nearest distance over the second, soft everywhere.
            c = sc_ramp(clamp(near.f1 / max(near.f2, 1e-6), 0.0, 1.0));
        }
        default: {
            c = vo_colour(near.cell, near.at);
            let share = vo_share(q, near, px);
            if (share < 1.0) {
                c = mix(vo_colour(near.cell_2, near.at_2), c, share);
            }
        }
    }
    if (p.paint == 0u) {
        c *= lumit_load(vec2<i32>(floor(uv * lumit_size()))).a;
    }
    return c;
}

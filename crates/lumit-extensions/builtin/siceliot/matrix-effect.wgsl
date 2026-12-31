// Matrix effect: columns of glyphs raining down, as Octane's Matrix effect.
// Each column has its own speed and start; a bright head leads a trail that
// fades over Trail length glyphs, and the glyphs under it keep changing.
// The glyphs are made here, five by seven dots picked at random, so no font
// is needed. It runs with the comp's time; Speed 0 holds it still.

struct Params {
    /// @slider(4, 200) @default(20) @unit(px) Glyph size
    glyph_size: f32,
    /// @slider(0, 100) @default(12) Speed
    speed: f32,
    /// @slider(1, 100) @default(18) Trail length
    trail: f32,
    /// @bounded(0, 100) @default(70) Density
    density: f32,
    /// @slider(0, 30) @default(6) Glyph changes
    changes: f32,
    /// @default(0.2, 1.0, 0.35, 1) Text colour
    text: vec4<f32>,
    /// @default(0.85, 1.0, 0.9, 1) Head colour
    head: vec4<f32>,
    /// @default(0, 0, 0, 1) Background colour
    background: vec4<f32>,
    /// @seed Seed
    seed: u32,
    /// @choice("Inside layer", "Whole frame") @default("Inside layer") Paint
    paint: u32,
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

fn mx_dot(g: vec2<i32>, x: i32, y: i32) -> bool {
    // Mirrored left to right about the middle column, as most glyphs are,
    // which reads as writing rather than static.
    let col = select(x, 4 - x, x > 2);
    return sx_hash(g * 7 + vec2<i32>(col, y), 9u) < 0.45;
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = lumit_px(uv);
    let size = max(p.glyph_size, 1.0);
    // Glyph cells are 5 wide to 7 tall in dots, one dot of gap round.
    let cell = vec2<f32>(size * 0.75, size);
    let col = i32(floor(q.x / cell.x));
    let row = floor(q.y / cell.y);
    var c = lumit_premult(p.background);
    let column = sx_key(vec2<i32>(col, 0));
    if (sx_salted(column, 1u) > p.density / 100.0) {
        return sx_paint(c, uv);
    }
    let rows = lumit_size().y / max(lumit.comp_scale, 1e-6) / cell.y;
    let trail = max(p.trail, 1.0);
    let period = rows + trail;
    let pace = p.speed * (0.6 + 0.8 * sx_salted(column, 2u));
    let start = sx_salted(column, 3u) * period;
    let head = (lumit.time * pace + start) % period;
    let behind = head - row;
    if (behind < 0.0 || behind > trail) {
        return sx_paint(c, uv);
    }
    let fade = 1.0 - behind / trail;
    let tick = i32(floor(lumit.time * p.changes * (0.5 + sx_hash(vec2<i32>(col, i32(row)), 4u))));
    let g = vec2<i32>(col * 131 + tick, i32(row));
    let f = (q - vec2<f32>(f32(col), row) * cell) / cell * vec2<f32>(6.0, 8.0) - vec2<f32>(0.5);
    // Every dot is weighed by how much of the pixel it covers, so all are
    // one size and dots that touch join.
    let half = min(vec2<f32>(3.0, 4.0) / (cell * max(lumit.comp_scale, 1e-3)), vec2<f32>(1.5));
    let low = max(vec2<i32>(floor(f - half)), vec2<i32>(0));
    let high = min(vec2<i32>(floor(f + half)), vec2<i32>(4, 6));
    var cover = 0.0;
    for (var y = low.y; y <= high.y; y += 1) {
        for (var x = low.x; x <= high.x; x += 1) {
            let o = vec2<f32>(f32(x), f32(y));
            let side = min(f + half, o + 1.0) - max(f - half, o);
            if (all(side > vec2<f32>(0.0)) && mx_dot(g, x, y)) {
                cover += side.x * side.y;
            }
        }
    }
    cover = min(cover / (4.0 * half.x * half.y), 1.0);
    let ink = select(lumit_premult(p.text), lumit_premult(p.head), behind < 1.0);
    c = mix(c, ink, cover * select(fade, 1.0, behind < 1.0));
    return sx_paint(c, uv);
}

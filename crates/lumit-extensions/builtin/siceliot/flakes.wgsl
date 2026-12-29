// Flakes: the glittering flakes of metallic paint, as Octane's Flakes. One
// flake per cell at a random spot, each a round chip of its own size that
// catches the light at its own angle, so some flash and some stay dark.
// Blend fades the flakes back into the base colour.

struct Params {
    /// @default(0.008, 0.012, 0.06, 1) Base colour
    base: vec4<f32>,
    /// @default(0.7, 0.75, 1.0, 1) Flake colour
    flake: vec4<f32>,
    /// @slider(1, 100) @default(6) @unit(px) Flake size
    size: f32,
    /// @bounded(0, 100) @default(50) Flake size variance
    variance: f32,
    /// @bounded(0, 100) @default(80) Density
    density: f32,
    /// @bounded(0, 100) @default(60) Sparkle
    sparkle: f32,
    /// @bounded(0, 100) @default(0) Blend factor
    blend_factor: f32,
    /// @dial @default(0) Light angle
    light: f32,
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

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = lumit_px(uv);
    let size = max(p.size, 1.0);
    let cell = size * 1.5;
    let base = vec2<i32>(floor(q / cell));
    let f = q - floor(q / cell) * cell;
    var cover = 0.0;
    var found = 0u;
    let px = 1.0 / max(lumit.comp_scale, 1e-3);
    let vary = p.variance / 100.0 * 0.8;
    let reach = size * 0.5 * (1.0 + vary) + px * 0.5;
    for (var j = -1; j <= 1; j += 1) {
        for (var i = -1; i <= 1; i += 1) {
            let o = f - vec2<f32>(f32(i), f32(j)) * cell;
            if (any(o < vec2<f32>(-reach)) || any(o > vec2<f32>(cell + reach))) {
                continue;
            }
            let key = sx_key(base + vec2<i32>(i, j));
            if (sx_salted(key, 1u) > p.density / 100.0) {
                continue;
            }
            let d = distance(o, vec2<f32>(sx_salted(key, 2u), sx_salted(key, 3u)) * cell);
            if (d >= reach) {
                continue;
            }
            let r = size * 0.5 * (1.0 + (sx_salted(key, 4u) - 0.5) * 2.0 * vary);
            let k = clamp((r - d) / px + 0.5, 0.0, 1.0);
            if (k > cover) {
                cover = k;
                found = key;
            }
        }
    }
    let base_c = lumit_premult(p.base);
    var c = base_c;
    if (cover > 0.0) {
        // Each flake's tilt is a direction; it shines as it faces the
        // light, and Sparkle narrows that to a flash.
        let tilt = 6.2831853 * sx_salted(found, 5u);
        let facing = 0.5 + 0.5 * cos(tilt - radians(p.light));
        let shine = pow(facing, mix(1.0, 12.0, p.sparkle / 100.0));
        let lit = mix(base_c, lumit_premult(p.flake), shine);
        c = mix(base_c, mix(lit, base_c, p.blend_factor / 100.0), cover);
    }
    return sx_paint(c, uv);
}

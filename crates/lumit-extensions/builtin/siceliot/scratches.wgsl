// Scratches: thin curved strokes scattered at random. Each layer scatters one
// scratch per cell; every further layer's cells are Steps times smaller, so
// its scratches are finer and more. Curl bends them, Rotation sets their mean
// direction and Spread how far each strays from it.

struct Params {
    /// @counter(1, 8) @default(3) Layers
    layers: i32,
    /// @slider(4, 2000) @default(200) @unit(px) Length
    length: f32,
    /// @slider(0.2, 20) @default(1) @unit(px) Width
    width: f32,
    /// @bounded(0, 100) @default(70) Density
    density: f32,
    /// @slider(1, 4) @default(1.6) Steps
    steps: f32,
    /// @bounded(-100, 100) @default(20) Curl
    curl: f32,
    /// @dial @default(30) Rotation
    rotation: f32,
    /// @bounded(0, 100) @default(25) Spread
    spread: f32,
    /// @default(0.7, 0.7, 0.7, 1) Scratch colour
    colour: vec4<f32>,
    /// @default(0.02, 0.02, 0.022, 1) Background colour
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

fn sx_texel(uv: vec2<f32>) -> vec2<i32> {
    let at = (uv * lumit_size() + vec2<f32>(lumit.roi_offset)) / lumit_raster();
    return vec2<i32>(floor(at * vec2<f32>(textureDimensions(dst))));
}

fn sx_ends() -> vec4<f32> {
    let from_ = vec2<f32>(lumit.roi_offset);
    return vec4<f32>(-from_, lumit_raster() - from_) / lumit_size().xyxy;
}

struct ScLayer {
    len: f32,
    first: vec2<i32>,
    rows: i32,
};

fn sc_layer(len: f32) -> ScLayer {
    let ends = sx_ends();
    let first = vec2<i32>(floor(lumit_px(ends.xy) / len)) - 1;
    return ScLayer(len, first, i32(floor(lumit_px(ends.zw).y / len)) + 2 - first.y);
}

// Where a scratch is (past the cell in an empty one), its turn and its bend, all from the middle.
fn sc_dealt(c: vec2<i32>, salt: u32) -> vec4<f32> {
    let key = sx_key(c);
    if (sx_salted(key, salt) > p.density / 100.0) {
        return vec4<f32>(9.0, 0.0, 0.0, 0.0);
    }
    return vec4<f32>(sx_salted(key, salt + 1u), sx_salted(key, salt + 2u), sx_salted(key, salt + 3u), sx_salted(key, salt + 4u)) - 0.5;
}

fn cells(uv: vec2<f32>) -> vec4<f32> {
    let at = sx_texel(uv);
    var top = 0;
    var len = max(p.length, 1.0);
    for (var l = 0; l < clamp(p.layers, 1, 8); l += 1) {
        let layer = sc_layer(len);
        if (at.y < top + layer.rows) {
            return sc_dealt(layer.first + vec2<i32>(at.x, at.y - top), 100u + u32(l) * 16u);
        }
        top += layer.rows;
        len /= max(p.steps, 1.0);
    }
    return vec4<f32>(9.0, 0.0, 0.0, 0.0);
}

fn sc_one(o: vec2<f32>, c: vec2<i32>, dealt: vec4<f32>, len: f32, px: f32, salt: u32) -> f32 {
    if (dealt.x > 1.0) {
        return 0.0;
    }
    let d = o - (dealt.xy + 0.5) * len;
    let half = len * 0.5;
    // Curl lifts a scratch no further than a quarter of its half length.
    let side = half * 0.25 * abs(p.curl) / 100.0 + 0.5 * (max(p.width, 0.05) + px);
    if (dot(d, d) > half * half + side * side) {
        return 0.0;
    }
    let a = radians(p.rotation) + dealt.z * 3.1415927 * p.spread / 100.0;
    let dir = vec2<f32>(cos(a), sin(a));
    let x = dot(d, dir);
    if (abs(x) > half) {
        return 0.0;
    }
    // Bent into a parabola Curl of a length deep, each its own way.
    let bend = p.curl / 100.0 * dealt.w;
    let y = dot(d, vec2<f32>(-dir.y, dir.x)) - bend * (x * x / half - half * 0.5);
    let along = x * x / (half * half);
    let taper = 1.0 - along * along;
    let w = max(p.width * taper, 0.05) * 0.5;
    // A scratch thinner than a pixel is fainter, not wider.
    let cover = clamp(min(w + px * 0.5 - abs(y), w * 2.0) / px, 0.0, 1.0);
    if (cover <= 0.0) {
        return 0.0;
    }
    return cover * taper * (0.5 + 0.5 * sx_hash(c, salt + 5u));
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let q = lumit_px(uv);
    let px = 1.0 / max(lumit.comp_scale, 1e-3);
    var cover = 0.0;
    var len = max(p.length, 1.0);
    let size = vec2<i32>(textureDimensions(pass_cells));
    var top = 0;
    for (var l = 0; l < clamp(p.layers, 1, 8); l += 1) {
        let layer = sc_layer(len);
        // A scratch reaches at most half its length from its cell's point, so
        // cells as big as the scratch need only the neighbours.
        let corner = floor(q / len);
        let base = vec2<i32>(corner);
        let f = q - corner * len;
        let reach = len * 0.5 * (1.0 + 0.04 * abs(p.curl) / 100.0) + 0.5 * (max(p.width, 0.05) + px);
        let salt = 100u + u32(l) * 16u;
        for (var j = -1; j <= 1; j += 1) {
            for (var i = -1; i <= 1; i += 1) {
                let o = f - vec2<f32>(f32(i), f32(j)) * len;
                if (all(o > vec2<f32>(-reach)) && all(o < vec2<f32>(len + reach))) {
                    let c = base + vec2<i32>(i, j);
                    let at = c - layer.first + vec2<i32>(0, top);
                    var dealt = vec4<f32>(0.0);
                    if (all(at >= vec2<i32>(0)) && all(at < size)) {
                        dealt = textureLoad(pass_cells, at, 0);
                    } else {
                        dealt = sc_dealt(c, salt);
                    }
                    cover = max(cover, sc_one(o, c, dealt, len, px, salt));
                }
            }
        }
        top += layer.rows;
        len /= max(p.steps, 1.0);
    }
    let c = mix(lumit_premult(p.background), lumit_premult(p.colour), cover);
    return sx_paint(c, uv);
}

// Bombing: copies of a picture scattered over the layer, as LuxCore's Bombing
// texture. The floor is cut into cells Spacing wide; each cell keeps one copy
// as often as Density says, moved inside its cell by Jitter, scaled down at
// random by up to Scale variation and, with Random rotation, turned at random.
// A copy is the square Source size wide round Source centre in the Bullet
// layer, drawn Bullet size wide. With no Bullet layer chosen a soft round
// dot stands in. Copies overlap; one cell's copy lies over another's in an
// order the seed sets.

struct Params {
    /// @slider(8, 2000) @default(160) @unit(px) Spacing
    spacing: f32,
    /// @slider(4, 2000) @default(120) @unit(px) Bullet size
    bullet_size: f32,
    /// @bounded(0, 100) @default(100) Density
    density: f32,
    /// @bounded(0, 100) @default(100) Jitter
    jitter: f32,
    /// @bounded(0, 100) @default(50) Scale variation
    scale_variation: f32,
    /// @toggle @default(1) Random rotation
    random_rotation: u32,
    /// @point @default(960, 540) Source centre
    source_centre: vec2<f32>,
    /// @slider(4, 4000) @default(400) @unit(px) Source size
    source_size: f32,
    /// @default(0.9, 0.3, 0.03, 1) Dot colour
    dot_colour: vec4<f32>,
    /// @choice("Over layer", "Bullets only") @default("Over layer") Composite
    composite: u32,
    /// @dial @default(0) Rotation
    rotation: f32,
    /// @point @default(960, 540) Centre
    centre: vec2<f32>,
    /// @seed Seed
    seed: u32,
};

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

// One copy's picture at a point in its own frame, -0.5 to 0.5 across, where
// `px` of that frame is one pixel. Its edges are smoothed over a pixel, and
// a copy drawn smaller than its source averages what each pixel covers.
fn bb_bullet(f: vec2<f32>, turn: vec2<f32>, px: f32) -> vec4<f32> {
    if (lumit.input2_on > 0.5) {
        let edge = clamp((vec2<f32>(0.5) - abs(f)) / px + 0.5, vec2<f32>(0.0), vec2<f32>(1.0));
        let scale = max(lumit.comp_scale, 1e-6);
        let across = px * p.source_size * scale;
        let n = clamp(i32(ceil(across - 0.25)), 1, 4);
        var sum = vec4<f32>(0.0);
        for (var y = 0; y < n; y += 1) {
            for (var x = 0; x < n; x += 1) {
                let o = ((vec2<f32>(f32(x), f32(y)) + 0.5) / f32(n) - 0.5) * px;
                let g = clamp(f + vec2<f32>(o.x * turn.x - o.y * turn.y, o.x * turn.y + o.y * turn.x), vec2<f32>(-0.5), vec2<f32>(0.5));
                let uv = (p.source_centre + g * p.source_size) * scale / lumit_size();
                if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) {
                    continue;
                }
                if (n < 3) {
                    sum += lumit_sample2(uv);
                } else {
                    let last = vec2<f32>(textureDimensions(input2)) - 1.0;
                    sum += textureLoad(input2, vec2<i32>(clamp(floor(uv * lumit_size() + vec2<f32>(lumit.roi_offset)), vec2<f32>(0.0), last)), 0);
                }
            }
        }
        return sum / f32(n * n) * edge.x * edge.y;
    }
    let r = length(f) * 2.0;
    let a = 1.0 - smoothstep(0.7, 1.0, r);
    return lumit_premult(vec4<f32>(p.dot_colour.rgb, p.dot_colour.a * a));
}

fn shade(uv: vec2<f32>) -> vec4<f32> {
    let px = lumit_px(uv);
    let d = px - p.centre;
    let a = -radians(p.rotation);
    let q = vec2<f32>(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a));
    let s = max(p.spacing, 1.0);
    let base = vec2<i32>(floor(q / s));
    let pixel = 1.0 / max(lumit.comp_scale, 1e-3);
    // How many cells away a copy can still reach: a copy is at most Bullet
    // size wide, turned it reaches its diagonal.
    let far = (max(p.bullet_size, 1.0) + pixel) * 0.7071068;
    let r = clamp(i32(ceil(far / s)), 1, 3);
    // Copies are laid in the seed's order: each pixel keeps the top four,
    // `top` over `second` over the rest, by a per-cell number.
    var top = vec4<f32>(0.0);
    var second = vec4<f32>(0.0);
    var third = vec4<f32>(0.0);
    var fourth = vec4<f32>(0.0);
    var orders = vec4<f32>(-1.0);
    let salt = p.seed * 7u;
    for (var dy = -r; dy <= r; dy += 1) {
        for (var dx = -r; dx <= r; dx += 1) {
            let c = base + vec2<i32>(dx, dy);
            let key = sx_key(c);
            if (sx_salted(key, salt + 1u) * 100.0 >= p.density) {
                continue;
            }
            let j = vec2<f32>(sx_salted(key, salt + 2u), sx_salted(key, salt + 3u)) - 0.5;
            let to = q - (vec2<f32>(c) + 0.5 + j * p.jitter / 100.0) * s;
            if (dot(to, to) > far * far) {
                continue;
            }
            let scale = 1.0 - sx_salted(key, salt + 4u) * p.scale_variation / 100.0;
            let size = max(p.bullet_size * scale, 1e-3);
            var f = to / size;
            var turn = vec2<f32>(1.0, 0.0);
            if (p.random_rotation != 0u) {
                let t = sx_salted(key, salt + 5u) * 6.2831853;
                turn = vec2<f32>(cos(t), sin(t));
                f = vec2<f32>(f.x * turn.x - f.y * turn.y, f.x * turn.y + f.y * turn.x);
            }
            if (any(abs(f) > vec2<f32>(0.5 + 0.5 * pixel / size))) {
                continue;
            }
            let item = bb_bullet(f, turn, pixel / size);
            if (item.a <= 0.0) {
                continue;
            }
            let ord = sx_salted(key, salt + 6u);
            if (ord > orders.x) {
                fourth = third;
                third = second;
                second = top;
                top = item;
                orders = vec4<f32>(ord, orders.xyz);
            } else if (ord > orders.y) {
                fourth = third;
                third = second;
                second = item;
                orders = vec4<f32>(orders.x, ord, orders.yz);
            } else if (ord > orders.z) {
                fourth = third;
                third = item;
                orders = vec4<f32>(orders.xy, ord, orders.z);
            } else if (ord > orders.w) {
                fourth = item;
                orders.w = ord;
            }
        }
    }
    var acc = third + fourth * (1.0 - third.a);
    acc = second + acc * (1.0 - second.a);
    acc = top + acc * (1.0 - top.a);
    if (p.composite == 1u) {
        return acc;
    }
    let under = lumit_sample(uv);
    return acc + under * (1.0 - acc.a);
}

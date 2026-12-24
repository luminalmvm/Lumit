// Woodgrain: a plank cut along a tree, as Octane's Woodgrain. The growth
// rings are circles round the trunk; the plank cuts them at Plank depth from
// the trunk's middle, so they show as long stripes that widen into arches
// where the trunk wobbles. The ring noise roughens them, the grain adds fine
// streaks along the plank.

struct Params {
    /// @default(0.50, 0.27, 0.11, 1) Light wood
    light: vec4<f32>,
    /// @default(0.16, 0.065, 0.02, 1) Dark wood
    dark: vec4<f32>,
    /// @slider(2, 400) @default(24) @unit(px) Ring spacing
    ring_spacing: f32,
    /// @bounded(0, 100) @default(40) Ring sharpness
    sharpness: f32,
    /// @bounded(0, 100) @default(80) Ring intensity
    ring_intensity: f32,
    /// @bounded(0, 100) @default(30) Ring unevenness
    unevenness: f32,
    /// @bounded(0, 100) @default(20) Ring noise
    ring_noise: f32,
    /// @slider(4, 1000) @default(60) @unit(px) Ring noise size
    ring_noise_size: f32,
    /// @bounded(0, 100) @default(35) Graininess
    graininess: f32,
    /// @slider(1, 100) @default(3) @unit(px) Grain size
    grain_size: f32,
    /// @slider(0, 2000) @default(160) @unit(px) Plank depth
    depth: f32,
    /// @slider(0, 500) @default(60) @unit(px) Trunk wobble
    trunk_wobble: f32,
    /// @slider(20, 4000) @default(900) @unit(px) Trunk wobble length
    trunk_wobble_length: f32,
    /// @bounded(0, 100) @default(25) Angular wobble
    angular_wobble: f32,
    /// @dial @default(0) Rotation
    rotation: f32,
    /// @point @default(960, 540) Trunk centre
    centre: vec2<f32>,
    /// @seed Seed
    seed: u32,
    /// @choice("Inside layer", "Whole frame") @default("Inside layer") Paint
    paint: u32,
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
fn shade(uv: vec2<f32>) -> vec4<f32> {
    // x runs along the trunk, y across it.
    let q = sx_turn(lumit_px(uv), p.centre, p.rotation);
    let stretch = max(p.trunk_wobble_length, 1.0);
    let along = q.x / stretch;
    let sway_x = sx_perlin(vec2<f32>(along, 0.5), 1u) * p.trunk_wobble;
    let sway_y = sx_perlin(vec2<f32>(along, 7.5), 2u) * p.trunk_wobble;
    let cross = vec2<f32>(q.y + sway_x.x, p.depth + sway_y.x);
    let from_core = max(length(cross), 1e-3);
    let ang = atan2(cross.y, cross.x);
    let twist = sx_perlin(vec2<f32>(ang * 2.0, along * 3.0), 3u) * 0.15 * p.angular_wobble / 100.0;
    let spacing = max(p.ring_spacing, 1.0);
    var rings = from_core * (1.0 + twist.x) / spacing;
    // How fast rings pass, so each hard edge is smoothed over one pixel.
    let out = vec2<f32>(dot(cross, vec2<f32>(sway_x.y, sway_y.y)) / stretch, cross.x) / from_core;
    let spin = vec2<f32>(3.0 * twist.z / stretch * from_core, -2.0 * twist.y * cross.y / from_core);
    var slope = (out * (1.0 + twist.x) + spin) / spacing;
    let uneven = sx_perlin(vec2<f32>(rings * 0.15, 0.25), 4u) * p.unevenness / 100.0 * 2.0;
    rings += uneven.x;
    slope *= 1.0 + uneven.y * 0.15;
    let knots = max(p.ring_noise_size, 1.0);
    let rough = sx_fbm(q / knots, 3, 0.5, 5u) * p.ring_noise / 100.0;
    rings += rough.x;
    slope += rough.yz / knots;
    let w = max(length(slope) / max(lumit.comp_scale, 1e-3), 1e-6);
    let f = fract(rings);
    let sharp = mix(1.0, 8.0, p.sharpness / 100.0);
    let ends = clamp(0.5 - vec2<f32>(f, 1.0 - f) / w, vec2<f32>(0.0), vec2<f32>(0.5));
    let ring = pow(f, sharp) * (1.0 - ends.x - ends.y) + ends.x;
    var t = mix(ring, 1.0 / (sharp + 1.0), smoothstep(0.7, 1.4, w)) * p.ring_intensity / 100.0;
    let grain = max(p.grain_size, 0.5);
    let g = sx_fbm(q / vec2<f32>(grain * 40.0, grain), 2, 0.5, 6u).x;
    t = clamp(t + g * 0.5 * p.graininess / 100.0, 0.0, 1.0);
    let c = mix(lumit_premult(p.light), lumit_premult(p.dark), t);
    return sx_paint(c, uv);
}

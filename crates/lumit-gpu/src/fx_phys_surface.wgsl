struct PhysSurface {
    u: vec4<f32>,
    v: vec4<f32>,
    kind: u32,
    seed: u32,
    invert: u32,
    mode: u32,
    puddles: f32,
    black: f32,
    white: f32,
    floor: f32,
    mean: f32,
    pad0: f32,
    pad1: f32,
    pad2: f32,
}

@group(0) @binding(25) var<uniform> phys_surface: PhysSurface;
@group(0) @binding(27) var<storage, read_write> phys_surface_mean: array<f32>;

var<workgroup> phys_surface_sums: array<f32, 256>;

fn phys_surface_fbm(p: vec2<f32>, fp: f32, octaves: u32, salt: u32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var amp = 0.5;
    var freq = 1.0;
    for (var i = 0u; i < octaves; i = i + 1u) {
        let keep = clamp(1.0 / (freq * max(fp, 1e-6)) - 1.0, 0.0, 1.0);
        sum = sum + amp * keep * phys_noise_slope(vec3<f32>(p * freq, f32(i) * 7.31), salt + i * 0x9E3779B9u).x;
        norm = norm + amp;
        amp = amp * 0.5;
        freq = freq * 2.03;
    }
    return clamp(0.5 + 0.9 * sum / norm, 0.0, 1.0);
}

fn phys_surface_puddle(fp: f32, base: f32, hollow: f32) -> f32 {
    let s = phys_surface;
    if (s.puddles <= 0.0) {
        return base;
    }
    let level = 0.25 + 0.5 * s.puddles;
    let edge = max(fp * 2.0, 0.04);
    let wet = 1.0 - smoothstep(level, level + edge, hollow);
    let damp = 1.0 - smoothstep(level + edge, level + edge + 0.06, hollow);
    return mix(mix(base, base * 0.45, damp), 0.0, wet);
}

fn phys_surface_raw(p: vec2<f32>, fp: f32) -> f32 {
    let s = phys_surface;
    if (s.kind < 1u || s.kind > 5u) {
        return 1.0;
    }
    var n = vec3<f32>(0.0);
    for (var j = 0u; j < 3u; j = j + 1u) {
        var scale = select(select(select(select(2.0, 0.6, s.kind == 4u), 3.0, s.kind == 3u), 30.0, s.kind == 2u), 5.0, s.kind == 1u);
        var octaves = select(select(3u, 5u, s.kind == 3u), 4u, s.kind == 1u);
        var salt = s.seed;
        if (j == 1u) {
            if (s.kind != 2u) {
                continue;
            }
            scale = 2.0;
            octaves = 3u;
            salt = s.seed ^ 0x51ED270Bu;
        } else if (j == 2u) {
            if (s.kind > 2u || s.puddles <= 0.0) {
                continue;
            }
            scale = 0.7;
            octaves = 5u;
            salt = s.seed ^ 0x2C1B3C6Du;
        }
        let f = phys_surface_fbm(p * scale, fp * scale, octaves, salt);
        if (j == 0u) {
            n.x = f;
        } else if (j == 1u) {
            n.y = f;
        } else {
            n.z = f;
        }
    }
    switch (s.kind) {
        case 1u: {
            return phys_surface_puddle(fp, 0.35 + 0.5 * n.x, n.z);
        }
        case 2u: {
            return phys_surface_puddle(fp, 0.2 + 0.45 * n.x + 0.25 * n.y, n.z);
        }
        case 3u: {
            return 0.55 + 0.45 * n.x;
        }
        case 4u: {
            return 0.04 + 0.2 * n.x;
        }
        default: {
            let q = p * 4.0;
            let cell = floor(q);
            let f = q - cell;
            let gap = min(min(f.x, 1.0 - f.x), min(f.y, 1.0 - f.y));
            let width = max(fp * 4.0, 0.02);
            let grout = 1.0 - smoothstep(0.02, 0.02 + width, gap);
            let tile = phys_unit_float(phys_mix32((bitcast<u32>(i32(cell.x)) * 73856093u) ^ (bitcast<u32>(i32(cell.y)) * 19349663u) ^ s.seed));
            let face = 0.06 + 0.18 * tile + 0.1 * n.x;
            return mix(face, 1.0, grout);
        }
    }
}

fn phys_surface_at(x: vec3<f32>, fp: f32) -> f32 {
    let s = phys_surface;
    let p = vec2<f32>(phys_dot(x, s.u.xyz), phys_dot(x, s.v.xyz)) / s.u.w;
    var m = clamp((phys_surface_raw(p, fp / s.u.w) - s.black) / max(s.white - s.black, 0.001), 0.0, 1.0);
    if (s.invert != 0u) {
        m = 1.0 - m;
    }
    return m;
}

@compute @workgroup_size(256)
fn phys_surface_average(@builtin(local_invocation_index) lane: u32) {
    var sum = 0.0;
    for (var k = 0u; k < 16u; k = k + 1u) {
        let i = lane * 16u + k;
        let p = (vec2<f32>(f32(i % 64u), f32(i / 64u)) + 0.5) * (4.0 / 64.0) * phys_surface.u.w;
        sum = sum + phys_surface_at(p.x * phys_surface.u.xyz + p.y * phys_surface.v.xyz, 4.0 / 64.0 * phys_surface.u.w);
    }
    phys_surface_sums[lane] = sum;
    workgroupBarrier();
    for (var half = 128u; half > 0u; half = half >> 1u) {
        if (lane < half) {
            phys_surface_sums[lane] = phys_surface_sums[lane] + phys_surface_sums[lane + half];
        }
        workgroupBarrier();
    }
    if (lane == 0u) {
        phys_surface_mean[0] = phys_surface_sums[0] / 4096.0;
    }
}

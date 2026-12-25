const PHYS_DENSITY_TRIES: u32 = 16u;
const PS_SHAPE_TURN: u32 = 4u;
const PS_SHAPE_DEPTH: u32 = 5u;
const PS_SHAPE_SQUASH: u32 = 6u;
const PS_SHAPE_FILL: u32 = 8u;
const PS_SHAPE_DENSITY: u32 = 9u;

fn phys_turned(v: vec3<f32>) -> vec3<f32> {
    let a = phys_sf(PS_SHAPE_TURN);
    let s = sin(a);
    let k = cos(a);
    return vec3<f32>(v.x * k - v.y * s, v.x * s + v.y * k, v.z);
}

fn phys_spot(emitter: u32, c: vec3<f32>, axis: vec3<f32>, st: ptr<function, u32>) -> vec3<f32> {
    if (emitter == 1u) {
        let e1 = phys_perpendicular(axis);
        let th = phys_draw01(st) * PHYS_TAU;
        return phys_sf(PS_CIRCLE_RADIUS) * (e1 * cos(th) + cross(axis, e1) * sin(th)) + c;
    }
    if (emitter == 3u) {
        return phys_sf(PS_CIRCLE_RADIUS) * phys_random_direction(st) + c;
    }
    if (emitter == 2u) {
        let bx = phys_draw01(st);
        let by = phys_draw01(st);
        let bz = phys_draw01(st);
        return phys_dv(PD_BOX_EXTENT) * (vec3<f32>(bx, by, bz) - 0.5) + c;
    }
    return c;
}

fn phys_rim(size: vec3<f32>, st: ptr<function, u32>) -> vec2<f32> {
    let w = size.x;
    let h = size.y;
    let u = phys_draw01(st) * 2.0 * (w + h);
    if (u < w) {
        return vec2<f32>(u - w * 0.5, -h * 0.5);
    }
    if (u < w + h) {
        return vec2<f32>(w * 0.5, u - w - h * 0.5);
    }
    if (u < 2.0 * w + h) {
        return vec2<f32>(w * 0.5 - (u - w - h), h * 0.5);
    }
    return vec2<f32>(-w * 0.5, h * 0.5 - (u - 2.0 * w - h));
}

fn phys_shaped_at(emitter: u32, p: vec3<f32>, c: vec3<f32>, axis: vec3<f32>, st: ptr<function, u32>) -> vec3<f32> {
    if (emitter > 3u) {
        return p;
    }
    var off = p - c;
    let fill = phys_su(PS_SHAPE_FILL);
    if (emitter == 1u) {
        let e1 = phys_perpendicular(axis);
        let e2 = cross(axis, e1);
        var a = phys_dot(off, e1) * phys_sf(PS_SHAPE_SQUASH);
        var b = phys_dot(off, e2) * phys_sf(PS_SHAPE_SQUASH + 1u);
        if (fill == 1u) {
            let r = sqrt(phys_draw01(st));
            a = a * r;
            b = b * r;
        }
        off = e1 * a + e2 * b + axis * phys_dot(off, axis);
    } else if (emitter == 3u && fill == 1u) {
        off = off * exp2(log2(max(phys_draw01(st), 1e-6)) / 3.0);
    } else if (emitter == 2u && fill == 2u) {
        off = vec3<f32>(phys_rim(phys_dv(PD_BOX_EXTENT), st), off.z);
    }
    if (emitter <= 1u) {
        off.z = (phys_draw01(st) - 0.5) * phys_sf(PS_SHAPE_DEPTH) + off.z;
    }
    if (emitter == 1u || emitter == 2u) {
        off = phys_turned(off);
    }
    return off + c;
}

fn phys_density(p: vec3<f32>, f: f32) -> f32 {
    let mw = phys_map[0];
    let mh = phys_map[1];
    if (min(mw, mh) < 1u) {
        return 1.0;
    }
    if ((phys_map[2] & PHYS_MAP_EMPTY) != 0u) {
        return 0.0;
    }
    let o = (phys_map_v(20u) - phys_map_v(8u)) * f + phys_map_v(8u);
    let lx = phys_normalize((phys_map_v(24u) - phys_map_v(12u)) * f + phys_map_v(12u));
    let ly = phys_normalize((phys_map_v(28u) - phys_map_v(16u)) * f + phys_map_v(16u));
    let lw = (phys_map_f(23u) - phys_map_f(11u)) * f + phys_map_f(11u);
    let lh = (phys_map_f(27u) - phys_map_f(15u)) * f + phys_map_f(15u);
    let d = p - o;
    let x = phys_dot(d, lx) / max(lw, 1e-6);
    let y = phys_dot(d, ly) / max(lh, 1e-6);
    if (x < 0.0 || x >= 1.0 || y < 0.0 || y >= 1.0) {
        return 0.0;
    }
    let col = min(u32(x * f32(mw)), mw - 1u);
    let row = min(u32(y * f32(mh)), mh - 1u);
    return f32(phys_map[PHYS_MAP_CDF + mw * mh + row * mw + col] >> 24u) / 255.0;
}

fn phys_shuffled(i: u32, n: u32, seed: u32) -> u32 {
    let bits = 32u - countLeadingZeros(n - 1u);
    let mask = (1u << bits) - 1u;
    let s = max(bits / 2u, 1u);
    var x = i;
    loop {
        var k = seed;
        for (var r = 0u; r < 4u; r++) {
            k = phys_mix32(k + 0x9E3779B9u);
            x = (x * (k | 1u) + (k >> 7u)) & mask;
            x = x ^ (x >> s);
        }
        if (x < n) {
            break;
        }
    }
    return x;
}

fn phys_grid_point(id: u32) -> vec3<f32> {
    let points = vec3<u32>(phys_su(PS_GRID_POINTS), phys_su(PS_GRID_POINTS + 1u), phys_su(PS_GRID_POINTS + 2u));
    let n = points.x * points.y * points.z;
    let i = phys_shuffled(id % n, n, phys_du(PD_SEED_HASH));
    let cell = vec3<u32>(i % points.x, (i / points.x) % points.y, i / points.x / points.y);
    let steps = max(points, vec3<u32>(2u)) - 1u;
    return phys_dv(PD_BOX_EXTENT) * (vec3<f32>(cell) / vec3<f32>(steps) - 0.5);
}

fn phys_reshape(
    emitter: u32,
    id: u32,
    c: vec3<f32>,
    axis: vec3<f32>,
    f: f32,
    pos: ptr<function, vec3<f32>>,
    dir: ptr<function, vec3<f32>>,
    dead: ptr<function, bool>,
    st: ptr<function, u32>,
) {
    var p = phys_shaped_at(emitter, *pos, c, axis, st);
    if (emitter == 9u) {
        p = phys_turned(phys_grid_point(id)) + c;
    }
    if (phys_su(PS_SHAPE_DENSITY) != 0u && emitter != 5u) {
        let tries = select(1u, PHYS_DENSITY_TRIES, emitter <= 3u);
        var kept = phys_draw01(st) < phys_density(p, f);
        for (var k = 1u; k < tries && !kept; k++) {
            p = phys_shaped_at(emitter, phys_spot(emitter, c, axis, st), c, axis, st);
            kept = phys_draw01(st) < phys_density(p, f);
        }
        *dead = *dead || !kept;
    }
    *pos = p;
    if (emitter == 1u) {
        *dir = phys_turned(*dir);
    }
}

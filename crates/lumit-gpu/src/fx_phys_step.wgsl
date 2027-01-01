override PHYS_EVENTS: bool = true;
override PHYS_CONVERGE: bool = true;
override PHYS_FLIGHT: bool = true;
override PHYS_FORCES: bool = true;

struct PhysPass {
    dt: f32,
    t0: f32,
    h0: f32,
    turns: u32,
    coarse_len: f32,
    coarse_step: f32,
    cap: u32,
    blocks: u32,
    first: u32,
    count: u32,
    base: u32,
    births: u32,
    offset: f32,
    span: f32,
    seed: u32,
    pose_dt: f32,
    from_pos: vec4<f32>,
    from_dir: vec4<f32>,
    from_axis: vec4<f32>,
    from_end: vec4<f32>,
    to_pos: vec4<f32>,
    to_dir: vec4<f32>,
    to_axis: vec4<f32>,
    to_end: vec4<f32>,
    kids: u32,
    room: u32,
    kid_cap: u32,
    hist: u32,
    grid: vec4<f32>,
    cells: vec4<u32>,
    feel: vec4<f32>,
};

struct PhysCollider {
    o: vec3<f32>,
    w: f32,
    u: vec3<f32>,
    h: f32,
    v: vec3<f32>,
    flags: u32,
    n: vec3<f32>,
    moving: u32,
    d_o: vec3<f32>,
    mask_at: u32,
    d_u: vec3<f32>,
    mask_w: u32,
    d_v: vec3<f32>,
    mask_h: u32,
};

struct PhysColliders {
    count: u32,
    moving: u32,
    pad0: u32,
    pad1: u32,
    list: array<PhysCollider, 8>,
};

struct PhysHit {
    found: bool,
    t: f32,
    at: vec3<f32>,
    n: vec3<f32>,
    w: vec3<f32>,
};

struct PhysFelt {
    air: vec3<f32>,
    grip: f32,
    accel: vec3<f32>,
    brake: f32,
};

const PHYS_SKIP: u32 = 0x20000u;
const PHYS_EMBER: u32 = 0x4000u;
const PHYS_RESTING: u32 = 0x100u;
const PHYS_LEAVE_REST: u32 = 0xFFFFC2FFu;
const PHYS_SLACK: f32 = 1e-7;
const PHYS_AIR_VISCOSITY: f32 = 1.81e-5;
const PHYS_STEFAN: f32 = 5.67037404e-8;
const PHYS_LOG2_E_STEP: f32 = 1.44269502;
const PHYS_OUTSIDE: f32 = 100000.0;
const PHYS_DETAIL_SALT: u32 = 13859345u;
const PHYS_MASK_ROW: u32 = 4096u;

@group(0) @binding(0) var<uniform> ps: PhysPass;
@group(0) @binding(1) var<uniform> phys_s: array<vec4<u32>, PHYS_SETTINGS_VEC4S>;
@group(0) @binding(2) var<uniform> phys_d: array<vec4<u32>, PHYS_DERIVED_VEC4S>;
@group(0) @binding(3) var<storage, read> state_in: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read_write> state_out: array<vec4<u32>>;
@group(0) @binding(6) var<uniform> phys_forces: PhysForces;
@group(0) @binding(7) var<uniform> phys_air: PhysAir;
@group(0) @binding(8) var<uniform> phys_hits: PhysColliders;
@group(0) @binding(9) var phys_masks: texture_2d<u32>;
@group(0) @binding(13) var<storage, read> phys_cells: array<vec4<f32>>;
@group(0) @binding(14) var<storage, read_write> phys_deposit: array<atomic<u32>>;
@group(0) @binding(5) var<storage, read_write> phys_kid_counts: array<u32>;
@group(0) @binding(10) var<storage, read_write> phys_kids: array<vec4<u32>>;
@group(0) @binding(11) var<storage, read_write> phys_kid_keys: array<vec2<u32>>;
@group(0) @binding(12) var<storage, read_write> phys_head: array<atomic<u32>>;

fn phys_collider(i: u32) -> PhysCollider {
    switch i {
        case 0u: { return phys_hits.list[0u]; }
        case 1u: { return phys_hits.list[1u]; }
        case 2u: { return phys_hits.list[2u]; }
        case 3u: { return phys_hits.list[3u]; }
        case 4u: { return phys_hits.list[4u]; }
        case 5u: { return phys_hits.list[5u]; }
        case 6u: { return phys_hits.list[6u]; }
        case 7u: { return phys_hits.list[7u]; }
        default: { return PhysCollider(); }
    }
}

fn phys_su(i: u32) -> u32 {
    return phys_s[i >> 2u][i & 3u];
}

fn phys_sf(i: u32) -> f32 {
    return bitcast<f32>(phys_su(i));
}

fn phys_si(i: u32) -> i32 {
    return bitcast<i32>(phys_su(i));
}

fn phys_du(i: u32) -> u32 {
    return phys_d[i >> 2u][i & 3u];
}

fn phys_df(i: u32) -> f32 {
    return bitcast<f32>(phys_du(i));
}

fn phys_dv(i: u32) -> vec3<f32> {
    return vec3<f32>(phys_df(i), phys_df(i + 1u), phys_df(i + 2u));
}

fn phys_f3(a: u32, b: u32, c: u32) -> vec3<f32> {
    return vec3<f32>(bitcast<f32>(a), bitcast<f32>(b), bitcast<f32>(c));
}

fn phys_finite(x: f32) -> bool {
    return (bitcast<u32>(x) & 0x7f800000u) != 0x7f800000u;
}

fn phys_felt(p: vec3<f32>, t: f32, age: f32, entered: f32) -> PhysFelt {
    let amp = phys_turb_amp(phys_air, age, entered);
    let push = phys_air_speed(phys_air, ps.to_pos.xyz, ps.to_axis.xyz, p, t, amp, PHYS_FORCES);
    if (!PHYS_FORCES || phys_forces.head.x == 0u) {
        return PhysFelt(push.air, push.grip, vec3<f32>(0.0), 0.0);
    }
    return PhysFelt(push.air, push.grip, phys_force_speedup(p), phys_force_drag(p));
}

fn phys_killed(p: vec3<f32>) -> bool {
    return PHYS_FORCES && phys_forces.head.x != 0u && phys_force_removes(p);
}

fn phys_mask_byte(b: u32) -> f32 {
    return f32(textureLoad(phys_masks, vec2<u32>(b % PHYS_MASK_ROW, b / PHYS_MASK_ROW), 0).x);
}

fn phys_bspline(t: f32) -> vec3<f32> {
    let a = 1.5 - t;
    let b = t - 1.0;
    let c = t - 0.5;
    return vec3<f32>(0.5 * (a * a), 0.75 - b * b, 0.5 * (c * c));
}

struct PhysTaps {
    at: vec3<i32>,
    rows: array<mat3x3<f32>, 9>,
};

fn phys_tap_row(b: vec3<i32>, j: i32, k: i32) -> mat3x3<f32> {
    let n = vec3<i32>(ps.cells.xyz);
    let y = clamp(b.y + j, 0, n.y - 1);
    let z = clamp(b.z + k, 0, n.z - 1);
    let row = (z * n.y + y) * n.x;
    let x = clamp(b.x + vec3<i32>(0, 1, 2), vec3<i32>(0), vec3<i32>(n.x - 1));
    return mat3x3<f32>(
        phys_cells[u32(row + x.x)].xyz,
        phys_cells[u32(row + x.y)].xyz,
        phys_cells[u32(row + x.z)].xyz,
    );
}

fn phys_grid_speed(p: vec3<f32>, taps: ptr<function, PhysTaps>) -> vec3<f32> {
    let n = vec3<i32>(ps.cells.xyz);
    let g = (p - ps.grid.xyz) * ps.grid.w - 0.5;
    let edge = min(g, vec3<f32>(n - 1) - g);
    let e = min(edge.x, min(edge.y, edge.z));
    if (!(e > 0.0)) {
        return vec3<f32>(0.0);
    }
    let base = floor(g - 0.5);
    let t = g - base;
    let wx = phys_bspline(t.x);
    let wy = phys_bspline(t.y);
    let wz = phys_bspline(t.z);
    let b = vec3<i32>(base);
    if (any(b != (*taps).at)) {
        (*taps).at = b;
        for (var r = 0; r < 9; r++) {
            (*taps).rows[r] = phys_tap_row(b, r % 3, r / 3);
        }
    }
    var sum = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        for (var j = 0; j < 3; j++) {
            for (var i = 0; i < 3; i++) {
                sum = (wx[i] * wy[j] * wz[k]) * (*taps).rows[k * 3 + j][i] + sum;
            }
        }
    }
    return sum * min(e * 0.5, 1.0);
}

fn phys_lay(p: vec3<f32>, q: f32, m: vec3<f32>) {
    let g = (p - ps.grid.xyz) * ps.grid.w;
    if (!(all(g >= vec3<f32>(0.0)) && all(g < vec3<f32>(ps.cells.xyz)))) {
        return;
    }
    if (!phys_finite(m.z + (m.y + (q + m.x)))) {
        return;
    }
    let c = vec3<u32>(g);
    let at = ((c.z * ps.cells.y + c.y) * ps.cells.x + c.x) * 8u;
    phys_limb_add(at, phys_limbs(q * 16777216.0));
    phys_limb_add(at + 2u, phys_limbs(m.x * 1099511627776.0));
    phys_limb_add(at + 4u, phys_limbs(m.y * 1099511627776.0));
    phys_limb_add(at + 6u, phys_limbs(m.z * 1099511627776.0));
}

fn phys_solid(c: PhysCollider, s: f32, t: f32) -> bool {
    let mw = i32(c.mask_w);
    let mh = i32(c.mask_h);
    if (min(mw, mh) < 1) {
        return true;
    }
    let x = s * f32(mw) - 0.5;
    let y = t * f32(mh) - 0.5;
    let i = i32(floor(x));
    let j = i32(floor(y));
    let fx = x - f32(i);
    let fy = y - f32(j);
    let i1 = u32(min(max(i, -1) + 1, mw - 1));
    let i0 = u32(min(max(i, 0), mw - 1));
    let r0 = c.mask_at + u32(min(max(j, 0), mh - 1) * mw);
    let r1 = c.mask_at + u32(min(max(j, -1) + 1, mh - 1) * mw);
    let gx = 1.0 - fx;
    let row0 = gx * phys_mask_byte(r0 + i0) + fx * phys_mask_byte(r0 + i1);
    let row1 = gx * phys_mask_byte(r1 + i0) + fx * phys_mask_byte(r1 + i1);
    return ((1.0 - fy) * row0 + fy * row1) * 0.00392156886 > 0.5;
}

fn phys_on(c: PhysCollider, q: vec3<f32>, o: vec3<f32>, u: vec3<f32>, v: vec3<f32>) -> vec2<f32> {
    let r = q - o;
    return vec2<f32>(phys_dot(r, u) / c.w, phys_dot(r, v) / c.h);
}

fn phys_inside(c: PhysCollider, st: vec2<f32>) -> bool {
    return st.x >= 0.0 && st.x <= 1.0 && st.y >= 0.0 && st.y <= 1.0 && phys_solid(c, st.x, st.y);
}

fn phys_cross_still(c: PhysCollider, p0: vec3<f32>, p1: vec3<f32>) -> PhysHit {
    var hit = PhysHit(false, 1.0, p1, c.n, vec3<f32>(0.0));
    let s0 = phys_dot(p0 - c.o, c.n);
    let s1 = phys_dot(p1 - c.o, c.n);
    if ((s0 > 0.0) != (s1 <= 0.0) || abs(s0 - s1) < 1e-12) {
        return hit;
    }
    let t = s0 / (s0 - s1);
    let q = (p1 - p0) * t + p0;
    if (!phys_inside(c, phys_on(c, q, c.o, c.u, c.v))) {
        return hit;
    }
    hit.found = true;
    hit.t = t;
    hit.at = q;
    hit.n = select(-c.n, c.n, s0 > 0.0);
    return hit;
}

fn phys_cross_moving(c: PhysCollider, p0: vec3<f32>, p1: vec3<f32>, tau: f32, h: f32) -> PhysHit {
    var hit = PhysHit(false, 1.0, p1, c.n, vec3<f32>(0.0));
    let o = tau * c.d_o + c.o;
    let u = phys_normalize(tau * c.d_u + c.u);
    let v = phys_normalize(tau * c.d_v + c.v);
    let n = phys_normalize(cross(u, v));
    let rel = p0 - o;
    let a = phys_dot(rel, u);
    let b = phys_dot(rel, v);
    let w0 = b * c.d_v + (a * c.d_u + c.d_o);
    let q1 = p1 - h * w0;
    let s0 = phys_dot(rel, n);
    let s1 = phys_dot(q1 - o, n);
    if ((s0 > 0.0) != (s1 <= 0.0) || abs(s0 - s1) < 1e-12) {
        return hit;
    }
    let t = s0 / (s0 - s1);
    let q = (q1 - p0) * t + p0;
    let st = phys_on(c, q, o, u, v);
    if (!phys_inside(c, st)) {
        return hit;
    }
    hit.w = (st.y * c.h) * c.d_v + ((st.x * c.w) * c.d_u + c.d_o);
    hit.found = true;
    hit.t = t;
    hit.at = (h * t) * hit.w + q;
    hit.n = select(-n, n, s0 > 0.0);
    return hit;
}

struct PhysKid {
    pos: vec3<f32>,
    vel: vec3<f32>,
    temp: f32,
    flame: f32,
    diam: f32,
    burn: f32,
    fuse: f32,
    age: f32,
    clock: f32,
    seed: u32,
    rng: u32,
    flags: u32,
};

fn phys_push(parent: u32, ord: u32, k: PhysKid) {
    let r = atomicAdd(&phys_head[0], 1u);
    if (r >= ps.kid_cap) {
        return;
    }
    let at = r * 4u;
    phys_kids[at] = vec4<u32>(bitcast<u32>(k.pos.x), bitcast<u32>(k.pos.y), bitcast<u32>(k.pos.z), bitcast<u32>(k.vel.x));
    phys_kids[at + 1u] = vec4<u32>(bitcast<u32>(k.vel.y), bitcast<u32>(k.vel.z), bitcast<u32>(k.temp), bitcast<u32>(k.flame));
    phys_kids[at + 2u] = vec4<u32>(bitcast<u32>(k.diam), bitcast<u32>(k.burn), bitcast<u32>(k.fuse), bitcast<u32>(k.age));
    phys_kids[at + 3u] = vec4<u32>(bitcast<u32>(k.clock), k.seed, k.rng, k.flags);
    phys_kid_keys[r] = vec2<u32>(parent, ord);
}

fn phys_cbrt_of_inverse(n: i32) -> f32 {
    let x = 1.0 / f32(n);
    let ax = abs(x);
    let c = exp2(log2(ax) * 0.333333343);
    let xx = x + x;
    if (xx == x) {
        return xx;
    }
    return ((1.0 / (c * c)) * -ax + c) * -0.333333343 + c;
}

fn phys_rand_dir(r: ptr<function, u32>) -> vec3<f32> {
    *r = phys_mix32(*r);
    let z = phys_unit_float(*r) * 2.0 - 1.0;
    *r = phys_mix32(*r);
    let phi = phys_unit_float(*r) * PHYS_TAU;
    let s = sqrt(max(1.0 - z * z, 0.0));
    return vec3<f32>(s * cos(phi), s * sin(phi), z);
}

const PHYS_EV_CONTACT: u32 = 1u;
const PHYS_EV_DEATH: u32 = 2u;
const PHYS_EV_AGE: u32 = 3u;
const phys_ev_salt: array<u32, 6> = array<u32, 6>(1799599962u, 1799591019u, 1799615864u, 3599191429u, 3599199924u, 3599175591u);

fn phys_events(kind: u32, parent: u32, born: ptr<function, u32>, flags: u32, id: u32, ages: vec2<f32>, k: PhysKid) {
    let g = flags & 255u;
    if (!PHYS_EVENTS || g > 3u) {
        return;
    }
    var ns = vec2<i32>(0);
    for (var slot = 0u; slot < 2u; slot++) {
        let w = select(PS_EVENT_ON, PS_EVENT2_ON, slot == 1u);
        if (phys_su(w) != kind || ((flags >> (15u + slot)) & 1u) != 0u) {
            continue;
        }
        let ev_age = phys_sf(w + 1u);
        if (kind == PHYS_EV_AGE && (ages.x >= ev_age || ages.y < ev_age)) {
            continue;
        }
        let count = phys_sf(w + 2u);
        let c = phys_mix32(phys_mix32(id ^ phys_ev_salt[slot * 3u + kind - 1u]));
        let n = clamp(i32(trunc(count)) + select(0, 1, phys_unit_float(c) < count - floor(count)), 0, 64);
        if (slot == 0u) {
            ns.x = n;
        } else {
            ns.y = n;
        }
    }
    for (var j = 0; j < ns.x + ns.y; j++) {
        let slot = select(0u, 1u, j >= ns.x);
        let i = select(j, j - ns.x, slot == 1u);
        let w = select(PS_EVENT_ON, PS_EVENT2_ON, slot == 1u);
        let speed = phys_sf(w + 3u);
        let inherit = phys_sf(w + 4u);
        let size = phys_sf(w + 5u);
        let heat = phys_sf(w + 6u);
        let ta = phys_sf(PS_ATMOS_KELVIN);
        let cs = phys_mix32(((id * 739982445u + (slot + 1u) * 695872825u) + 131u * kind) + u32(i));
        var r = phys_mix32(cs ^ phys_du(PD_SEED_HASH));
        let dir = phys_rand_dir(&r);
        r = phys_mix32(r);
        let spd = speed * (phys_unit_float(r) * 0.6 + 0.4);
        r = phys_mix32(r);
        var burn = 0.0;
        if (k.burn > 0.0) {
            r = phys_mix32(r);
            burn = k.burn * (phys_unit_float(r) * 0.4 + 0.4);
        } else if (heat > 0.0) {
            r = phys_mix32(r);
            burn = phys_unit_float(r) * (phys_sf(PS_BURN_SECS) * 0.3);
        }
        let mark = select(0x8001u, 0x10001u, slot == 1u);
        let keep = select(0xFFFD4200u, 0xFFFCC200u, slot == 1u);
        let kid = PhysKid(
            k.pos,
            dir * spd + k.vel * inherit,
            max(ta, k.temp + heat),
            max(ta, heat * 0.5 + k.flame),
            max((k.diam * size) * (phys_unit_float(r) * 0.6 + 0.7), 5e-6),
            burn,
            0.0,
            0.0,
            k.clock,
            cs,
            r,
            (g | (flags & keep)) + mark,
        );
        phys_push(parent, *born, kid);
        *born = *born + 1u;
    }
}

fn phys_converge(a: f32, life: f32, off0: vec3<f32>, goal: vec3<f32>, phase: f32, now: f32) -> vec3<f32> {
    let up = phys_dv(PD_UP);
    let s = min(a / max(life, 0.001), 1.0);
    let w = (1.0 - s) * (1.0 - s);
    var off = off0;
    let swirl = phys_sf(PS_HOMING_SPIRAL);
    if (swirl != 0.0) {
        let t = w * (swirl * PHYS_TAU);
        let c = cos(t);
        let k = (1.0 - c) * phys_dot(off0, up);
        off = up * k + (off0 * c + phys_cross(up, off0) * sin(t));
    }
    let l = sqrt(phys_dot(off, off));
    var n = vec3<f32>(0.0);
    if (l > 0.0) {
        n = off * (1.0 / l);
    }
    let wob = sin(s * 3.76991153 + phase) * (w * (l * 0.15));
    var p = phys_cross(n, up) * wob + (off * w + goal);
    var orbit = phys_sf(PS_HOMING_TURNS);
    let start = phys_sf(PS_HOMING_ORBIT_START);
    let turb = phys_sf(PS_HOMING_WANDER);
    if (orbit == 0.0 && start == 1.0 && turb == 0.0) {
        return p;
    }
    let centre = ps.to_pos.xyz;
    let axis = ps.to_axis.xyz;
    let d = (p - centre) * ((1.0 - w) * (1.0 - start) + start);
    let orbit_var = phys_sf(PS_HOMING_ORBIT_JITTER);
    if (orbit_var > 0.0) {
        let m = goal * 1.3;
        let q = vec3<f32>(
            m.z * 0.593457 + (m.x * 0.492625 + m.y * -0.636498),
            m.z * -0.004012 + (m.x * 0.792613 + m.y * 0.609712),
            m.z * 0.804856 + (m.y * 0.472358 + m.x * -0.359284),
        );
        let g = phys_noise_slope(q, phys_mix32(phys_su(PS_SEED)) ^ 0xA8BEA121u).x;
        orbit = orbit * ((orbit_var * 1.6) * g + 1.0);
    }
    let t = w * (orbit * -PHYS_TAU);
    let c = cos(t);
    let k = phys_dot(axis, d) * (1.0 - c);
    p = centre + (axis * k + (d * c + phys_cross(axis, d) * sin(t)));
    let octaves = phys_si(PS_CHURN_DETAIL);
    if (turb > 0.0 && octaves >= 1) {
        var inv = 1.0 / phys_sf(PS_CHURN_SIZE);
        var amp = 1.0;
        for (var o = 0; o < min(octaves, 5); o++) {
            let cn = phys_curl_field(p * inv, (f32(o) + 1.0) * (now * phys_sf(PS_CHURN_EVOLVE)), phys_du(PD_SEED_HASH) ^ (u32(o) * 977u + 11418u));
            p = ((1.0 - w) * (w * (turb * 4.0))) * amp * cn + p;
            inv = inv * 2.3;
            amp = amp * phys_sf(PS_CHURN_ROUGHNESS);
        }
    }
    return p;
}

fn phys_load(i: u32) -> vec4<u32> {
    if (ps.kids != 0u) {
        return state_out[i];
    }
    return state_in[i];
}

fn phys_life(id: u32, cold: bool, born: f32) -> f32 {
    var life = phys_sf(PS_LIFE);
    if (cold) {
        var s = phys_mix32(phys_mix32(id ^ 1757159915u) ^ 1327217884u);
        let u1 = phys_unit_float(s);
        s = phys_mix32(s);
        let u2 = phys_unit_float(s);
        let g = sqrt((log2(max(u1, 1e-7)) * PHYS_LN_2) * -2.0) * cos(u2 * PHYS_TAU);
        let sigma = phys_sf(PS_LIFE_JITTER);
        life = life * min(exp2((g * sigma + sigma * (sigma * -0.5)) * PHYS_LOG2_E_STEP), 3.0);
    }
    let grow = phys_sf(PS_BALL_GROW);
    if (grow > 0.0 && phys_su(PS_SHAPE) == 3u) {
        let gg = min(max((born - phys_df(PD_EMIT_ON)) / grow, 0.0), 1.0);
        life = life * (gg * (gg * 0.92) + 0.08);
    }
    return life;
}

@compute @workgroup_size(64)
fn phys_step(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let tid = (wid.y * 65535u + wid.x) * 64u + lid;
    var slot = 0u;
    if (ps.kids == 0u) {
        if (tid >= ps.count) {
            return;
        }
        slot = ps.first + tid;
        if (slot >= state_in[0].y) {
            return;
        }
    } else {
        if (tid >= atomicLoad(&phys_head[3])) {
            return;
        }
        slot = atomicLoad(&phys_head[2]) + tid;
    }
    let parent = select(slot, tid, ps.kids != 0u);
    let at = 1u + slot * 4u;
    let a = phys_load(at);
    let b = phys_load(at + 1u);
    let c = phys_load(at + 2u);
    let d = phys_load(at + 3u);
    var flags = d.w;
    if ((flags & PHYS_SKIP) != 0u) {
        state_out[at + 3u] = d;
        phys_kid_counts[parent] = 0u;
        return;
    }
    var born = 0u;
    var pos = phys_f3(a.x, a.y, a.z);
    var vel = phys_f3(a.w, b.x, b.y);
    var temp = bitcast<f32>(b.z);
    let flame = bitcast<f32>(b.w);
    let diam = bitcast<f32>(c.x);
    var burn = bitcast<f32>(c.y);
    var fuse = bitcast<f32>(c.z);
    var age = bitcast<f32>(c.w);
    var clock = bitcast<f32>(d.x);
    let entered = bitcast<f32>(d.x) + ps.t0;

    let mode = phys_su(PS_GLOW_KIND);
    let cold = mode == 2u || (mode == 1u && (flags & PHYS_EMBER) == 0u);
    let gen0 = flags & 255u;
    let gen_k = gen0 + 1u;
    let id = d.y;
    let seed_sys = phys_du(PD_SEED_HASH);
    var rng = d.z;
    let rho = phys_sf(PS_GRAIN_DENSITY);
    let rho_air = phys_sf(PS_ATMOS_DENSITY);
    let drag_scale = phys_sf(PS_DRAG_SCALE);
    let kcool = (6.0 / (diam * (rho * phys_sf(PS_SPECIFIC_HEAT)))) * phys_sf(PS_COOL_RATE);
    let ta = phys_sf(PS_ATMOS_KELVIN);
    let ta4 = ta * (ta * (ta * ta));
    let es = phys_sf(PS_EMISSIVITY) * PHYS_STEFAN;
    let contact_cooling = phys_sf(PS_CONTACT_COOLING);
    let burn_out_kelvin = phys_sf(PS_BURN_OUT_KELVIN);
    let floor_on = phys_su(PS_FLOOR_ON) != 0u;
    let floor_height = phys_sf(PS_FLOOR_HEIGHT);
    let friction = phys_sf(PS_GRIP);
    let bounce = phys_sf(PS_BOUNCINESS);
    let bounce_jitter = phys_sf(PS_BOUNCE_JITTER);
    let roughness = phys_sf(PS_SCUFF);
    let splash = phys_sf(PS_SHATTER);
    let grain_trail_rate = phys_sf(PS_GRAIN_TRAIL_RATE);
    let gravity_len = phys_df(PD_GRAVITY_LEN);
    let up = phys_dv(PD_UP);
    let gravity = phys_dv(PD_GRAVITY);
    var life = phys_life(d.y, cold, (clock + ps.t0) - age);
    var own_life = select(phys_sf(PS_EVENT_LIFE), phys_sf(PS_EVENT2_LIFE), (flags & 0x10000u) != 0u);
    if ((flags & 512u) != 0u) {
        own_life = phys_sf(PS_GRAIN_TRAIL_LIFE);
    }
    if ((flags & 0x18200u) != 0u && own_life > 0.0) {
        life = own_life * (life / max(phys_sf(PS_LIFE), 1e-6));
    }

    let converging = PHYS_CONVERGE && cold && phys_su(PS_HOMING) != 0u;
    let flakes = phys_su(PS_DRAWN_AS) != 0u;
    let lifted = PHYS_FLIGHT && flakes && cold && phys_su(PS_FLAKE_FLIGHT) != 0u;
    let drifting = flakes && !lifted && phys_su(PS_FLAKE_TURN) == 0u;
    var plate_n = b.w;
    var plate_om = c.z;
    let phase = f32(phys_mix32(id ^ 1757159915u) & 255u);
    var alive = true;
    var detail = vec3<f32>(0.0);
    var ticks = 0u;
    var mom = vec3<f32>(0.0);
    var warmth = 0.0;
    var trace = phys_trace_open();
    var done = false;
    var taps: PhysTaps;
    taps.at = vec3<i32>(-2147483647);
    var last = 0u;
    var last_kid = PhysKid(vec3<f32>(0.0), vec3<f32>(0.0), 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0u, 0u, 0u);
    if (clock < ps.dt - PHYS_SLACK) {
        var turns = i32(ps.turns);
        loop {
            phys_trace_flush(&trace);
            if (done) {
                break;
            }
            if (turns < 1) {
                alive = false;
                break;
            }
            let rem = ps.dt - clock;
            var h = min(ps.h0, rem);
            if (cold && ps.coarse_step > ps.h0) {
                var dist = ps.coarse_len;
                if (floor_on) {
                    dist = min(dist, max(phys_dot(pos, up) - floor_height, 0.0));
                }
                let speed = sqrt(vel.z * vel.z + (vel.y * vel.y + vel.x * vel.x));
                h = min(max(ps.h0, min(min(ps.coarse_step, life * 0.05), (dist * 0.5) / max(speed, 1e-6))), rem);
            }
            if (converging) {
                let a1 = age + h;
                let was = pos;
                pos = phys_converge(a1, life, vel, vec3<f32>(temp, flame, burn), phase, (a1 - age) + (clock + ps.t0));
                phys_trace_path(&trace, was, pos, clock, h, age, life, temp, diam, id, flags, burn > 0.0);
                clock = clock + h;
                age = a1;
                turns = turns - 1;
                if (a1 > life || phys_killed(pos)) {
                    alive = false;
                    done = true;
                    continue;
                }
                if (clock >= ps.dt - PHYS_SLACK) {
                    done = true;
                    continue;
                }
                continue;
            }
            let resting = (flags & PHYS_RESTING) != 0u;
            var felt = PhysFelt(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0);
            if (!resting) {
                felt = phys_felt(pos, clock + ps.t0, age, entered);
                if (ps.cells.w != 0u) {
                    let ug = phys_grid_speed(pos, &taps);
                    felt.air = felt.air + ug;
                    if (ps.feel.x > 0.0) {
                        let s = sqrt(phys_dot(ug, ug));
                        if ((ticks & 3u) == 0u) {
                            let k = ps.feel.y;
                            detail = phys_curl_field(pos * k, ((clock + ps.t0) * ((s * 0.6) * k + 0.5)) * 0.25, seed_sys ^ PHYS_DETAIL_SALT);
                        }
                        felt.air = detail * (s * ps.feel.x) + felt.air;
                    }
                    ticks = ticks + 1u;
                }
                if (drifting) {
                    felt.air = felt.air + phys_plate_at(id, h * 0.5 + age, up, phys_sf(PS_FLAKE_SPIN), phys_sf(PS_FLAKE_FLUTTER), phys_sf(PS_FLAKE_TUMBLE), phys_sf(PS_FLAKE_GLIDE)).drift;
                }
                if (phys_behaves()) {
                    felt.air = phys_flock_air(pos, vel, felt.air);
                }
            }
            let w = vel - felt.air;
            let wl = sqrt(phys_dot(w, w));
            let re = max((diam * (wl * rho_air)) / PHYS_AIR_VISCOSITY, 1e-4);
            let lre = log2(re);
            let cd = (24.0 / re) * (exp2(lre * 0.687) * 0.15 + 1.0) + 0.42 / (exp2(lre * -1.16) * 42500.0 + 1.0);
            let k = (wl * ((cd * (rho_air * 0.75)) / (diam * rho))) * drag_scale;
            var v1 = vec3<f32>(0.0);
            var x1 = pos;
            if (!resting && lifted) {
                var n = vec3<f32>(0.0);
                var om = vec3<f32>(0.0);
                if ((plate_om & 0x80000000u) != 0u) {
                    n = phys_unfold_normal(plate_n);
                    om = phys_spin_unpack(plate_om, n);
                } else {
                    let pl = phys_plate_at(id, age, up, phys_sf(PS_FLAKE_SPIN), phys_sf(PS_FLAKE_FLUTTER), phys_sf(PS_FLAKE_TUMBLE), phys_sf(PS_FLAKE_GLIDE));
                    n = phys_normalize(cross(pl.ta, pl.tb));
                }
                let fl = phys_plate_flight(n, om, diam, vel, felt.air, gravity + felt.accel, felt.brake, h, rho_air, phys_sf(PS_FLAKE_WEIGHT));
                v1 = fl.v;
                x1 = h * v1 + pos;
                plate_n = fl.n;
                plate_om = fl.om;
                if (ps.cells.w != 0u) {
                    mom = fl.push + mom;
                }
            } else if (!resting) {
                let kk = felt.grip + k;
                let inv = 1.0 / (h * (kk + felt.brake) + 1.0);
                v1 = inv * (h * (felt.air * kk + (gravity + felt.accel)) + vel);
                x1 = h * v1 + pos;
                if (ps.cells.w != 0u) {
                    mom = (diam * (diam * (diam * ((rho * (h * k)) * 0.52359879)))) * (v1 - felt.air) + mom;
                }
            } else {
                let on = (flags >> 10u) & 15u;
                let valid = on != 0u && on <= phys_hits.count;
                var n = up;
                if (valid) {
                    n = phys_collider(on - 1u).n;
                    if (phys_dot(n, up) < 0.0) {
                        n = -n;
                    }
                }
                let vt = vel - n * phys_dot(vel, n);
                let l = sqrt(phys_dot(vt, vt));
                let slow = h * ((friction + friction) * gravity_len);
                if (l > slow) {
                    v1 = vt * (1.0 - slow / l);
                }
                x1 = h * v1 + pos;
                if (valid) {
                    let c = phys_collider(on - 1u);
                    x1 = x1 - n * phys_dot(x1 - c.o, n);
                    if (!phys_inside(c, phys_on(c, x1, c.o, c.u, c.v))) {
                        flags = flags & PHYS_LEAVE_REST;
                    }
                } else if (on != 0u) {
                    flags = flags & PHYS_LEAVE_REST;
                }
                if (phys_behaves()) {
                    if (phys_su(PS_CONTACT) == 2u) {
                        let held = phys_held(pos, on, clock - 0.5 * ps.dt, h);
                        x1 = held.x;
                        v1 = held.v;
                        flags = ((flags & PHYS_LEAVE_REST) | (on << 10u)) | PHYS_RESTING;
                    }
                }
            }

            if (phys_behaves()) {
                if (ps.base >= 2u) {
                    x1 = phys_follow(id, age + h);
                    v1 = (x1 - pos) / max(h, 1e-8);
                }
            }
            var pc = x1;
            var bounced = false;
            var hit_at = -1.0;
            if (!resting) {
                var hit = PhysHit(false, 1.0, x1, up, vec3<f32>(0.0));
                var idx = 0u;
                if (floor_on) {
                    let s0 = phys_dot(pos, up) - floor_height;
                    let s1 = phys_dot(x1, up) - floor_height;
                    if (s1 < 0.0 && s0 >= 0.0) {
                        hit.t = s0 / max(s0 - s1, 1e-12);
                        hit.at = (x1 - pos) * hit.t + pos;
                        hit.found = true;
                    }
                }
                let tau = clock - 0.5 * ps.dt;
                for (var i = 0u; i < min(phys_hits.count, 8u); i++) {
                    let c = phys_collider(i);
                    if ((c.flags & 1u) == 0u) {
                        continue;
                    }
                    var got: PhysHit;
                    if (c.moving != 0u) {
                        got = phys_cross_moving(c, pos, x1, tau, h);
                    } else {
                        got = phys_cross_still(c, pos, x1);
                    }
                    if (got.found && (!hit.found || got.t < hit.t)) {
                        hit = got;
                        idx = i + 1u;
                    }
                }
                if (phys_behaves()) {
                    let solid = phys_solid_hit(pos, x1, clock, h);
                    if (solid.found && (!hit.found || solid.t < hit.t)) {
                        hit = solid;
                        idx = phys_solid_on;
                    }
                }
                if (hit.found) {
                    let n = hit.n;
                    let vr = v1 - hit.w;
                    let vn = phys_dot(vr, n);
                    let vt = vr - n * vn;
                    if (phys_behaves()) {
                        if (phys_su(PS_CONTACT) == 3u) {
                            let gone = PhysKid(hit.at, hit.w + vr - n * (vn + vn), temp, flame, diam, burn, 0.0, 0.0, h * hit.t + clock, 0u, 0u, 0u);
                            phys_events(PHYS_EV_CONTACT, parent, &born, flags, id, vec2<f32>(age), gone);
                            last = PHYS_EV_DEATH;
                            last_kid = gone;
                            phys_trace_sub(&trace, pos, x1, hit.at, hit.t, false, clock, h, age, life, v1, vec2<f32>(temp), diam, id, flags, burn > 0.0);
                            alive = false;
                            done = true;
                            continue;
                        }
                    }
                    var cool = contact_cooling * 40.0;
                    if (idx != 0u && vn > -0.5) {
                        cool = (temp - ta) * (h * contact_cooling);
                    }
                    temp = max(temp - cool, ta);
                    var shattered = false;
                    if (!cold && splash > 0.0 && gen0 <= 2u && vn < -1.5) {
                        rng = phys_mix32(rng);
                        if (phys_unit_float(rng) < splash) {
                            rng = phys_mix32(rng);
                            shattered = true;
                        }
                    }
                    if (shattered) {
                        let count = max(i32(trunc((phys_unit_float(rng) + 0.5) * phys_sf(PS_SHATTER_FRAGMENTS) + 0.5)), 1);
                        let dk = diam * phys_cbrt_of_inverse(count);
                        let when = h * hit.t + clock;
                        for (var j = 0; j < count; j++) {
                            let cs = phys_mix32((id * 2654435761u + 101u) + u32(j));
                            var r = phys_mix32(cs ^ seed_sys);
                            var dir = phys_rand_dir(&r);
                            let dn = phys_dot(dir, n);
                            if (dn < 0.0) {
                                dir = dir - n * (dn + dn);
                            }
                            r = phys_mix32(r);
                            let ka = phys_unit_float(r) * 0.4 + 0.3;
                            r = phys_mix32(r);
                            let kb = (phys_unit_float(r) * 0.45 + 0.15) * -vn;
                            let kid = PhysKid(
                                n * 1e-4 + hit.at,
                                hit.w + (vt * ka + kb * (dir * 0.6 + n * 0.4)),
                                temp,
                                flame,
                                dk,
                                max(burn, 0.0) * 0.5,
                                0.0,
                                age,
                                when,
                                cs,
                                r,
                                (flags & 0xFFFC4200u) | gen_k,
                            );
                            phys_push(parent, born, kid);
                            born = born + 1u;
                        }
                        last = PHYS_EV_CONTACT;
                        last_kid = PhysKid(hit.at, vr, temp, flame, diam, burn, 0.0, 0.0, when, 0u, 0u, 0u);
                        phys_trace_sub(&trace, pos, x1, hit.at, hit.t, false, clock, h, age, life, v1, vec2<f32>(temp), diam, id, flags, burn > 0.0);
                        alive = false;
                        done = true;
                        continue;
                    }
                    rng = phys_mix32(rng);
                    let ub = phys_unit_float(rng);
                    rng = phys_mix32(rng);
                    let uf = phys_unit_float(rng);
                    let kt = 1.0 - friction * (uf * 0.5 + 0.5);
                    let vnb0 = (bounce * (1.0 - bounce_jitter * ub)) * -vn;
                    var vb = n * vnb0 + vt * kt;
                    rng = phys_mix32(rng);
                    let z = phys_unit_float(rng) * 2.0 - 1.0;
                    rng = phys_mix32(rng);
                    let phi = phys_unit_float(rng) * PHYS_TAU;
                    let sz = sqrt(max(1.0 - z * z, 0.0));
                    let rough = (roughness * 0.5) * sqrt(phys_dot(vb, vb));
                    vb = vec3<f32>(sz * cos(phi), sz * sin(phi), z) * rough + vb;
                    var vnb = phys_dot(vb, n);
                    if (vnb < 0.0) {
                        vb = vb - n * (vnb + vnb);
                        vnb = -vnb;
                    }
                    if (vnb < 0.3 && phys_dot(n, up) > 0.7 && phys_dot(hit.w, hit.w) < 1e-6) {
                        vb = vb - n * vnb;
                        flags = ((flags & PHYS_LEAVE_REST) | (idx << 10u)) | PHYS_RESTING;
                    }
                    v1 = hit.w + vb;
                    pc = hit.at;
                    bounced = true;
                    hit_at = hit.t;
                    phys_events(PHYS_EV_CONTACT, parent, &born, flags, id, vec2<f32>(age), PhysKid(hit.at, v1, temp, flame, diam, burn, 0.0, 0.0, h * hit.t + clock, 0u, 0u, 0u));
                    let rest_of = h * (1.0 - hit.t);
                    x1 = rest_of * v1 + hit.at;
                    var sd = phys_dot(x1, up) - floor_height;
                    var eps = 0.0;
                    if (idx != 0u) {
                        eps = 1e-4;
                        if (idx > phys_hits.count || phys_hits.moving != 0u) {
                            sd = phys_dot((x1 - hit.at) - hit.w * rest_of, n);
                        } else {
                            sd = phys_dot(x1 - phys_collider(idx - 1u).o, n);
                        }
                    }
                    if (sd < eps || (flags & PHYS_RESTING) != 0u) {
                        x1 = x1 - n * (sd - eps);
                    }
                    if (phys_behaves()) {
                        if (idx >= 9u) {
                            x1 = rest_of * v1 + hit.at;
                            if (phys_solid_hit(hit.at, x1, h * hit.t + clock, rest_of).found) {
                                x1 = hit.at;
                            }
                        }
                    }
                    if (phys_behaves()) {
                        if (phys_su(PS_CONTACT) == 2u) {
                            v1 = hit.w;
                            x1 = n * 1e-4 + hit.at;
                            flags = ((flags & PHYS_LEAVE_REST) | (idx << 10u)) | PHYS_RESTING;
                        }
                    }
                }
            }

            let burning = burn > 0.0;
            let t_before = select(max(temp, ta), temp, cold);
            if (!cold) {
                let tw = max(temp, ta);
                var nu = 2.0;
                if (!resting) {
                    nu = sqrt(re) * 0.53 + 2.0;
                }
                let hc = ((exp2(log2(((ta + tw) * 0.5) * 0.00366300368) * 0.81) * 0.0241) * nu) / diam;
                let t3 = tw * (tw * tw);
                let over = tw - ta;
                let conv = over * hc;
                warmth = h * ((diam * (diam * 3.14159274)) * conv) + warmth;
                let q = es * (tw * t3 - ta4) + conv;
                let den = kcool * ((es * 4.0) * t3 + hc);
                var num = q;
                if (burning) {
                    num = q - ((flame - ta) * hc + es * (flame * (flame * (flame * flame)) - ta4));
                }
                num = num * -kcool;
                if (resting) {
                    temp = tw + (h * (num - over * contact_cooling)) / (h * (den + contact_cooling) + 1.0);
                } else {
                    temp = tw + (h * num) / (h * den + 1.0);
                }
            }
            if (burning) {
                burn = burn - h;
            }
            if ((d.w & 512u) == 0u && grain_trail_rate > 0.0 && (cold || burning)) {
                let f = h * grain_trail_rate;
                rng = phys_mix32(rng);
                let n = i32(trunc(f)) + select(0, 1, phys_unit_float(rng) < f - floor(f));
                let xe = select(x1, pc, bounced);
                for (var i = 0; i < n; i++) {
                    let cs = phys_mix32((u32(trunc(age * 100000.0)) * 31u + id * 2246822507u) + u32(i));
                    var r = phys_mix32(phys_mix32(cs ^ seed_sys));
                    let fr = phys_unit_float(r);
                    let dir = phys_rand_dir(&r);
                    r = phys_mix32(r);
                    let spd = phys_sf(PS_GRAIN_TRAIL_SPEED) * phys_unit_float(r);
                    r = phys_mix32(r);
                    let us = phys_unit_float(r);
                    r = phys_mix32(r);
                    let kid = PhysKid(
                        (xe - pos) * fr + pos,
                        dir * spd + v1 * phys_sf(PS_GRAIN_TRAIL_CARRY),
                        t_before,
                        flame,
                        (diam * phys_sf(PS_GRAIN_TRAIL_SIZE)) * (us * 0.5 + 0.5),
                        phys_sf(PS_GRAIN_TRAIL_BURN) * (phys_unit_float(r) + 0.5),
                        0.0,
                        0.0,
                        h * fr + clock,
                        cs,
                        r,
                        ((flags & 0xFFFC4000u) | gen_k) | 512u,
                    );
                    phys_push(parent, born, kid);
                    born = born + 1u;
                }
            }
            phys_trace_sub(&trace, pos, x1, pc, hit_at, true, clock, h, age, life, v1, vec2<f32>(t_before, temp), diam, id, flags, burning);

            pos = x1;
            vel = v1;
            age = age + h;
            clock = clock + h;
            phys_events(PHYS_EV_AGE, parent, &born, flags, id, vec2<f32>(age - h, age), PhysKid(x1, v1, temp, flame, diam, burn, 0.0, 0.0, clock, 0u, 0u, 0u));
            if (fuse > 0.0) {
                fuse = fuse - h;
                if (fuse <= 0.0) {
                    rng = phys_mix32(rng);
                    let count = max(i32(trunc((phys_unit_float(rng) + 0.5) * phys_sf(PS_SPLIT_COUNT) + 0.5)), 2);
                    let dk = (diam * phys_cbrt_of_inverse(count)) * 0.85;
                    let speed = phys_sf(PS_SPLIT_SPEED);
                    let heat = phys_sf(PS_SPLIT_HEAT);
                    let burn_secs = phys_sf(PS_BURN_SECS);
                    let split_chance = phys_sf(PS_SPLIT_CHANCE);
                    let deeper = i32(gen_k) < phys_si(PS_SPLIT_GENERATIONS);
                    for (var j = 0; j < count; j++) {
                        let cs = phys_mix32((id * 2654435761u + u32(j)) + 1u);
                        var r = phys_mix32(cs ^ seed_sys);
                        let dir = phys_rand_dir(&r);
                        r = phys_mix32(r);
                        let spd = speed * (phys_unit_float(r) * 0.8 + 0.4);
                        r = phys_mix32(r);
                        let kid_burn = (burn_secs * (dk / phys_df(PD_DIAMETER))) * (phys_unit_float(r) * 0.5 + 0.3);
                        var kid_fuse = 0.0;
                        if (deeper) {
                            r = phys_mix32(r);
                            if (phys_unit_float(r) < split_chance * 0.7) {
                                r = phys_mix32(r);
                                kid_fuse = kid_burn * (phys_unit_float(r) * 0.6 + 0.3);
                            }
                        }
                        let kid = PhysKid(
                            x1,
                            dir * spd + v1,
                            temp + heat,
                            heat * 0.5 + flame,
                            dk,
                            kid_burn,
                            kid_fuse,
                            age,
                            clock,
                            cs,
                            r,
                            (flags & 0xFFFC4000u) | gen_k,
                        );
                        phys_push(parent, born, kid);
                        born = born + 1u;
                    }
                    alive = false;
                    done = true;
                    continue;
                }
            }
            if (age > life || (!cold && temp < burn_out_kelvin && burn <= 0.0)) {
                last = PHYS_EV_DEATH;
                last_kid = PhysKid(x1, v1, temp, flame, diam, burn, 0.0, 0.0, clock, 0u, 0u, 0u);
                alive = false;
                done = true;
                continue;
            }
            if (phys_behaves()) {
                pos = phys_edge_wrap(pos);
                if (phys_edge_out(pos)) {
                    alive = false;
                    done = true;
                    continue;
                }
            }
            if (phys_killed(x1) || abs(x1.z) + (abs(x1.y) + abs(x1.x)) >= PHYS_OUTSIDE) {
                alive = false;
                done = true;
                continue;
            }
            turns = turns - 1;
            if (clock >= ps.dt - PHYS_SLACK) {
                done = true;
                continue;
            }
        }
        if (last != 0u) {
            phys_events(last, parent, &born, flags, id, vec2<f32>(age), last_kid);
        }
    }
    phys_trace_close(&trace);

    let finite = phys_finite(pos.z + (pos.y + pos.x)) && phys_finite(vel.z + (vel.y + vel.x))
        && phys_finite(temp) && phys_finite(diam) && diam > 0.0;
    if (!alive || !finite) {
        flags = flags | PHYS_SKIP;
    }
    if (ps.cells.w != 0u && (ps.feel.z > 0.0 || ps.feel.w > 0.0)) {
        phys_lay(pos, warmth * ps.feel.w, mom * ps.feel.z);
    }
    state_out[at] = vec4<u32>(bitcast<u32>(pos.x), bitcast<u32>(pos.y), bitcast<u32>(pos.z), bitcast<u32>(vel.x));
    state_out[at + 1u] = vec4<u32>(bitcast<u32>(vel.y), bitcast<u32>(vel.z), bitcast<u32>(temp), plate_n);
    state_out[at + 2u] = vec4<u32>(c.x, bitcast<u32>(burn), select(bitcast<u32>(fuse), plate_om, lifted), bitcast<u32>(age));
    phys_kid_counts[parent] = born;
    state_out[at + 3u] = vec4<u32>(0u, d.y, rng, flags);
    if (ps.hist > 0u && slot < ps.cap) {
        let row = 1u + ps.room * 4u + slot * ps.hist;
        let was = 1u + ps.cap * 4u + slot * ps.hist;
        let old = ps.kids == 0u && slot < state_in[0].x;
        state_out[row] = vec4<u32>(bitcast<u32>(pos.x), bitcast<u32>(pos.y), bitcast<u32>(pos.z), 0x3F800000u);
        for (var k = 1u; k < ps.hist; k++) {
            var r = vec4<u32>(0u);
            if (old) {
                r = state_in[was + k - 1u];
            }
            state_out[row + k] = r;
        }
    }
}

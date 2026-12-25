const PHYS_LOG2_E: f32 = 1.442695;

struct PhysAir {
    wind: vec3<f32>,
    gust: f32,
    up: vec3<f32>,
    gust_hz: f32,
    churn: f32,
    churn_size: f32,
    churn_evolve: f32,
    churn_curl: f32,
    churn_roughness: f32,
    churn_vertical: f32,
    churn_detail: u32,
    seed: u32,
    rise_speed: f32,
    rise_width: f32,
    emitter_swirl: f32,
    circle_radius: f32,
    age_ramp: f32,
    settle_secs: f32,
    start_agitation: f32,
    emit_on: f32,
}

struct PhysForces {
    head: vec4<u32>,
    kind: array<vec4<u32>, 2>,
    pos: array<vec4<f32>, 8>,
    axis: array<vec4<f32>, 8>,
    strength: array<vec4<f32>, 2>,
    reach: array<vec4<f32>, 2>,
    half_length: array<vec4<f32>, 2>,
    feather_start: array<vec4<f32>, 2>,
    feather_inv: array<vec4<f32>, 2>,
    grip_rate: array<vec4<f32>, 2>,
    chaos: array<vec4<f32>, 2>,
    core: array<vec4<f32>, 2>,
    p1: array<vec4<f32>, 2>,
    p2: array<vec4<f32>, 2>,
}

struct PhysSlot {
    kind: u32,
    salt: u32,
    strength: f32,
    reach: f32,
    centre: vec3<f32>,
    half_length: f32,
    axis: vec3<f32>,
    feather_start: f32,
    feather_inv: f32,
    grip_rate: f32,
    chaos: f32,
    core: f32,
    p1: f32,
    p2: f32,
}

struct PhysZone {
    w: f32,
    dist: f32,
    along: f32,
    rc: vec3<f32>,
    d: vec3<f32>,
}

struct PhysPush {
    air: vec3<f32>,
    grip: f32,
}

fn phys_exp(x: f32) -> f32 {
    return exp2(x * PHYS_LOG2_E);
}

fn phys_cross(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x);
}

fn phys_len(v: vec3<f32>) -> f32 {
    return sqrt(phys_dot(v, v));
}

fn phys_off_axis(d: vec3<f32>, a: vec3<f32>, along: f32) -> vec3<f32> {
    return d - a * along;
}

fn phys_rankine(x: f32, c: f32) -> f32 {
    if (x >= c) {
        return c / x;
    }
    return x / c;
}

fn phys_falloff(x: f32, l: f32) -> f32 {
    if (x >= l) {
        return 0.0;
    }
    let q = 1.0 - (x * x) / (l * l);
    return q * q;
}

fn phys_first_side(a: vec3<f32>) -> vec3<f32> {
    var r = vec3<f32>(1.0, 0.0, 0.0);
    if (abs(a.y) < 0.9) {
        r = vec3<f32>(0.0, 1.0, 0.0);
    }
    let v = phys_cross(a, r);
    let l = phys_len(v);
    if (l <= 0.0) {
        return vec3<f32>(0.0);
    }
    return v * (1.0 / l);
}

fn phys_slot(i: u32) -> PhysSlot {
    let q = i >> 2u;
    let r = i & 3u;
    return PhysSlot(
        phys_forces.kind[q][r],
        i + 1u,
        phys_forces.strength[q][r],
        phys_forces.reach[q][r],
        phys_forces.pos[i].xyz,
        phys_forces.half_length[q][r],
        phys_forces.axis[i].xyz,
        phys_forces.feather_start[q][r],
        phys_forces.feather_inv[q][r],
        phys_forces.grip_rate[q][r],
        phys_forces.chaos[q][r],
        phys_forces.core[q][r],
        phys_forces.p1[q][r],
        phys_forces.p2[q][r],
    );
}

fn phys_zone(s: PhysSlot, p: vec3<f32>) -> PhysZone {
    let d = p - s.centre;
    let along = phys_dot(d, s.axis);
    let held = min(max(along, -s.half_length), s.half_length);
    let rc = phys_off_axis(d, s.axis, held);
    let dist = phys_len(rc);
    var w = 0.0;
    if (dist < s.reach) {
        if (s.feather_start > 0.0) {
            let x = (dist / s.reach - s.feather_start) * s.feather_inv;
            if (x <= 0.0) {
                w = 1.0;
            } else {
                let q = 1.0 - x * x;
                w = q * q;
            }
        } else {
            let q = 1.0 - (dist * dist) / (s.reach * s.reach);
            w = q * q;
        }
    }
    return PhysZone(w, dist, along, rc, d);
}

struct PhysPre {
    v: vec3<f32>,
    w: f32,
    near: f32,
    fade: f32,
    tt: f32,
    key: u32,
}

fn phys_zone_dir(s: PhysSlot, z: PhysZone) -> vec4<f32> {
    var dir = vec3<f32>(0.0);
    var spd = 0.0;
    if (s.kind == 3u) {
        let r = phys_off_axis(z.d, s.axis, z.along);
        let rl = phys_len(r);
        let c0 = s.core;
        if (rl > 1e-5) {
            dir = phys_cross(s.axis, r);
            if (s.p1 != 0.0) {
                dir = dir - r * s.p1;
            }
            spd = (s.strength * phys_rankine(rl, c0)) / rl;
        }
        if (s.p2 != 0.0) {
            let lift = (c0 * (c0 * (s.strength * s.p2))) / (rl * rl + c0 * c0);
            if (spd == 0.0) {
                dir = s.axis;
                spd = lift;
            } else {
                dir = s.axis * (lift / spd) + dir;
            }
        }
    } else if (s.kind == 4u) {
        spd = s.strength;
    } else if (s.kind == 5u) {
        dir = s.axis;
        if (s.p1 != 0.0) {
            let v = phys_off_axis(z.d, s.axis, z.along) * (s.p1 / s.reach) + s.axis;
            dir = v * inverseSqrt(phys_dot(v, v));
        }
        spd = s.strength;
    } else {
        let soft = s.reach * 0.12;
        dir = z.rc * inverseSqrt(soft * soft + z.dist * z.dist);
        spd = select(s.strength, -s.strength, s.kind == 1u) * s.p2;
    }
    return vec4<f32>(dir, spd);
}

fn phys_ring(s: PhysSlot, p: vec3<f32>) -> PhysPre {
    var out = PhysPre(vec3<f32>(0.0), -1.0, 0.0, 1.0, 0.0, 0u);
    let d = p - s.centre;
    let r = phys_off_axis(d, s.axis, phys_dot(d, s.axis));
    let rl = phys_len(r);
    var rh = phys_first_side(s.axis);
    if (rl > 1e-5) {
        rh = r * (1.0 / rl);
    }
    let q = p - (rh * s.reach + s.centre);
    let ql = phys_len(q);
    let reach = s.reach * 3.0;
    if (ql <= 1e-5 || ql >= reach) {
        return out;
    }
    let b = phys_cross(s.axis, rh);
    out.w = phys_falloff(ql, reach);
    let qh = q * (1.0 / ql);
    out.v = phys_cross(b, qh) * (out.w * (s.strength * phys_rankine(ql, s.reach * 0.33)));
    return out;
}

fn phys_wave_noise2(x: f32, y: f32, s: u32) -> f32 {
    let x0 = floor(x);
    let y0 = floor(y);
    let fx = x - x0;
    let fy = y - y0;
    let sx = (fx * fx) * (3.0 - (fx + fx));
    let sy = (fy * fy) * (3.0 - (fy + fy));
    let n = bitcast<u32>(i32(y0)) * 16777619u + bitcast<u32>(i32(x0));
    let a = phys_hash_unit(bitcast<i32>(n), s);
    let b = phys_hash_unit(bitcast<i32>(n + 1u), s);
    let c = phys_hash_unit(bitcast<i32>(n + 16777619u), s);
    let e = phys_hash_unit(bitcast<i32>(n + 16777620u), s);
    let lo = sx * (b - a) + a;
    let hi = sx * (e - c) + c;
    return sy * (hi - lo) + lo;
}

fn phys_bend(h: f32, r: f32, tt: f32, s: u32) -> vec2<f32> {
    let amp = (r * 1.4) * (1.0 - phys_exp(-h / (r * 4.0)));
    let x1 = h / (r * 5.0) - tt * 0.3;
    let x2 = h / (r * 1.8) - tt * 0.6;
    let y2 = tt * 1.9;
    let bx = (phys_wave_noise2(x2, y2, s ^ 0x9E37u) * 2.0 - 1.0) * 0.35
        + (phys_wave_noise2(x1, tt, s) * 2.0 - 1.0);
    let by = (phys_wave_noise2(x2, y2, s ^ 0x3C6Eu) * 2.0 - 1.0) * 0.35
        + (phys_wave_noise2(x1, tt, s ^ 0x7F4Au) * 2.0 - 1.0);
    return vec2<f32>(amp * bx, amp * by);
}

fn phys_funnel(s: PhysSlot, p: vec3<f32>, t: f32, seed: u32) -> PhysPre {
    var out = PhysPre(vec3<f32>(0.0), -1.0, 0.0, 1.0, 0.0, 0u);
    let a = s.axis;
    let r = s.reach;
    let d = p - s.centre;
    let along = phys_dot(d, a);
    let h = max(along, 0.0);
    let e1 = phys_first_side(a);
    let e2 = phys_cross(a, e1);
    let key = seed ^ (0x2545F491u * s.salt);
    let sa = abs(s.strength);
    let om = sqrt(sa / max(r, 0.001)) * 0.25;
    let tt = t * om;
    let bent = phys_bend(h, r, tt, key);
    let rv = (phys_off_axis(d, a, along) - e1 * bent.x) - e2 * bent.y;
    let rl = phys_len(rv);
    if (rl <= 1e-5) {
        return out;
    }
    let wide = r * ((h * 0.15) / r + 1.0);
    let n = phys_wave_noise2(tt * -0.8 + h / (r * 2.5), tt * 0.5, key ^ 0x51EDu);
    var below = 1.0;
    if (along <= r * -0.5) {
        below = phys_falloff(-along, r + r);
    }
    let held = phys_falloff(rl, wide * 3.0) * below;
    let rc = wide * 0.3;
    let swirl = (held * ((s.strength * ((n * 2.0 - 1.0) * 0.3 + 1.0)) * phys_rankine(rl, rc))) / rl;
    var draw = rc / rl;
    if (rl <= rc) {
        draw = rl / rc - 1.0;
    }
    let inward = ((((s.strength * 0.25) * draw) * phys_falloff(rl, r + r)) * phys_exp(-h / r)) / rl;
    let qq = (rl - rc) / (rc * 0.6);
    let step = select(0.0, 1.0, along > r * -0.2);
    let lift = step * (((s.strength * 0.5) * (phys_exp(qq * -qq) * 1.4 + 0.3)) * phys_falloff(rl, wide * 0.7));
    let later = phys_bend(h, r, om * 0.01 + tt, key);
    let db = later - bent;
    out.near = phys_falloff(rl, wide + wide);
    out.v = (e1 * db.x + e2 * db.y) * (out.near * 100.0)
        + (a * lift + (phys_cross(a, rv) * swirl - rv * inward));
    if (s.half_length > 0.0 && along > s.half_length + s.half_length) {
        out.fade = phys_falloff(along - (s.half_length + s.half_length), r);
    }
    out.w = out.fade * held;
    out.tt = tt;
    out.key = key;
    return out;
}

fn phys_force_push(s: PhysSlot, p: vec3<f32>, t: f32, evolve: f32, seed: u32) -> vec4<f32> {
    let d = p - s.centre;
    var pre = PhysPre(vec3<f32>(0.0), -1.0, 0.0, 1.0, 0.0, 0u);
    var after = 1.0;
    var first = false;
    var x = vec3<f32>(0.0);
    var tt = 0.0;
    var key = 0u;
    if (s.kind >= 1u && s.kind <= 5u) {
        let z = phys_zone(s, p);
        if (!(z.w > 0.0)) {
            return vec4<f32>(0.0);
        }
        let dir = phys_zone_dir(s, z);
        pre.v = dir.xyz;
        pre.w = z.w;
        after = z.w * dir.w;
        first = s.kind == 4u;
        x = z.d * s.p1;
        tt = t * evolve;
        key = seed ^ (0x7F4A7C15u * s.salt);
    } else if (s.kind == 8u) {
        pre = phys_ring(s, p);
    } else if (s.kind == 9u) {
        pre = phys_funnel(s, p, t, seed);
        first = pre.near > 0.0;
        x = d * (1.0 / (s.reach * 0.45));
        tt = pre.tt * 1.5;
        key = pre.key ^ 0x6C8E9CF5u;
    }
    if (pre.w < 0.0) {
        return vec4<f32>(0.0);
    }
    var v = pre.v;
    for (var round = 0u; round < 2u; round++) {
        if (round == 1u) {
            v = v * pre.fade;
            if (s.kind == 4u || !(s.chaos > 0.0)) {
                break;
            }
            x = d * (3.0 / s.reach);
            tt = t * ((abs(s.strength) * 0.5) / s.reach);
            key = seed ^ (0x3C6EF372u * s.salt);
        } else if (!first) {
            continue;
        }
        let c = phys_curl_field(x, tt, key);
        if (round == 1u) {
            v = c * (phys_len(v) * s.chaos) + v;
        } else if (s.kind == 4u) {
            v = c;
        } else {
            v = c * ((abs(s.strength) * 0.1) * pre.near) + v;
        }
    }
    return vec4<f32>(v * after, pre.w);
}

fn phys_forces_flow(p: vec3<f32>, t: f32, evolve: f32) -> PhysPush {
    let seed = phys_forces.head.z;
    var out = PhysPush(vec3<f32>(0.0), 0.0);
    let count = min(phys_forces.head.x, 8u);
    for (var i = 0u; i < count; i++) {
        let s = phys_slot(i);
        let push = phys_force_push(s, p, t, evolve, seed);
        out.air = out.air + push.xyz;
        out.grip = push.w * s.grip_rate + out.grip;
    }
    return out;
}

fn phys_force_drag(p: vec3<f32>) -> f32 {
    var b = 0.0;
    let count = min(phys_forces.head.x, 8u);
    for (var i = 0u; i < count; i++) {
        let s = phys_slot(i);
        if (s.kind == 6u) {
            let z = phys_zone(s, p);
            if (z.w > 0.0) {
                b = s.strength * z.w + b;
            }
        }
    }
    return b;
}

fn phys_force_speedup(p: vec3<f32>) -> vec3<f32> {
    var acc = vec3<f32>(0.0);
    let count = min(phys_forces.head.x, 8u);
    for (var i = 0u; i < count; i++) {
        let s = phys_slot(i);
        if (s.kind == 1u || s.kind == 2u) {
            let z = phys_zone(s, p);
            if (z.w > 0.0) {
                let soft = s.reach * 0.12;
                let sign = select(s.p1, -s.p1, s.kind == 1u);
                acc = z.rc * (inverseSqrt(z.dist * z.dist + soft * soft) * (z.w * sign)) + acc;
            }
        }
    }
    return acc;
}

fn phys_force_removes(p: vec3<f32>) -> bool {
    let count = min(phys_forces.head.x, 8u);
    for (var i = 0u; i < count; i++) {
        let s = phys_slot(i);
        if (s.kind == 7u && phys_zone(s, p).w > 0.0) {
            return true;
        }
    }
    return false;
}

fn phys_turb_amp(air: PhysAir, age: f32, t: f32) -> f32 {
    var ramp = 1.0;
    if (air.age_ramp > 0.0) {
        ramp = min(age / air.age_ramp, 1.0);
    }
    var calm = 0.0;
    if (min(air.settle_secs, air.start_agitation) > 0.0) {
        calm = air.start_agitation * phys_exp(-max(t - air.emit_on, 0.0) / air.settle_secs);
    }
    return ramp + calm;
}

fn phys_air_speed(
    air: PhysAir,
    at: vec3<f32>,
    axis: vec3<f32>,
    p: vec3<f32>,
    t: f32,
    turb: f32,
    forces: bool,
) -> PhysPush {
    var u = phys_gust(p, t, air.wind, air.gust, air.gust_hz, air.seed);
    let k = PhysTurbulence(
        air.wind,
        air.churn,
        air.up,
        air.churn_size,
        air.churn_evolve,
        air.churn_curl,
        air.churn_roughness,
        air.churn_vertical,
        air.churn_detail,
        air.seed,
    );
    u = phys_turbulence(p, t, k, turb) + u;
    if (air.rise_speed != 0.0) {
        let o = p - at;
        let r = phys_off_axis(o, air.up, phys_dot(o, air.up));
        var prof = 1.0;
        if (air.rise_width > 0.0) {
            prof = phys_exp(-phys_dot(r, r) / (air.rise_width * air.rise_width));
        }
        u = air.up * (prof * air.rise_speed) + u;
    }
    if (air.emitter_swirl != 0.0) {
        let o = p - at;
        let r = phys_off_axis(o, axis, phys_dot(o, axis));
        let rl = phys_len(r);
        if (rl > 1e-5) {
            u = phys_cross(axis, r) * ((air.emitter_swirl * phys_rankine(rl, air.circle_radius)) / rl) + u;
        }
    }
    var f = PhysPush(vec3<f32>(0.0), 0.0);
    if (forces) {
        f = phys_forces_flow(p, t, air.churn_evolve);
    }
    return PhysPush(u + f.air, f.grip);
}

fn phys_speed_update(
    v: vec3<f32>,
    u: vec3<f32>,
    drag: f32,
    grip: f32,
    brake: f32,
    gravity: vec3<f32>,
    accel: vec3<f32>,
    dt: f32,
) -> vec3<f32> {
    let k = grip + drag;
    let inv = 1.0 / (dt * (k + brake) + 1.0);
    return inv * (dt * (u * k + (gravity + accel)) + v);
}

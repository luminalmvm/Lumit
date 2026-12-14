struct AirStep {
    cells: vec4<u32>,
    origin: vec4<f32>,
    up: vec4<f32>,
    wind: vec4<f32>,
    start: vec4<f32>,
    finish: vec4<f32>,
    moving: vec4<f32>,
    heat: vec4<f32>,
    wake: vec4<f32>,
    stir: vec4<f32>,
    mass: vec4<f32>,
    seeds: vec4<u32>,
    scene: vec4<f32>,
};

struct AirCard {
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

struct AirCards {
    count: u32,
    moving: u32,
    pad0: u32,
    pad1: u32,
    list: array<AirCard, 8>,
};

const AIR_LOG2_E: f32 = 1.442695;
const AIR_LARGEST: f32 = 3.4028235e38;
const AIR_LANES: u32 = 256u;
const AIR_STIR_SALT: u32 = 0x51F15u;
const AIR_HEAT_SALT: u32 = 194225u;

@group(0) @binding(0) var<storage, read> air: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> carried: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> air_out: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> scalars: array<f32>;
@group(0) @binding(5) var<storage, read_write> scalars_out: array<f32>;
@group(0) @binding(6) var<storage, read> packed_div: array<f32>;
@group(0) @binding(9) var<storage, read_write> phys_deposit: array<atomic<u32>>;

@group(1) @binding(0) var<uniform> s: AirStep;

@group(2) @binding(0) var<uniform> phys_forces: PhysForces;
@group(2) @binding(1) var<uniform> air_cards: AirCards;
@group(2) @binding(2) var<storage, read> air_masks: array<u32>;

fn dims() -> vec3<i32> {
    return vec3<i32>(s.cells.xyz);
}

fn at(c: vec3<i32>) -> u32 {
    let n = dims();
    return u32((c.z * n.y + c.y) * n.x + c.x);
}

fn inside(c: vec3<i32>) -> bool {
    return all(c >= vec3<i32>(0)) && all(c < dims());
}

fn centre(c: vec3<i32>) -> vec3<f32> {
    return s.origin.w * (vec3<f32>(c) + 0.5) + s.origin.xyz;
}

fn solid(c: vec3<i32>) -> bool {
    return s.cells.w != 0u && phys_dot(s.up.xyz, centre(c)) < s.up.w;
}

fn falloff(r: f32) -> f32 {
    return exp2((r * r) * -AIR_LOG2_E);
}

fn decay(rate: f32) -> f32 {
    return exp2((s.wind.w * -rate) * AIR_LOG2_E);
}

fn lane(wid: vec3<u32>, groups: vec3<u32>, lid: vec3<u32>) -> u32 {
    return (wid.y * groups.x + wid.x) * AIR_LANES + lid.x;
}

fn cell_at(l: u32) -> vec3<i32> {
    let nx = s.cells.x;
    let ny = s.cells.y;
    let row = l / nx;
    return vec3<i32>(i32(l - row * nx), i32(row - (row / ny) * ny), i32(row / ny));
}

fn colour_of(c: vec3<i32>) -> u32 {
    return u32(c.x + c.y + c.z) & 1u;
}

fn air_take(idx: u32) -> vec4<f32> {
    let b = idx * 8u;
    var w: array<u32, 8>;
    var any = 0u;
    for (var i = 0u; i < 8u; i++) {
        w[i] = atomicLoad(&phys_deposit[b + i]);
        any = any | w[i];
    }
    if (any == 0u) {
        return vec4<f32>(0.0);
    }
    for (var i = 0u; i < 8u; i++) {
        atomicStore(&phys_deposit[b + i], 0u);
    }
    return vec4<f32>(
        phys_limbs_value(vec2<u32>(w[0], w[1])),
        phys_limbs_value(vec2<u32>(w[2], w[3])),
        phys_limbs_value(vec2<u32>(w[4], w[5])),
        phys_limbs_value(vec2<u32>(w[6], w[7])),
    );
}

@compute @workgroup_size(8, 8, 4)
fn air_sources(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    let idx = at(c);
    let laid = s.seeds.y != 0u;
    if (solid(c)) {
        air_out[idx] = vec4<f32>(0.0);
        if (laid) {
            _ = air_take(idx);
        }
        return;
    }
    let cell = air_out[idx];
    var u = cell.xyz;
    var t = cell.w;
    if (laid) {
        let q = air_take(idx);
        t = (q.x * 5.9604645e-8) / s.mass.y + t;
        u = (q.yzw * 9.094947e-13) * (1.0 / s.mass.x) + u;
    }
    let dts = s.wind.w;
    let p = centre(c);
    let a = s.start.xyz;
    let ab = s.finish.xyz - a;
    let len2 = phys_dot(ab, ab);
    var along = 0.0;
    if (len2 > 1e-12) {
        along = clamp(phys_dot(p - a, ab) / len2, 0.0, 1.0);
    }
    let off = p - (ab * along + a);
    let dist = sqrt(phys_dot(off, off));
    let source = s.finish.w;
    if (source > 0.0) {
        let r = dist / s.moving.w;
        if (r < 3.0) {
            let q = phys_rotate(p * (1.2 / s.moving.w)) + vec3<f32>(0.0, s.start.w * -2.5, 0.0);
            let n = phys_noise_slope(q, s.seeds.x ^ AIR_HEAT_SALT).x;
            let aim = source * max((s.heat.w * 1.8) * n + 1.0, 0.0);
            t = falloff(r) * (min(dts * 8.0, 1.0) * (aim - t)) + t;
        }
    }
    let stir = s.stir.x;
    if (stir > 0.0) {
        let curl = phys_curl_field(p * s.stir.y, s.start.w * s.stir.z, s.seeds.x ^ AIR_STIR_SALT);
        u = (stir * dts) * curl + u;
    }
    let rate = s.scene.x;
    if (rate > 0.0) {
        let f = atmos_forces(p, s.start.w, s.stir.z);
        if (f.w > 0.0) {
            let a = 1.0 - exp2((dts * rate) * -AIR_LOG2_E);
            u = (f.xyz - u * f.w) * a + u;
        }
    }
    let wake = s.wake.x;
    if (wake > 0.0) {
        let r = dist / s.wake.y;
        if (r < 3.0) {
            u = (s.moving.xyz - u) * (falloff(r) * min(wake * dts, 1.0)) + u;
        }
    }
    let lift = (t * s.heat.x) * dts;
    u = (s.up.xyz * lift + u) * decay(s.heat.z);
    t = t * decay(s.heat.y);
    if (abs((u.z + (u.x + u.y)) + t) > AIR_LARGEST) {
        u = vec3<f32>(0.0);
        t = 0.0;
    }
    air_out[idx] = vec4<f32>(u, t);
}

fn atmos_forces(p: vec3<f32>, t: f32, evolve: f32) -> vec4<f32> {
    let seed = phys_forces.head.z;
    var out = vec4<f32>(0.0);
    let count = min(phys_forces.head.x, 8u);
    for (var i = 0u; i < count; i++) {
        let push = phys_force_push(phys_slot(i), p, t, evolve, seed);
        out = vec4<f32>(out.xyz + push.xyz, max(out.w, push.w));
    }
    return out;
}

fn air_mask_byte(b: u32) -> f32 {
    return f32((air_masks[b >> 2u] >> ((b & 3u) * 8u)) & 255u);
}

fn air_card_holds(k: AirCard, a: f32, b: f32) -> bool {
    let mw = i32(k.mask_w);
    let mh = i32(k.mask_h);
    if (min(mw, mh) < 1) {
        return true;
    }
    let x = a * f32(mw) - 0.5;
    let y = b * f32(mh) - 0.5;
    let i = i32(floor(x));
    let j = i32(floor(y));
    let fx = x - f32(i);
    let fy = y - f32(j);
    let i1 = u32(min(max(i, -1) + 1, mw - 1));
    let i0 = u32(min(max(i, 0), mw - 1));
    let r0 = k.mask_at + u32(min(max(j, 0), mh - 1) * mw);
    let r1 = k.mask_at + u32(min(max(j, -1) + 1, mh - 1) * mw);
    let gx = 1.0 - fx;
    let row0 = gx * air_mask_byte(r0 + i0) + fx * air_mask_byte(r0 + i1);
    let row1 = gx * air_mask_byte(r1 + i0) + fx * air_mask_byte(r1 + i1);
    return ((1.0 - fy) * row0 + fy * row1) * 0.00392156886 > 0.5;
}

fn obstacles(id: vec3<u32>, now: f32) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    if (solid(c)) {
        return;
    }
    let idx = at(c);
    let p = centre(c);
    let near = s.origin.w * 1.5;
    let tau = now - s.scene.z;
    let cell = air_out[idx];
    var u = cell.xyz;
    var touched = false;
    for (var i = 0u; i < min(air_cards.count, 8u); i++) {
        let k = air_cards.list[i];
        if ((k.flags & 1u) == 0u) {
            continue;
        }
        var o = k.o;
        var ku = k.u;
        var kv = k.v;
        var kn = k.n;
        if (k.moving != 0u) {
            o = tau * k.d_o + o;
            ku = phys_normalize(tau * k.d_u + ku);
            kv = phys_normalize(tau * k.d_v + kv);
            kn = phys_normalize(cross(ku, kv));
        }
        let d = p - o;
        let dn = abs(phys_dot(kn, d));
        if (dn >= near) {
            continue;
        }
        let da = phys_dot(ku, d);
        let db = phys_dot(kv, d);
        let a = da / k.w;
        let b = db / k.h;
        if (!(a >= 0.0 && a <= 1.0 && b >= 0.0 && b <= 1.0) || !air_card_holds(k, a, b)) {
            continue;
        }
        var vs = vec3<f32>(0.0);
        if (k.moving != 0u) {
            vs = (db * k.d_v + (da * k.d_u + k.d_o)) * s.scene.y;
        }
        u = (1.0 - dn / near) * ((vs - s.wind.xyz) - u) + u;
        touched = true;
    }
    if (touched) {
        air_out[idx] = vec4<f32>(u, cell.w);
    }
}

@compute @workgroup_size(8, 8, 4)
fn air_obstacles_mid(@builtin(global_invocation_id) id: vec3<u32>) {
    obstacles(id, s.wind.w * 0.5 + s.start.w);
}

@compute @workgroup_size(8, 8, 4)
fn air_obstacles_end(@builtin(global_invocation_id) id: vec3<u32>) {
    obstacles(id, s.start.w + s.wind.w);
}

fn spin_tap(c: vec3<i32>, o: vec3<i32>) -> vec4<f32> {
    let q = clamp(c + o, vec3<i32>(0), dims() - 1);
    if (solid(q)) {
        return air[at(c)];
    }
    return air[at(q)];
}

@compute @workgroup_size(8, 8, 4)
fn air_curl(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    let xp = spin_tap(c, vec3<i32>(1, 0, 0));
    let xm = spin_tap(c, vec3<i32>(-1, 0, 0));
    let yp = spin_tap(c, vec3<i32>(0, 1, 0));
    let ym = spin_tap(c, vec3<i32>(0, -1, 0));
    let zp = spin_tap(c, vec3<i32>(0, 0, 1));
    let zm = spin_tap(c, vec3<i32>(0, 0, -1));
    let k = 0.5 / s.origin.w;
    let w = vec3<f32>(
        k * ((yp.z - ym.z) - (zp.y - zm.y)),
        k * ((zp.x - zm.x) - (xp.z - xm.z)),
        k * ((xp.y - xm.y) - (yp.x - ym.x)),
    );
    air_out[at(c)] = vec4<f32>(w, sqrt(phys_dot(w, w)));
}

fn spin_size(c: vec3<i32>, o: vec3<i32>) -> f32 {
    let q = clamp(c + o, vec3<i32>(0), dims() - 1);
    if (solid(q)) {
        return carried[at(c)].w;
    }
    return carried[at(q)].w;
}

@compute @workgroup_size(8, 8, 4)
fn air_confine(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    if (solid(c)) {
        return;
    }
    let eta = vec3<f32>(
        spin_size(c, vec3<i32>(1, 0, 0)) - spin_size(c, vec3<i32>(-1, 0, 0)),
        spin_size(c, vec3<i32>(0, 1, 0)) - spin_size(c, vec3<i32>(0, -1, 0)),
        spin_size(c, vec3<i32>(0, 0, 1)) - spin_size(c, vec3<i32>(0, 0, -1)),
    );
    let len = sqrt(eta.z * eta.z + (eta.x * eta.x + eta.y * eta.y));
    if (len < 1e-12) {
        return;
    }
    let nv = eta * (1.0 / len);
    let idx = at(c);
    let w = carried[idx].xyz;
    let k = s.origin.w * s.stir.w;
    let push = vec3<f32>(nv.y * w.z - nv.z * w.y, nv.z * w.x - nv.x * w.z, nv.x * w.y - nv.y * w.x);
    let cell = air_out[idx];
    air_out[idx] = vec4<f32>(s.wind.w * (k * push) + cell.xyz, cell.w);
}

struct Taps {
    base: vec3<i32>,
    next: vec3<i32>,
    f: vec3<f32>,
};

fn taps(x: vec3<f32>) -> Taps {
    let top = dims() - 1;
    let base = min(vec3<i32>(x), top);
    return Taps(base, min(base + 1, top), x - vec3<f32>(base));
}

fn blend(f: vec3<f32>, c000: vec4<f32>, c100: vec4<f32>, c010: vec4<f32>, c110: vec4<f32>,
    c001: vec4<f32>, c101: vec4<f32>, c011: vec4<f32>, c111: vec4<f32>) -> vec4<f32> {
    let x00 = (c100 - c000) * f.x + c000;
    let x10 = f.x * (c110 - c010) + c010;
    let y0 = f.y * (x10 - x00) + x00;
    let x01 = f.x * (c101 - c001) + c001;
    let x11 = f.x * (c111 - c011) + c011;
    let y1 = f.y * (x11 - x01) + x01;
    return f.z * (y1 - y0) + y0;
}

fn sample_air(x: vec3<f32>) -> vec4<f32> {
    let t = taps(x);
    let b = t.base;
    let u = t.next;
    return blend(t.f,
        air[at(b)], air[at(vec3<i32>(u.x, b.y, b.z))],
        air[at(vec3<i32>(b.x, u.y, b.z))], air[at(vec3<i32>(u.x, u.y, b.z))],
        air[at(vec3<i32>(b.x, b.y, u.z))], air[at(vec3<i32>(u.x, b.y, u.z))],
        air[at(vec3<i32>(b.x, u.y, u.z))], air[at(u)]);
}

fn sample_carried(x: vec3<f32>) -> vec4<f32> {
    let t = taps(x);
    let b = t.base;
    let u = t.next;
    return blend(t.f,
        carried[at(b)], carried[at(vec3<i32>(u.x, b.y, b.z))],
        carried[at(vec3<i32>(b.x, u.y, b.z))], carried[at(vec3<i32>(u.x, u.y, b.z))],
        carried[at(vec3<i32>(b.x, b.y, u.z))], carried[at(vec3<i32>(u.x, b.y, u.z))],
        carried[at(vec3<i32>(b.x, u.y, u.z))], carried[at(u)]);
}

fn backtrace(c: vec3<i32>, dt: f32) -> vec3<f32> {
    let inv_h = 1.0 / s.origin.w;
    let x = vec3<f32>(c);
    let top = vec3<f32>(dims() - 1);
    let u0 = air[at(c)].xyz;
    let x1 = min(max(x - (inv_h * (dt * 0.5)) * (s.wind.xyz + u0), vec3<f32>(0.0)), top);
    let um = sample_air(x1).xyz;
    return min(max(x - (inv_h * dt) * (s.wind.xyz + um), vec3<f32>(0.0)), top);
}

@compute @workgroup_size(8, 8, 4)
fn air_advect_forward(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    if (solid(c)) {
        air_out[at(c)] = vec4<f32>(0.0);
        return;
    }
    air_out[at(c)] = sample_carried(backtrace(c, s.wind.w));
}

@compute @workgroup_size(8, 8, 4)
fn air_advect_back(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    if (solid(c)) {
        air_out[at(c)] = vec4<f32>(0.0);
        return;
    }
    air_out[at(c)] = sample_carried(backtrace(c, -s.wind.w));
}

@compute @workgroup_size(8, 8, 4)
fn air_maccormack(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    let idx = at(c);
    if (solid(c)) {
        air_out[idx] = vec4<f32>(0.0);
        return;
    }
    let t = taps(backtrace(c, s.wind.w));
    let b = t.base;
    let u = t.next;
    let c000 = air[at(b)];
    let c100 = air[at(vec3<i32>(u.x, b.y, b.z))];
    let c010 = air[at(vec3<i32>(b.x, u.y, b.z))];
    let c110 = air[at(vec3<i32>(u.x, u.y, b.z))];
    let c001 = air[at(vec3<i32>(b.x, b.y, u.z))];
    let c101 = air[at(vec3<i32>(u.x, b.y, u.z))];
    let c011 = air[at(vec3<i32>(b.x, u.y, u.z))];
    let c111 = air[at(u)];
    let lo = min(min(min(min(min(min(min(c000, c100), c010), c110), c001), c101), c011), c111);
    let hi = max(max(max(max(max(max(max(c000, c100), c010), c110), c001), c101), c011), c111);
    let r = (air[idx] - air_out[idx]) * 0.5 + carried[idx];
    air_out[idx] = min(max(r, lo), hi);
}

fn flow_tap(q: vec3<i32>, own: vec3<f32>, axis: u32) -> f32 {
    if (!inside(q)) {
        return own[axis];
    }
    if (solid(q)) {
        return 0.0;
    }
    return air[at(q)][axis];
}

@compute @workgroup_size(8, 8, 4)
fn air_divergence(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    let idx = at(c);
    if (solid(c)) {
        scalars_out[idx] = 0.0;
        return;
    }
    let own = air[idx].xyz;
    let dx = flow_tap(c + vec3<i32>(1, 0, 0), own, 0u) - flow_tap(c - vec3<i32>(1, 0, 0), own, 0u);
    let dy = flow_tap(c + vec3<i32>(0, 1, 0), own, 1u) - flow_tap(c - vec3<i32>(0, 1, 0), own, 1u);
    let dz = flow_tap(c + vec3<i32>(0, 0, 1), own, 2u) - flow_tap(c - vec3<i32>(0, 0, 1), own, 2u);
    var div = (0.5 / s.origin.w) * ((dx + dy) + dz);
    let blast = s.wake.z;
    if (blast > 0.0) {
        let off = centre(c) - s.start.xyz;
        let r = sqrt(phys_dot(off, off)) / s.wake.w;
        if (r < 3.0) {
            div = div - blast * falloff(r);
        }
    }
    scalars_out[idx] = div;
}

fn pressure_tap(q: vec3<i32>, own: f32) -> f32 {
    if (!inside(q)) {
        return 0.0;
    }
    if (solid(q)) {
        return own;
    }
    return scalars[at(q)];
}

@compute @workgroup_size(8, 8, 4)
fn air_gradient(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let c = vec3<i32>(id);
    if (solid(c)) {
        return;
    }
    let idx = at(c);
    let own = scalars[idx];
    let k = 0.5 / s.origin.w;
    let g = vec3<f32>(
        pressure_tap(c + vec3<i32>(1, 0, 0), own) - pressure_tap(c - vec3<i32>(1, 0, 0), own),
        pressure_tap(c + vec3<i32>(0, 1, 0), own) - pressure_tap(c - vec3<i32>(0, 1, 0), own),
        pressure_tap(c + vec3<i32>(0, 0, 1), own) - pressure_tap(c - vec3<i32>(0, 0, 1), own),
    );
    let cell = air_out[idx];
    air_out[idx] = vec4<f32>(cell.xyz - k * g, cell.w);
}

@compute @workgroup_size(256)
fn air_pack(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lane(wid, groups, lid);
    let half = s.seeds.z;
    let n = s.seeds.w;
    if (t >= half) {
        return;
    }
    for (var l = t * 2u; l < min(t * 2u + 2u, n); l++) {
        scalars_out[colour_of(cell_at(l)) * half + t] = scalars[l];
    }
}

@compute @workgroup_size(256)
fn air_unpack(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>) {
    let t = lane(wid, groups, lid);
    let half = s.seeds.z;
    let n = s.seeds.w;
    if (t >= half) {
        return;
    }
    for (var l = t * 2u; l < min(t * 2u + 2u, n); l++) {
        scalars_out[l] = scalars[colour_of(cell_at(l)) * half + t];
    }
}

fn neighbour(q: vec3<i32>, other: u32, sum: ptr<function, f32>, count: ptr<function, u32>) {
    if (!inside(q)) {
        *count = *count + 1u;
    } else if (!solid(q)) {
        *sum = *sum + scalars_out[(at(q) >> 1u) + other];
        *count = *count + 1u;
    }
}

fn relax(t: u32, colour: u32) {
    let half = s.seeds.z;
    let n = s.seeds.w;
    if (t >= half) {
        return;
    }
    var l = t * 2u;
    var c = cell_at(l);
    if (colour_of(c) != colour) {
        l = l + 1u;
        if (l >= n) {
            return;
        }
        c = cell_at(l);
    }
    if (solid(c)) {
        return;
    }
    let other = (1u - colour) * half;
    var sum = 0.0;
    var count = 0u;
    neighbour(c + vec3<i32>(1, 0, 0), other, &sum, &count);
    neighbour(c - vec3<i32>(1, 0, 0), other, &sum, &count);
    neighbour(c + vec3<i32>(0, 1, 0), other, &sum, &count);
    neighbour(c - vec3<i32>(0, 1, 0), other, &sum, &count);
    neighbour(c + vec3<i32>(0, 0, 1), other, &sum, &count);
    neighbour(c - vec3<i32>(0, 0, 1), other, &sum, &count);
    if (count == 0u) {
        return;
    }
    let me = colour * half + t;
    let p = scalars_out[me];
    let h = s.origin.w;
    scalars_out[me] = s.mass.w * ((sum - (h * h) * packed_div[me]) / f32(count) - p) + p;
}

@compute @workgroup_size(256)
fn air_relax_red(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>) {
    relax(lane(wid, groups, lid), 0u);
}

@compute @workgroup_size(256)
fn air_relax_black(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>) {
    relax(lane(wid, groups, lid), 1u);
}

@group(0) @binding(7) var<storage, read> particles: array<vec4<u32>>;
@group(0) @binding(8) var<storage, read_write> bounds: array<atomic<i32>>;

@compute @workgroup_size(8, 8, 4)
fn air_regrid(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= s.cells.xyz)) {
        return;
    }
    let was = vec3<i32>(id) + bitcast<vec3<i32>>(s.up.xyz);
    let n = vec3<i32>(s.seeds.xyz);
    let to = (id.z * s.cells.y + id.y) * s.cells.x + id.x;
    var v = vec4<f32>(0.0);
    var p = 0.0;
    if (all(was >= vec3<i32>(0)) && all(was < n)) {
        let i = u32((was.z * n.y + was.y) * n.x + was.x);
        v = air[i];
        p = scalars[i];
    }
    air_out[to] = v;
    scalars_out[to] = p;
}

fn sortable_bits(v: f32) -> i32 {
    let r = bitcast<i32>(v);
    return select(r, r ^ 0x7fffffff, r < 0);
}

@compute @workgroup_size(256)
fn air_bounds(@builtin(workgroup_id) wid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>) {
    let i = lane(wid, groups, lid);
    if (i >= particles[0].x) {
        return;
    }
    let p = bitcast<vec3<f32>>(particles[1u + 4u * i].xyz);
    if (abs(p.x + p.y + p.z) > AIR_LARGEST) {
        return;
    }
    let k = vec3<i32>(sortable_bits(p.x), sortable_bits(p.y), sortable_bits(p.z));
    atomicMin(&bounds[0], k.x);
    atomicMin(&bounds[1], k.y);
    atomicMin(&bounds[2], k.z);
    atomicMax(&bounds[3], k.x);
    atomicMax(&bounds[4], k.y);
    atomicMax(&bounds[5], k.z);
}

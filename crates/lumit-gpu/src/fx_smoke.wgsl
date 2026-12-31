struct Step {
    cells: vec4<f32>,
    fine: vec4<f32>,
    wind: vec4<f32>,
    emit: vec4<f32>,
    middle: vec4<f32>,
    reach: vec4<f32>,
    jet: vec4<f32>,
    motion: vec4<f32>,
    turb: vec4<f32>,
    burn: vec4<f32>,
    fade: vec4<f32>,
    more: vec4<f32>,
    drift: vec4<f32>,
    seed: vec4<f32>,
    maps: vec4<f32>,
    solids: vec4<f32>,
    embers: vec4<f32>,
    sparks: vec4<f32>,
    to_model: array<vec4<f32>, 3>,
    model_cells: vec4<f32>,
};

struct Solid {
    from_cell: array<vec4<f32>, 3>,
    was: array<vec4<f32>, 3>,
    lo: vec4<f32>,
    hi: vec4<f32>,
    grid: vec4<u32>,
    kind: vec4<u32>,
};

@group(0) @binding(0) var clamped: sampler;
@group(0) @binding(1) var wrapped: sampler;
@group(0) @binding(2) var speed_in: texture_3d<f32>;
@group(0) @binding(3) var other_in: texture_3d<f32>;
@group(0) @binding(4) var middle_in: texture_3d<f32>;
@group(0) @binding(5) var curl_in: texture_3d<f32>;
@group(0) @binding(6) var gas_in: texture_3d<f32>;
@group(0) @binding(7) var gas_was: texture_3d<f32>;
@group(0) @binding(8) var map_a: texture_3d<f32>;
@group(0) @binding(9) var map_b: texture_3d<f32>;
@group(0) @binding(10) var stir_in: texture_3d<f32>;
@group(0) @binding(11) var source_in: texture_3d<f32>;
@group(0) @binding(12) var wide_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(13) var next_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(14) var<storage, read_write> pressure: array<f32>;
@group(0) @binding(15) var<storage, read_write> spread: array<f32>;
@group(0) @binding(16) var<storage, read_write> rooms: array<atomic<u32>>;
@group(0) @binding(17) var<storage, read_write> since: array<u32>;
@group(0) @binding(18) var<storage, read_write> list: array<u32>;
@group(0) @binding(19) var<storage, read_write> args: array<atomic<u32>, 4>;
@group(0) @binding(20) var<storage, read> listed: array<u32>;
@group(0) @binding(21) var<storage, read> solid: array<vec2<u32>>;
@group(0) @binding(22) var<storage, read_write> solid_out: array<vec2<u32>>;
@group(0) @binding(23) var<storage, read> solids: array<Solid>;
@group(0) @binding(24) var<storage, read> distances: array<f32>;
@group(0) @binding(25) var<storage, read> emitted: array<i32>;

@group(0) @binding(26) var<storage, read_write> embers: array<vec4<f32>>;

@group(1) @binding(0) var<uniform> s: Step;

const ROOM: i32 = 8;
const REACH: i32 = 4;
const DYING: u32 = 0x40000000u;
const FASTEST_CURL: f32 = 60.0;
const SWIRL_CELLS: f32 = 22.0;
const PI: f32 = 3.14159265;
const MOST_ROOMS: i32 = 3;
const EMBERS: u32 = 16384u;
const EMBER_HEAT: f32 = 0.22;
const EMBER_TRIES: u32 = 6u;
const EMBER_GRIP: f32 = 7.0;

fn stir(p: vec3<f32>) -> vec4<f32> {
    return textureSampleLevel(stir_in, wrapped, p + s.seed.xyz, 0.0) * 2.0;
}

fn air_cells() -> vec3<i32> {
    return vec3<i32>(s.cells.xyz);
}

fn gas_cells() -> vec3<i32> {
    return vec3<i32>(s.fine.xyz);
}

fn air_index(c: vec3<i32>) -> u32 {
    let n = air_cells();
    return u32(c.x + (c.y + c.z * n.y) * n.x);
}

fn held(c: vec3<i32>) -> vec3<i32> {
    return clamp(c, vec3<i32>(0), air_cells() - vec3<i32>(1));
}

fn has_solids() -> bool {
    return s.solids.x > 0.5;
}

fn solid_at(c: vec3<i32>) -> bool {
    if (any(c < vec3<i32>(0)) || any(c >= air_cells())) {
        return false;
    }
    return unpack2x16float(solid[air_index(c)].y).y > 0.5;
}

fn solid_speed(c: vec3<i32>) -> vec3<f32> {
    let w = solid[air_index(c)];
    return vec3<f32>(unpack2x16float(w.x), unpack2x16float(w.y).x);
}

fn face(c: vec3<i32>) -> vec3<f32> {
    var u = textureLoad(speed_in, held(c), 0).xyz;
    if (c.y >= air_cells().y) {
        u.y = 0.0;
    }
    return u;
}

@compute @workgroup_size(4, 4, 4)
fn wipe(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid >= textureDimensions(wide_out))) {
        return;
    }
    textureStore(wide_out, vec3<i32>(gid), vec4<f32>(0.0));
}

@compute @workgroup_size(4, 4, 4)
fn smoke_solids(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let v = vec4<f32>(vec3<f32>(c) + vec3<f32>(0.5), 1.0);
    var speed = vec3<f32>(0.0);
    var inside = false;
    let count = u32(s.solids.x);
    for (var i: u32 = 0u; i < count && !inside; i = i + 1u) {
        let m = vec3<f32>(dot(solids[i].from_cell[0], v), dot(solids[i].from_cell[1], v),
            dot(solids[i].from_cell[2], v));
        if (solids[i].kind.x == 1u) {
            let n = solids[i].grid.yzw;
            if (all(m >= vec3<f32>(0.0)) && all(m < vec3<f32>(n))) {
                let at = vec3<u32>(m);
                let k = solids[i].grid.x + at.x + at.y * n.x + at.z * n.x * n.y;
                inside = distances[k] < 0.0;
            }
        } else {
            inside = all(m >= solids[i].lo.xyz) && all(m <= solids[i].hi.xyz);
        }
        if (inside) {
            let w = vec3<f32>(dot(solids[i].was[0], v), dot(solids[i].was[1], v),
                dot(solids[i].was[2], v));
            speed = clamp((v.xyz - w) / max(s.solids.y, 1e-4), vec3<f32>(-2000.0), vec3<f32>(2000.0));
        }
    }
    solid_out[air_index(c)] = vec2<u32>(pack2x16float(speed.xy),
        pack2x16float(vec2<f32>(speed.z, select(0.0, 1.0, inside))));
}

fn emit_kind() -> u32 {
    return u32(s.emit.w + 0.5);
}

fn patch_share(q: vec3<f32>) -> f32 {
    let r = max(s.reach.xyz, vec3<f32>(1e-3));
    let d = q - s.middle.xyz;
    let shape = u32(s.middle.w + 0.5);
    if (shape == 1u) {
        let across = length(d.xz) - r.x * 0.8;
        return clamp((1.0 - length(vec2<f32>(across / max(r.x * 0.2, 1.2), d.y / r.y))) * 2.0, 0.0, 1.0);
    }
    if (shape == 2u) {
        let past = max(abs(d.x) - r.x * 0.9, 0.0);
        let thin = max(r.x * 0.12, 1.5);
        return clamp((1.0 - length(vec3<f32>(past / thin, d.y / r.y, d.z / thin))) * 2.0, 0.0, 1.0);
    }
    return clamp((1.0 - length(d / r)) * 3.0, 0.0, 1.0);
}

@compute @workgroup_size(4, 4, 4)
fn smoke_source(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    var share = 0.0;
    var way = vec3<f32>(0.0);
    if (emit_kind() == 1u) {
        let i = air_index(c) * 4u;
        let count = f32(emitted[i]) / 256.0;
        share = min(count, 1.0);
        if (count > 0.0) {
            way = vec3<f32>(f32(emitted[i + 1u]), f32(emitted[i + 2u]), f32(emitted[i + 3u])) / 8.0 / count;
        }
    } else {
        let v = vec4<f32>(vec3<f32>(c) + vec3<f32>(0.5), 1.0);
        let m = vec3<f32>(dot(s.to_model[0], v), dot(s.to_model[1], v), dot(s.to_model[2], v));
        if (all(m >= vec3<f32>(0.0)) && all(m < s.model_cells.xyz)) {
            let at = vec3<u32>(m);
            let n = vec3<u32>(s.model_cells.xyz);
            let d = distances[u32(s.model_cells.w) + at.x + at.y * n.x + at.z * n.x * n.y];
            share = clamp(1.0 - abs(d) / s.motion.w, 0.0, 1.0);
        }
    }
    textureStore(wide_out, c, vec4<f32>(way, share));
    if (share > 0.0) {
        atomicStore(&rooms[room_index(c * 2 / ROOM)], 1u);
    }
}

@compute @workgroup_size(4, 4, 4)
fn air_middle(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let u = textureLoad(speed_in, c, 0).xyz;
    let x1 = face(c + vec3<i32>(1, 0, 0));
    let x0 = face(c - vec3<i32>(1, 0, 0));
    let y1 = face(c + vec3<i32>(0, 1, 0));
    let y0 = face(c - vec3<i32>(0, 1, 0));
    let z1 = face(c + vec3<i32>(0, 0, 1));
    let z0 = face(c - vec3<i32>(0, 0, 1));
    let w = vec3<f32>(y1.z - y0.z - z1.y + z0.y, z1.x - z0.x - x1.z + x0.z, x1.y - x0.y - y1.x + y0.x) * 0.5;
    textureStore(wide_out, c, vec4<f32>((u + vec3<f32>(x1.x, y1.y, z1.z)) * 0.5, length(w)));
}

fn middle_of(c: vec3<i32>) -> vec4<f32> {
    return textureLoad(middle_in, held(c), 0);
}

@compute @workgroup_size(4, 4, 4)
fn air_curl(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let dx = middle_of(c + vec3<i32>(1, 0, 0)).xyz - middle_of(c - vec3<i32>(1, 0, 0)).xyz;
    let dy = middle_of(c + vec3<i32>(0, 1, 0)).xyz - middle_of(c - vec3<i32>(0, 1, 0)).xyz;
    let dz = middle_of(c + vec3<i32>(0, 0, 1)).xyz - middle_of(c - vec3<i32>(0, 0, 1)).xyz;
    let w = vec3<f32>(dy.z - dz.y, dz.x - dx.z, dx.y - dy.x) * 0.5;
    textureStore(wide_out, c, vec4<f32>(w, length(w)));
}

fn curl_size(c: vec3<i32>) -> f32 {
    return textureLoad(curl_in, held(c), 0).w;
}

@compute @workgroup_size(4, 4, 4)
fn air_force(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let q = vec3<f32>(c) + vec3<f32>(0.5);
    let f = textureSampleLevel(gas_in, clamped, q / s.cells.xyz, 0.0);
    var a = vec3<f32>(0.0);
    if (s.motion.z > 0.0) {
        let g = vec3<f32>(
            curl_size(c + vec3<i32>(1, 0, 0)) - curl_size(c - vec3<i32>(1, 0, 0)),
            curl_size(c + vec3<i32>(0, 1, 0)) - curl_size(c - vec3<i32>(0, 1, 0)),
            curl_size(c + vec3<i32>(0, 0, 1)) - curl_size(c - vec3<i32>(0, 0, 1)));
        let steep = length(g);
        if (steep > 1e-4) {
            let w = textureLoad(curl_in, c, 0);
            let fast = w.w / 45.0;
            a = a + cross(g / steep, w.xyz) * s.motion.z / (1.0 + fast * fast * fast * fast);
        }
    }
    let clock = s.fine.w;
    let there = smoothstep(0.0, 0.08, max(f.g, f.r * 0.5));
    if (s.turb.x > 0.0 && there > 0.0) {
        let k = s.turb.y / s.cells.x;
        let t = clock * s.turb.w;
        let wide = stir(q * k + vec3<f32>(0.13, t * 0.21, 0.07)).xyz;
        let small = stir(q * k * 2.17 + vec3<f32>(0.31, t * 0.43, 0.59)).xyz;
        a = a + (wide + 0.6 * small) * s.turb.x * there;
    }
    var share = 0.0;
    let kind = emit_kind();
    if (kind == 0u) {
        share = patch_share(q);
    } else if (kind < 3u) {
        let from_source = textureLoad(source_in, c, 0);
        share = from_source.w;
        if (share > 0.0 && s.drift.w > 0.0) {
            a = a + (from_source.xyz * s.drift.w - middle_of(c).xyz) * share * 10.0;
        }
    }
    if (share > 0.0) {
        let k = 2.2 / s.cells.x;
        a = a + stir(q * k + vec3<f32>(0.0, clock * 0.55, 0.4)).xyz * s.reach.w * share;
        if (s.jet.w > 0.0) {
            a = a + (s.jet.xyz - middle_of(c).xyz) * s.jet.w * share;
        }
    }
    a.y = a.y - (s.motion.x * f.g - s.motion.y * f.r);
    textureStore(wide_out, c, vec4<f32>(a, 0.0));
}

fn push_at(c: vec3<i32>) -> vec3<f32> {
    return textureLoad(other_in, held(c), 0).xyz;
}

@compute @workgroup_size(4, 4, 4)
fn air_push(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let dt = s.cells.w;
    let a = 0.5 * (push_at(c) + vec3<f32>(push_at(c - vec3<i32>(1, 0, 0)).x,
        push_at(c - vec3<i32>(0, 1, 0)).y, push_at(c - vec3<i32>(0, 0, 1)).z));
    let was = textureLoad(speed_in, c, 0);
    var air = s.wind.xyz;
    if (s.seed.w > 0.0) {
        let q = vec3<f32>(c) * (0.35 / s.cells.x);
        air = air + stir(q + vec3<f32>(0.71, 0.0, s.fine.w * 0.13)).xyz * s.seed.w;
    }
    var u = was.xyz + a * dt;
    u = u + (air - u) * (1.0 - exp(-s.wind.w * dt));
    let fastest = min(10.0 / max(dt, 1e-4), 2000.0);
    u = clamp(u, vec3<f32>(-fastest), vec3<f32>(fastest));
    if (has_solids()) {
        let here = solid_at(c);
        for (var k = 0; k < 3; k = k + 1) {
            var back = vec3<i32>(0);
            back[k] = 1;
            if (here) {
                u[k] = solid_speed(c)[k];
            } else if (solid_at(c - back)) {
                u[k] = solid_speed(c - back)[k];
            }
        }
    }
    textureStore(wide_out, c, vec4<f32>(u, was.w));
}

@compute @workgroup_size(4, 4, 4)
fn air_spread(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let u = textureLoad(speed_in, c, 0);
    let d = face(c + vec3<i32>(1, 0, 0)).x - u.x + face(c + vec3<i32>(0, 1, 0)).y - u.y
        + face(c + vec3<i32>(0, 0, 1)).z - u.z;
    let burning = textureSampleLevel(gas_in, clamped, (vec3<f32>(c) + vec3<f32>(0.5)) / s.cells.xyz, 0.0).a;
    let i = air_index(c);
    spread[i] = d - burning * s.burn.w;
    pressure[i] = u.w * select(1.0, 0.9, has_solids());
}

fn pressure_at(c: vec3<i32>) -> f32 {
    if (any(c < vec3<i32>(0))) {
        return 0.0;
    }
    return pressure[air_index(c)];
}

@compute @workgroup_size(4, 4, 4)
fn air_settle(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let p = pressure[air_index(c)];
    var slope = vec3<f32>(p) - vec3<f32>(pressure_at(c - vec3<i32>(1, 0, 0)),
        pressure_at(c - vec3<i32>(0, 1, 0)), pressure_at(c - vec3<i32>(0, 0, 1)));
    if (has_solids()) {
        let here = solid_at(c);
        let closed = vec3<bool>(here || solid_at(c - vec3<i32>(1, 0, 0)),
            here || solid_at(c - vec3<i32>(0, 1, 0)), here || solid_at(c - vec3<i32>(0, 0, 1)));
        slope = select(slope, vec3<f32>(0.0), closed);
    }
    textureStore(wide_out, c, vec4<f32>(textureLoad(speed_in, c, 0).xyz - slope,
        clamp(p, -60000.0, 60000.0)));
}

fn part_at(q: vec3<f32>, axis: i32) -> f32 {
    var o = q;
    o[axis] = o[axis] + 0.5;
    return textureSampleLevel(speed_in, clamped, o / s.cells.xyz, 0.0)[axis];
}

fn flow_at(q: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(middle_in, clamped, q / s.cells.xyz, 0.0).xyz + s.drift.xyz;
}

@compute @workgroup_size(4, 4, 4)
fn air_carry(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let dt = s.cells.w;
    var u = vec3<f32>(0.0);
    for (var axis = 0; axis < 3; axis = axis + 1) {
        var q = vec3<f32>(c) + vec3<f32>(0.5);
        q[axis] = q[axis] - 0.5;
        let way = flow_at(q - flow_at(q) * dt * 0.5);
        u[axis] = part_at(q - way * dt, axis);
    }
    textureStore(wide_out, c, vec4<f32>(u, textureLoad(speed_in, c, 0).w));
}

fn carried_at(q: vec3<f32>, axis: i32) -> f32 {
    var o = q;
    o[axis] = o[axis] + 0.5;
    return textureSampleLevel(other_in, clamped, o / s.cells.xyz, 0.0)[axis];
}

@compute @workgroup_size(4, 4, 4)
fn air_sharpen(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let dt = s.cells.w;
    let own = textureLoad(speed_in, c, 0);
    let on = textureLoad(other_in, c, 0);
    var u = vec3<f32>(0.0);
    for (var axis = 0; axis < 3; axis = axis + 1) {
        var q = vec3<f32>(c) + vec3<f32>(0.5);
        q[axis] = q[axis] - 0.5;
        let here = flow_at(q);
        let back = flow_at(q - here * dt * 0.5);
        let ahead = flow_at(q + here * dt * 0.5);
        let again = carried_at(q + ahead * dt, axis);
        var from_q = q - back * dt - vec3<f32>(0.5);
        from_q[axis] = from_q[axis] + 0.5;
        let low = vec3<i32>(floor(from_q));
        var least = 1e30;
        var most = -1e30;
        for (var k = 0; k < 8; k = k + 1) {
            let v = textureLoad(speed_in, held(low + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u)), 0)[axis];
            least = min(least, v);
            most = max(most, v);
        }
        var zigzag = 0.0;
        for (var k = 0; k < 3; k = k + 1) {
            var e = vec3<i32>(0);
            e[k] = 1;
            let a = own[axis] - textureLoad(speed_in, held(c - e), 0)[axis];
            let b = textureLoad(speed_in, held(c + e), 0)[axis] - own[axis];
            zigzag = max(zigzag, select(0.0, 2.0 * min(abs(a), abs(b)) / max(abs(a) + abs(b), 1e-6), a * b < 0.0));
        }
        u[axis] = clamp(on[axis] + (own[axis] - again) * 0.5 * (1.0 - zigzag), least, most);
    }
    textureStore(wide_out, c, vec4<f32>(u, own.w));
}

@compute @workgroup_size(4, 4, 4)
fn map_carry(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = vec3<i32>(gid);
    if (any(c >= air_cells())) {
        return;
    }
    let q = vec3<f32>(c) + vec3<f32>(0.5);
    let half_way = (q - flow_at(q) * s.cells.w * 0.5) / s.cells.xyz;
    let step = (textureSampleLevel(middle_in, clamped, half_way, 0.0).xyz + s.drift.xyz) * s.cells.w;
    let at = (q - step) / s.cells.xyz;
    var a = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    var b = a;
    if (s.maps.x < 0.5) {
        a = vec4<f32>(textureSampleLevel(map_a, clamped, at, 0.0).xyz - step, 0.0);
        for (var k = 0; k < 3; k = k + 1) {
            var e = vec3<f32>(0.0);
            e[k] = 1.0;
            let by = e / s.cells.xyz;
            let d = textureSampleLevel(map_a, clamped, at + by, 0.0).xyz - textureSampleLevel(map_a, clamped, at - by, 0.0).xyz;
            a.w = a.w + dot(d * 0.5 + e, d * 0.5 + e) / 3.0;
        }
    }
    if (s.maps.y < 0.5) {
        b = vec4<f32>(textureSampleLevel(map_b, clamped, at, 0.0).xyz - step, 0.0);
        for (var k = 0; k < 3; k = k + 1) {
            var e = vec3<f32>(0.0);
            e[k] = 1.0;
            let by = e / s.cells.xyz;
            let d = textureSampleLevel(map_b, clamped, at + by, 0.0).xyz - textureSampleLevel(map_b, clamped, at - by, 0.0).xyz;
            b.w = b.w + dot(d * 0.5 + e, d * 0.5 + e) / 3.0;
        }
    }
    textureStore(wide_out, c, a);
    textureStore(next_out, c, b);
}

fn rooms_each_way() -> vec3<i32> {
    return (gas_cells() + vec3<i32>(ROOM - 1)) / ROOM;
}

fn room_index(b: vec3<i32>) -> u32 {
    let n = rooms_each_way();
    return u32(b.x + (b.y + b.z * n.y) * n.x);
}

@compute @workgroup_size(4, 4, 4)
fn gas_list(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = vec3<i32>(gid);
    let n = rooms_each_way();
    if (any(b >= n)) {
        return;
    }
    let side = f32(ROOM) * 0.5;
    let base = vec3<f32>(b) * side;
    var least = base;
    var most = base + side;
    for (var k = 0; k < 9; k = k + 1) {
        var o = vec3<f32>(0.5);
        if (k < 8) {
            o = vec3<f32>(f32(k & 1), f32((k >> 1u) & 1), f32(k >> 2u));
        }
        let q = base + o * side;
        let u = textureSampleLevel(middle_in, clamped, q / s.cells.xyz, 0.0);
        let far = min(u.w, FASTEST_CURL) * s.turb.z * s.cells.w + 0.5;
        let from_q = q - (u.xyz + s.drift.xyz) * s.cells.w;
        least = min(least, from_q - far);
        most = max(most, from_q + far);
    }
    let from_b = clamp(vec3<i32>(floor(least / side)), max(b - vec3<i32>(MOST_ROOMS), vec3<i32>(0)), b);
    let to_b = clamp(vec3<i32>(floor(most / side)), b, min(b + vec3<i32>(MOST_ROOMS), n - vec3<i32>(1)));
    var on = false;
    for (var z = from_b.z; z <= to_b.z && !on; z = z + 1) {
        for (var y = from_b.y; y <= to_b.y && !on; y = y + 1) {
            for (var x = from_b.x; x <= to_b.x && !on; x = x + 1) {
                on = atomicLoad(&rooms[room_index(vec3<i32>(x, y, z))]) != 0u;
            }
        }
    }
    if (emit_kind() == 0u) {
        let near = clamp(s.middle.xyz, base, base + side);
        on = on || length((near - s.middle.xyz) / max(s.reach.xyz, vec3<f32>(2.0))) < 1.0;
    }
    let i = room_index(b);
    let before = since[i];
    since[i] = select(max(before, 1u) - 1u, 2u, on);
    if (on || before > 0u || s.solids.z > 0.5) {
        let at = atomicAdd(&args[0], 1u);
        list[at] = u32(b.x) | (u32(b.y) << 10u) | (u32(b.z) << 20u) | select(DYING, 0u, on);
    }
}

@compute @workgroup_size(4, 4, 4)
fn gas_forget(@builtin(global_invocation_id) gid: vec3<u32>) {
    let b = vec3<i32>(gid);
    if (any(b >= rooms_each_way())) {
        return;
    }
    let i = room_index(b);
    let all = arrayLength(&rooms) / 3u;
    atomicStore(&rooms[i], 0u);
    atomicStore(&rooms[all + i], 0u);
    atomicStore(&rooms[all * 2u + i], 0u);
}

fn room_cell(b: u32, wid: vec3<u32>, lid: vec3<u32>) -> vec3<i32> {
    let at = vec3<u32>(b & 1023u, (b >> 10u) & 1023u, (b >> 20u) & 1023u);
    return vec3<i32>(at * u32(ROOM) + lid + vec3<u32>(0u, 0u, wid.z * 4u));
}

fn swirl(q: vec3<f32>, turn: f32) -> vec3<f32> {
    let p = q / SWIRL_CELLS + fract(turn * vec3<f32>(0.8191725, 0.6710436, 0.5497005));
    return stir(p).xyz + 0.55 * stir(p * 2.03 + vec3<f32>(0.37)).xyz;
}

fn full_speed(at: vec3<f32>) -> vec3<f32> {
    let u = textureSampleLevel(middle_in, clamped, at, 0.0);
    let way = u.xyz + s.drift.xyz;
    let k = min(u.w, FASTEST_CURL) * s.turb.z;
    if (k * s.cells.w < 0.015) {
        return way;
    }
    let turns = s.maps.z;
    let q = at * s.cells.xyz;
    let a = swirl(q + textureSampleLevel(map_a, clamped, at, 0.0).xyz, floor(turns));
    let b = swirl(q + textureSampleLevel(map_b, clamped, at, 0.0).xyz, floor(turns + 0.5) + 0.5);
    return way + (a * abs(sin(turns * PI)) + b * abs(cos(turns * PI))) * k;
}

@compute @workgroup_size(8, 8, 4)
fn gas_carry(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>) {
    let b = listed[wid.x];
    let c = room_cell(b, wid, lid);
    if (any(c >= gas_cells())) {
        return;
    }
    if ((b & DYING) != 0u) {
        textureStore(wide_out, c, vec4<f32>(0.0));
        return;
    }
    let at = (vec3<f32>(c) + vec3<f32>(0.5)) / s.fine.xyz;
    let u = full_speed(at) * s.cells.w / s.cells.xyz;
    textureStore(wide_out, c, textureSampleLevel(gas_in, clamped, at - u, 0.0));
}

const TOLD: u32 = 1u;
var<workgroup> told_heat: array<atomic<u32>, 4>;
var<workgroup> told_thick: array<atomic<u32>, 4>;

fn tell_rooms(b: u32, lane: u32, upper: bool) {
    let quarter = lane & 3u;
    let k = vec3<i32>(vec3<u32>(lane >> 2u) >> vec3<u32>(0u, 1u, 2u)) & vec3<i32>(1);
    let side = vec3<i32>(select(-1, 1, (quarter & 1u) != 0u), select(-1, 1, quarter > 1u), select(-1, 1, upper));
    let heat = atomicLoad(&told_heat[quarter]);
    let thick = atomicLoad(&told_thick[quarter]);
    let room = vec3<i32>(vec3<u32>(b, b >> 10u, b >> 20u) & vec3<u32>(1023u));
    let to = room + k * side;
    if (heat == 0u || any(to < vec3<i32>(0)) || any(to >= rooms_each_way())) {
        return;
    }
    let all_rooms = arrayLength(&rooms) / 3u;
    let i = room_index(to);
    if (all(k == vec3<i32>(0))) {
        atomicStore(&rooms[i], 1u);
    }
    atomicMax(&rooms[all_rooms + i], heat - TOLD);
    atomicMax(&rooms[all_rooms * 2u + i], thick - TOLD);
}

@compute @workgroup_size(8, 8, 4)
fn gas_react(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    if (lane < 4u) {
        atomicStore(&told_heat[lane], 0u);
        atomicStore(&told_thick[lane], 0u);
    }
    workgroupBarrier();
    let told = reacted(wid, lid);
    if (told.x > 0u) {
        let quarter = (lid.x >> 2u) + (lid.y >> 2u) * 2u;
        atomicMax(&told_heat[quarter], told.x);
        atomicMax(&told_thick[quarter], told.y);
    }
    workgroupBarrier();
    if (lane < 32u) {
        tell_rooms(listed[wid.x], lane, wid.z > 0u);
    }
}

fn reacted(wid: vec3<u32>, lid: vec3<u32>) -> vec2<u32> {
    let b = listed[wid.x];
    let c = room_cell(b, wid, lid);
    let n = gas_cells();
    if (any(c >= n)) {
        return vec2<u32>(0u);
    }
    if ((b & DYING) != 0u) {
        textureStore(wide_out, c, vec4<f32>(0.0));
        return vec2<u32>(0u);
    }
    let dt = s.cells.w;
    let at = (vec3<f32>(c) + vec3<f32>(0.5)) / s.fine.xyz;
    if (has_solids() && solid_at(c / 2)) {
        textureStore(wide_out, c, vec4<f32>(0.0));
        return vec2<u32>(0u);
    }
    let u = full_speed(at) * dt / s.cells.xyz;
    let own = textureLoad(gas_was, c, 0);
    let on = textureLoad(gas_in, c, 0);
    let again = textureSampleLevel(gas_in, clamped, at + u, 0.0);
    let low = vec3<i32>(floor((at - u) * s.fine.xyz - vec3<f32>(0.5)));
    var least = vec4<f32>(1e30);
    var most = vec4<f32>(-1e30);
    for (var k = 0; k < 8; k = k + 1) {
        let v = textureLoad(gas_was, clamp(low + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u), vec3<i32>(0),
            n - vec3<i32>(1)), 0);
        least = min(least, v);
        most = max(most, v);
    }
    var zigzag = vec4<f32>(0.0);
    for (var k = 0; k < 3; k = k + 1) {
        var e = vec3<i32>(0);
        e[k] = 1;
        let a = own - textureLoad(gas_was, max(c - e, vec3<i32>(0)), 0);
        let b = textureLoad(gas_was, min(c + e, n - vec3<i32>(1)), 0) - own;
        zigzag = max(zigzag, select(vec4<f32>(0.0), 2.0 * min(abs(a), abs(b)) / max(abs(a) + abs(b), vec4<f32>(1e-6)), a * b < vec4<f32>(0.0)));
    }
    var f = clamp(on + (own - again) * 0.5 * (vec4<f32>(1.0) - zigzag), least, most);

    let q = at * s.cells.xyz;
    var share = 0.0;
    let kind = emit_kind();
    if (kind == 0u) {
        share = patch_share(q);
    } else if (kind < 3u) {
        share = textureSampleLevel(source_in, clamped, at, 0.0).w;
    }
    if (share > 0.0) {
        let t = s.fine.w;
        let k = s.more.z / s.cells.x;
        let wide = stir(q * k + vec3<f32>(t * 0.11, t * 0.23, -t * 0.09)).w;
        let small = stir(q * k * 2.3 + vec3<f32>(-t * 0.19, t * 0.41, t * 0.13)).w;
        let gate = mix(1.0, smoothstep(-0.05, 0.35, wide + 0.5 * small), s.more.y);
        f.r = f.r + s.emit.x * share * gate * dt;
        f.g = max(f.g, s.emit.y * share * gate);
        f.b = max(f.b, s.emit.z * share * gate);
    }

    var burnt = 0.0;
    if (f.g >= s.fade.x && f.b > 0.0) {
        let air = 1.0 / (1.0 + s.more.w * f.b * f.b);
        burnt = min(f.b, s.burn.x * (0.15 + f.g * f.g) * air * dt);
    }
    f.b = min(f.b - burnt, f.b / (1.0 + burnt * s.burn.w));
    f.g = min(f.g + burnt * s.burn.y, 2.0);
    f.r = f.r + burnt * s.burn.z;
    f.a = burnt / dt;
    f.g = f.g / (1.0 + s.fade.z * f.g * f.g * f.g * dt);
    f.g = max(f.g * exp(-s.fade.y * dt) - 0.02 * dt, 0.0);
    f.r = max(f.r * exp(-s.fade.w * dt) - s.more.x * dt, 0.0);
    f.b = max(f.b - 0.02 * dt, 0.0);

    let room = min(at, vec3<f32>(1.0) - at);
    let side = 1.0 - smoothstep(0.0, 0.08, min(room.x, room.z));
    let top = 1.0 - smoothstep(0.0, 0.16, at.y);
    let edge = max(side, top);
    f = vec4<f32>(f.rgb * exp(-14.0 * edge * edge * dt), f.a);
    f = select(min(f, vec4<f32>(64.0)), vec4<f32>(0.0), f < vec4<f32>(2e-4));
    textureStore(wide_out, c, f);
    if (max(f.r, max(f.g - 0.02, f.b)) > 1e-3) {
        return vec2<u32>(u32(max(f.g, f.b * 0.5) * 1000.0), u32(min(f.r, 64.0) * 1000.0)) + vec2<u32>(TOLD);
    }
    return vec2<u32>(0u);
}

fn mixed(n: u32) -> u32 {
    let a = n * 747796405u + 2891336453u;
    let b = ((a >> ((a >> 28u) + 4u)) ^ a) * 277803737u;
    return (b >> 22u) ^ b;
}

fn four_of(n: u32) -> vec4<f32> {
    let a = mixed(n);
    let b = mixed(a);
    let c = mixed(b);
    return vec4<f32>(vec4<u32>(a, b, c, mixed(c)) >> vec4<u32>(8u)) / 16777216.0;
}

fn heat_at(q: vec3<f32>) -> f32 {
    return textureSampleLevel(gas_in, clamped, q / s.cells.xyz, 0.0).g;
}

fn ember_start(r: vec4<f32>) -> vec3<f32> {
    if (emit_kind() != 0u) {
        return r.xyz * s.cells.xyz;
    }
    let m = s.middle.xyz;
    let y = m.y + s.reach.y * (0.4 - 3.0 * r.z);
    let turn = r.x * 6.2831853;
    let shape = u32(s.middle.w + 0.5);
    if (shape == 2u) {
        let thin = max(s.reach.x * 0.12, 1.5);
        return vec3<f32>(m.x + (r.x * 2.0 - 1.0) * s.reach.x, y, m.z + (r.y * 2.0 - 1.0) * thin);
    }
    let out = select(sqrt(r.y), 0.7 + 0.25 * r.y, shape == 1u) * s.reach.x;
    return vec3<f32>(m.x + cos(turn) * out, y, m.z + sin(turn) * out);
}

fn air_at(q: vec3<f32>) -> vec3<f32> {
    return textureSampleLevel(middle_in, clamped, q / s.cells.xyz, 0.0).xyz;
}

@compute @workgroup_size(64)
fn ember_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= EMBERS) {
        return;
    }
    let dt = s.cells.w;
    let first = u32(s.embers.x);
    let after = (i + EMBERS - first % EMBERS) % EMBERS;
    if (after < u32(s.embers.y)) {
        let n = (first + after) * 16u + u32(s.seed.x * 1024.0) * 7919u;
        var best = vec3<f32>(0.0);
        var hot: f32 = 0.0;
        for (var k = 0u; k < EMBER_TRIES; k = k + 1u) {
            let q = ember_start(four_of(n + k));
            let here = heat_at(q);
            if (here > hot) {
                hot = here;
                best = q;
            }
            if (here > EMBER_HEAT && emit_kind() == 0u) {
                break;
            }
        }
        let r = four_of(n + 9u);
        let life = s.embers.z * (0.25 + 1.5 * r.w * r.w) * select(0.0, 1.0, hot > EMBER_HEAT);
        let kick = vec3<f32>(r.x - 0.5, -0.25 - 0.75 * r.y * r.y, r.z - 0.5) * s.sparks.x;
        embers[i * 2u] = vec4<f32>(best, life);
        embers[i * 2u + 1u] = vec4<f32>(air_at(best) + kick, life);
        return;
    }
    let was = embers[i * 2u];
    if (was.w <= 0.0) {
        return;
    }
    let speed = embers[i * 2u + 1u];
    let own = four_of(i);
    let k = 1.6 / s.cells.x;
    let sway = stir(was.xyz * k * 2.6 + vec3<f32>(own.x, s.fine.w * 0.31, own.y)).xyz
        + stir(was.xyz * k * 7.0 + vec3<f32>(own.z, s.fine.w * 0.83, own.w)).xyz * 0.7;
    let to = air_at(was.xyz) + sway * s.sparks.y + vec3<f32>(0.0, s.sparks.z * (0.4 + 1.2 * own.x), 0.0);
    let grip = 1.0 - exp(-EMBER_GRIP * (0.35 + 1.3 * own.w) * dt);
    var v = mix(speed.xyz, to, grip);
    var q = was.xyz + (v + s.drift.xyz) * dt;
    if (q.y > s.cells.y - 0.4) {
        q.y = s.cells.y - 0.4;
        v = vec3<f32>(v.x * 0.5, 0.0, v.z * 0.5);
    }
    let inside = all(q > vec3<f32>(0.0)) && all(q < s.cells.xyz);
    embers[i * 2u] = vec4<f32>(q, select(0.0, was.w - dt, inside));
    embers[i * 2u + 1u] = vec4<f32>(v, speed.w);
}

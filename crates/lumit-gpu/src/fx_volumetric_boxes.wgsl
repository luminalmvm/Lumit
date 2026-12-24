const MAX_VOLUMES: u32 = 4u;
const VOLUME_STEPS: u32 = 512u;
const ROOM_STEPS: u32 = 256u;
const ROOM_TURNS: u32 = 64u;
const LIGHT_STEPS: u32 = 14u;
const FILL_STEPS: u32 = 4u;
const SURFACE_STEPS: u32 = 24u;
const OPAQUE: f32 = 0.004;
const NO_SURFACE: f32 = 60000.0;
const HOTTEST: f32 = 1.5;
const FIRE_TOP: f32 = 1.4;
const ROOM: i32 = 8;
const REACH: i32 = 4;
const WARP: f32 = 7.0;
const WARP_HOT: f32 = 0.5;
const FINER: f32 = 0.84;
const CORNER: f32 = 0.25;

struct Volume {
    to_box: array<vec4<f32>, 3>,
    cells: vec4<f32>,
    air: vec4<f32>,
    smoke: vec4<f32>,
    flame: vec4<f32>,
    base: vec4<f32>,
    detail: vec4<f32>,
    scatter: vec4<f32>,
    place: vec4<f32>,
};

@group(1) @binding(0) var<uniform> volumes: array<Volume, 4>;
@group(1) @binding(1) var fields0: texture_3d<f32>;
@group(1) @binding(2) var fields1: texture_3d<f32>;
@group(1) @binding(3) var fields2: texture_3d<f32>;
@group(1) @binding(4) var fields3: texture_3d<f32>;
@group(1) @binding(5) var lit0: texture_3d<f32>;
@group(1) @binding(6) var lit1: texture_3d<f32>;
@group(1) @binding(7) var lit2: texture_3d<f32>;
@group(1) @binding(8) var lit3: texture_3d<f32>;
@group(1) @binding(9) var no_shadow: texture_2d<f32>;
@group(1) @binding(11) var<uniform> which: vec4<u32>;
@group(1) @binding(12) var<uniform> lit_from: array<vec4<f32>, 4>;
@group(1) @binding(13) var noise_field: texture_3d<f32>;
@group(1) @binding(14) var noise_wrap: sampler;
@group(1) @binding(15) var<storage, read_write> rooms_out: array<atomic<u32>>;
@group(1) @binding(16) var<storage, read> rooms: array<u32>;
@group(1) @binding(17) var ramps: texture_2d<f32>;
@group(1) @binding(18) var one_in: texture_3d<f32>;
@group(1) @binding(19) var two_in: texture_3d<f32>;
@group(1) @binding(21) var gas_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(20) var wide_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(23) var middle_out: texture_storage_2d<rgba16float, write>;

fn rooms_each_way(i: u32) -> vec3<i32> {
    return (vec3<i32>(volumes[i].cells.xyz) + vec3<i32>(ROOM - 1)) / ROOM;
}

fn no_gas_near(i: u32, c: vec3<i32>) -> bool {
    let n = rooms_each_way(i);
    let room = c / ROOM;
    let at = u32(volumes[i].place.x) + u32(room.x + (room.y + room.z * n.y) * n.x);
    return atomicLoad(&rooms_out[at]) == 0u && atomicLoad(&rooms_out[at + u32(n.x * n.y * n.z)]) == 0u;
}

fn into_box(i: u32, q: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(dot(volumes[i].to_box[0], q), dot(volumes[i].to_box[1], q),
        dot(volumes[i].to_box[2], q));
}

fn near_side(i: u32, at: vec3<f32>) -> f32 {
    let w = volumes[i].air.w;
    if (w <= 0.0) {
        return 1.0;
    }
    let side = min(min(at.x, 1.0 - at.x), min(at.z, 1.0 - at.z));
    return smoothstep(0.0, w, side) * smoothstep(0.0, w * 5.0 / 3.0, at.y);
}

fn volume_raw(i: u32, at: vec3<f32>) -> vec4<f32> {
    switch (i) {
        case 0u: { return textureSampleLevel(fields0, square_sampler, at, 0.0); }
        case 1u: { return textureSampleLevel(fields1, square_sampler, at, 0.0); }
        case 2u: { return textureSampleLevel(fields2, square_sampler, at, 0.0); }
        default: { return textureSampleLevel(fields3, square_sampler, at, 0.0); }
    }
}

fn volume_slab(i: u32, slab: f32, at: vec3<f32>) -> vec4<f32> {
    let deep = volumes[i].air.z;
    let q = vec3<f32>(at.xy, (clamp(at.z * deep, 0.5, deep - 0.5) / deep + slab) / 3.0);
    switch (i) {
        case 0u: { return textureSampleLevel(lit0, square_sampler, q, 0.0); }
        case 1u: { return textureSampleLevel(lit1, square_sampler, q, 0.0); }
        case 2u: { return textureSampleLevel(lit2, square_sampler, q, 0.0); }
        default: { return textureSampleLevel(lit3, square_sampler, q, 0.0); }
    }
}

fn ramp_at(i: u32, hot: f32, kind: f32) -> vec4<f32> {
    let across = clamp(hot, 0.0, HOTTEST) / HOTTEST;
    return textureSampleLevel(ramps, square_sampler,
        vec2<f32>(across, (f32(i) * 2.0 + kind + 0.5) / 8.0), 0.0);
}

fn box_span(i: u32, o: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
    let a = into_box(i, vec4<f32>(o, 1.0));
    let b = into_box(i, vec4<f32>(d, 0.0));
    let safe = select(b, vec3<f32>(1e-12), abs(b) < vec3<f32>(1e-12));
    let t0 = -a / safe;
    let t1 = (vec3<f32>(1.0) - a) / safe;
    let lo = min(t0, t1);
    let hi = max(t0, t1);
    return vec2<f32>(max(lo.x, max(lo.y, lo.z)), min(hi.x, min(hi.y, hi.z)));
}

@compute @workgroup_size(4, 4, 4)
fn smoke_rooms(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = which.x;
    let c = vec3<i32>(gid);
    if (any(c >= vec3<i32>(volumes[i].cells.xyz))) {
        return;
    }
    let f = textureLoad(one_in, c, 0);
    let heat = u32(min(f.g, 64.0) * 1000.0);
    let thick = u32(min(f.r, 64.0) * 1000.0);
    if (heat == 0u && thick == 0u) {
        return;
    }
    let n = rooms_each_way(i);
    let first = u32(volumes[i].place.x);
    let all = u32(n.x * n.y * n.z);
    let l = c % ROOM;
    let side = select(vec3<i32>(0), vec3<i32>(1), l >= vec3<i32>(ROOM - REACH))
        - select(vec3<i32>(0), vec3<i32>(1), l < vec3<i32>(REACH));
    for (var k = 0; k < 8; k = k + 1) {
        let o = vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        let to = c / ROOM + o * side;
        if (any(o * abs(side) != o) || any(to < vec3<i32>(0)) || any(to >= n)) {
            continue;
        }
        let at = first + u32(to.x + (to.y + to.z * n.y) * n.x);
        atomicMax(&rooms_out[at], heat);
        atomicMax(&rooms_out[at + all], thick);
    }
}

@compute @workgroup_size(4, 4, 4)
fn box_soft(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = textureDimensions(gas_out);
    if (any(gid >= n)) {
        return;
    }
    let i = which.x;
    let at = (vec3<f32>(gid) + vec3<f32>(0.5)) / vec3<f32>(n);
    let f = textureSampleLevel(one_in, square_sampler, at, 0.0) * near_side(i, at);
    let fire = ramp_at(i, f.g - volumes[i].flame.x, 0.0);
    let glow = sqrt(max(fire.rgb * fire.a, vec3<f32>(0.0))) * volumes[i].flame.y;
    textureStore(gas_out, vec3<i32>(gid), vec4<f32>(glow, f.r));
}

fn eighth(k: i32) -> vec3<f32> {
    return vec3<f32>(f32(k & 1), f32((k >> 1u) & 1), f32(k >> 2u)) * 2.0 - vec3<f32>(1.0);
}

@compute @workgroup_size(4, 4, 4)
fn box_shrink(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = textureDimensions(gas_out);
    if (any(gid >= n)) {
        return;
    }
    let at = (vec3<f32>(gid) + vec3<f32>(0.5)) / vec3<f32>(n);
    let d = 0.5 / vec3<f32>(n);
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k = k + 1) {
        sum = sum + textureSampleLevel(one_in, square_sampler, at + eighth(k) * d, 0.0);
    }
    textureStore(gas_out, vec3<i32>(gid), sum * 0.125);
}

var<workgroup> even_some: atomic<u32>;

fn even_room(lane: u32, wid: vec3<u32>) -> bool {
    let i = which.x;
    if (which.y == 0u) {
        return lane == 0u && !no_gas_near(i, vec3<i32>(wid) * 4);
    }
    let room = vec3<i32>(wid) + vec3<i32>(vec3<u32>(lane % 3u, (lane / 3u) % 3u, lane / 9u)) - vec3<i32>(1);
    return lane < 27u && all(room >= vec3<i32>(0)) && all(room < rooms_each_way(i)) && !no_gas_near(i, room * ROOM);
}

@compute @workgroup_size(4, 4, 4)
fn box_even(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let n = textureDimensions(one_in);
    if (lane == 0u) {
        atomicStore(&even_some, 0u);
    }
    workgroupBarrier();
    if (even_room(lane, wid)) {
        atomicStore(&even_some, 1u);
    }
    workgroupBarrier();
    let bare = atomicLoad(&even_some) == 0u;
    if (any(gid >= n)) {
        return;
    }
    let to = vec3<i32>(gid + vec3<u32>(0u, 0u, which.y * n.z));
    if (bare) {
        textureStore(gas_out, to, vec4<f32>(0.0));
        return;
    }
    let at = (vec3<f32>(gid) + vec3<f32>(0.5)) / vec3<f32>(n);
    let d = 1.0 / (3.0 * vec3<f32>(n));
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k = k + 1) {
        sum = sum + textureSampleLevel(one_in, square_sampler, at + eighth(k) * d, 0.0);
    }
    textureStore(gas_out, to, sum * 0.125);
}

@compute @workgroup_size(4, 4, 4)
fn box_widen(@builtin(global_invocation_id) gid: vec3<u32>) {
    let n = textureDimensions(gas_out);
    if (any(gid >= n)) {
        return;
    }
    let at = (vec3<f32>(gid) + vec3<f32>(0.5)) / vec3<f32>(n);
    let d = 0.75 / vec3<f32>(textureDimensions(two_in));
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k = k + 1) {
        sum = sum + textureSampleLevel(two_in, square_sampler, at + eighth(k) * d, 0.0);
    }
    let own = textureSampleLevel(one_in, square_sampler, at, 0.0);
    textureStore(gas_out, vec3<i32>(gid), own + sum * 0.1125);
}

fn soft_depth(i: u32, pos: vec3<f32>, dir: vec3<f32>, far: f32, steps: u32) -> f32 {
    let s = box_span(i, pos, dir);
    let a = max(s.x, 0.0);
    let b = min(s.y, far);
    if (b <= a) {
        return 0.0;
    }
    let o = into_box(i, vec4<f32>(pos, 1.0));
    let d = into_box(i, vec4<f32>(dir, 0.0));
    var sum: f32 = 0.0;
    var was = a;
    for (var k: u32 = 0u; k < steps; k = k + 1u) {
        let x = (f32(k) + 1.0) / f32(steps);
        let t = a + (b - a) * x * x;
        sum = sum + volume_raw(i, o + d * (was + t) * 0.5).a * (t - was);
        was = t;
    }
    return sum * volumes[i].cells.w;
}

fn soft_shadow(pos: vec3<f32>, dir: vec3<f32>, far: f32) -> f32 {
    var depth: f32 = 0.0;
    let count = min(u32(h.view.w), MAX_VOLUMES);
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        depth = depth + soft_depth(i, pos, dir, far, LIGHT_STEPS) * volumes[i].smoke.a;
    }
    return depth;
}

fn lobe(g: f32, c: f32) -> f32 {
    return (1.0 - g * g) / pow(max(1.0 + g * g - 2.0 * g * c, 1e-4), 1.5);
}

fn past_smoke(i: u32, tau: f32, c: f32) -> f32 {
    var a: f32 = 1.0;
    var b: f32 = 1.0;
    var g = volumes[i].scatter.x;
    var got: f32 = 0.0;
    for (var o = 0; o < 4; o = o + 1) {
        got = got + a * mix(lobe(g, c), lobe(-0.25, c), 0.35) * exp(-tau * b);
        a = a * 0.92 * volumes[i].scatter.y;
        b = b * 0.32;
        g = g * 0.55;
    }
    return got;
}

fn gas_in_reach(i: u32, at: vec3<f32>) -> f32 {
    let cells = volumes[i].cells.xyz;
    if (no_gas_near(i, vec3<i32>(at * cells))) {
        return 0.0;
    }
    let least = least_of(i, length(lit_from[0].xyz) / cells.x);
    for (var k = 0; k < 27; k = k + 1) {
        let o = vec3<f32>(f32(k % 3), f32((k / 3) % 3), f32(k / 9)) - vec3<f32>(1.0);
        let f = textureSampleLevel(one_in, square_sampler, at + o * 2.0 / cells, 0.0);
        if (gas_shows(i, f, least)) {
            return 1.0;
        }
    }
    return 0.0;
}

@compute @workgroup_size(4, 4, 4)
fn smoke_lit(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = which.x;
    let size = vec3<u32>(volumes[i].air.xyz);
    if (any(gid >= size)) {
        return;
    }
    let at = (vec3<f32>(gid) + vec3<f32>(0.5)) / vec3<f32>(size);
    let near = textureSampleLevel(two_in, square_sampler, at, 0.0);
    let some = gas_in_reach(i, at);
    if (volume_raw(i, at).a <= 0.0 && near.a <= 1e-4) {
        textureStore(gas_out, vec3<i32>(gid), vec4<f32>(0.0, 0.0, 0.0, some));
        return;
    }
    let pos = lit_from[0].xyz * at.x + lit_from[1].xyz * at.y + lit_from[2].xyz * at.z
        + lit_from[3].xyz;
    let look = normalise(pos - h.eye.xyz);
    let live = min(u32(p.normal.w), MAX_LIT_LIGHTS);
    var sum = vec3<f32>(0.0);
    var all_light = vec3<f32>(0.0);
    var flat_light = vec3<f32>(0.0);
    if (live == 0u) {
        let key = normalise(lit_from[0].xyz * -0.31 - lit_from[1].xyz * 0.69 + lit_from[2].xyz * 0.23);
        let rim = normalise(lit_from[0].xyz * 0.47 - lit_from[1].xyz * 0.09 + lit_from[2].xyz * 0.32);
        let warm = vec3<f32>(1.56, 1.47, 1.32);
        sum = warm * past_smoke(i, soft_shadow(pos, key, 1e7), dot(key, look))
            + vec3<f32>(0.21, 0.25, 0.36) * past_smoke(i, soft_shadow(pos, rim, 1e7), dot(rim, look));
        all_light = warm;
    }
    for (var j: u32 = 0u; j < live; j = j + 1u) {
        let l = p.lights[j];
        let kind = u32(l.flags.x + 0.5);
        if (kind == 3u) {
            flat_light = flat_light + l.colour.rgb;
            continue;
        }
        var to_light = vec3<f32>(0.0);
        let strength = arrival(pos, l, &to_light);
        if (strength <= 0.0) {
            continue;
        }
        var through = vec3<f32>(1.0);
        if (l.shadow.x > 0.0) {
            let past = transmitted(pos, l) * mapped(pos, vec3<f32>(0.0), l);
            through = 1.0 - l.shadow.x * (1.0 - past);
        }
        let dir = normalise(to_light);
        let far = select(length(to_light), 1e7, kind == 2u);
        let bright = l.colour.rgb * strength;
        all_light = all_light + bright;
        sum = sum + bright * through * past_smoke(i, soft_shadow(pos, dir, far), dot(dir, look));
    }
    let fill = all_light * volumes[i].scatter.z * 0.6 + flat_light;
    if (any(fill > vec3<f32>(0.0))) {
        let reach = length(lit_from[0].xyz) * 0.22;
        var open: f32 = 0.0;
        for (var k = 0; k < 6; k = k + 1) {
            var way = vec3<f32>(0.0);
            way[k / 2] = select(-1.0, 1.0, (k & 1) == 0);
            way = normalise(way + vec3<f32>(0.31, -0.23, 0.17));
            let tau = soft_depth(i, pos, way, reach, FILL_STEPS) * volumes[i].smoke.a;
            open = open + (0.65 - 0.35 * way.y) * exp(-tau * 0.7);
        }
        sum = sum + fill * open * 0.1667;
    }
    sum = sum + near.rgb * volumes[i].scatter.w;
    textureStore(gas_out, vec3<i32>(gid), vec4<f32>(min(sum, vec3<f32>(60000.0)), some));
}

fn volume_depth(i: u32, pos: vec3<f32>, dir: vec3<f32>, far: f32, jit: f32, steps: u32) -> f32 {
    let s = box_span(i, pos, dir);
    let a = max(s.x, 0.0);
    let b = min(s.y, far);
    if (b <= a) {
        return 0.0;
    }
    let o = into_box(i, vec4<f32>(pos, 1.0));
    let d = into_box(i, vec4<f32>(dir, 0.0));
    let dt = (b - a) / f32(steps);
    var sum: f32 = 0.0;
    for (var k: u32 = 0u; k < steps; k = k + 1u) {
        let at = o + d * (a + (f32(k) + jit) * dt);
        sum = sum + volume_raw(i, at).r * near_side(i, at);
    }
    return sum * volumes[i].cells.w * dt;
}

fn light_past_smoke(tau: f32) -> f32 {
    return max(exp(-tau), 0.25 * exp(-tau * 0.25));
}

fn volume_shadow(pos: vec3<f32>, jit: f32) -> f32 {
    var direct: f32 = 0.0;
    var kept: f32 = 0.0;
    var flat_light: f32 = 0.0;
    let live = min(u32(p.normal.w), MAX_LIT_LIGHTS);
    let count = min(u32(h.view.w), MAX_VOLUMES);
    for (var j: u32 = 0u; j < live; j = j + 1u) {
        let l = p.lights[j];
        let kind = u32(l.flags.x + 0.5);
        let bright = dot(l.colour.rgb, vec3<f32>(1.0 / 3.0));
        if (kind == 3u) {
            flat_light = flat_light + bright;
            continue;
        }
        var to_light = vec3<f32>(0.0);
        let strength = arrival(pos, l, &to_light);
        if (strength <= 0.0) {
            continue;
        }
        let dir = normalise(to_light);
        let far = select(length(to_light), 1e7, kind == 2u);
        var tau: f32 = 0.0;
        for (var i: u32 = 0u; i < count; i = i + 1u) {
            tau = tau + volume_depth(i, pos, dir, far, jit, SURFACE_STEPS) * volumes[i].smoke.a;
        }
        direct = direct + bright * strength;
        kept = kept + bright * strength * light_past_smoke(tau);
    }
    if (direct <= 0.0) {
        return 1.0;
    }
    return (flat_light + kept) / (flat_light + direct);
}

struct VolumeSeen {
    light: vec3<f32>,
    left: f32,
    first: f32,
    last: f32,
    middle: vec2<f32>,
};

struct Gas {
    made: vec3<f32>,
    thick: f32,
    fire: vec3<f32>,
    hot: f32,
};

struct Least {
    hot: f32,
    thick: f32,
};

fn least_of(i: u32, step_px: f32) -> Least {
    return Least(volumes[i].flame.x / (1.0 + 0.5 * volumes[i].detail.y),
        min(2e-3 / max(volumes[i].cells.w * step_px, 1e-6), 1.0));
}

fn gas_shows(i: u32, f: vec4<f32>, least: Least) -> bool {
    return f.r > least.thick || f.g > least.hot * 0.5 || (volumes[i].base.w > 0.0 && f.b > 0.02);
}

fn room_empty(i: u32, room: vec3<i32>, n: vec3<i32>, least: Least) -> bool {
    let at = u32(volumes[i].place.x) + u32(room.x + (room.y + room.z * n.y) * n.x);
    return rooms[at] <= u32(least.hot * 1000.0)
        && rooms[at + u32(n.x * n.y * n.z)] <= u32(least.thick * 1000.0);
}

fn ray_corner(jit: f32) -> vec3<f32> {
    let k = u32(jit * 4.0);
    let y = k & 1u;
    let side = vec2<f32>(f32((k >> 1u) ^ y), f32(y)) * 2.0 - vec2<f32>(1.0);
    return vec3<f32>(side, side.x * side.y) * CORNER;
}

fn grain_in(i: u32, at: vec3<f32>, m: vec4<f32>, turn: f32, jit: f32) -> vec4<f32> {
    let sheared = 0.75 * log2(max(m.w * 3.0 - 2.0, 1.0));
    let level = floor(sheared + jit);
    let p = (at * volumes[i].air.xyz + m.xyz) * volumes[i].detail.z
        + fract(turn * vec3<f32>(0.8191725, 0.6710436, 0.5497005));
    return textureSampleLevel(noise_field, noise_wrap, p, level) * 2.0
        + textureSampleLevel(noise_field, noise_wrap, p * 2.83 + vec3<f32>(0.31), level + 1.0) * FINER;
}

fn grain_at(i: u32, at: vec3<f32>, jit: f32) -> vec4<f32> {
    if (volumes[i].place.y < 0.5) {
        return grain_in(i, at, vec4<f32>(0.0, volumes[i].detail.w, 0.0, 1.0), 0.0, jit);
    }
    let turns = volumes[i].place.z;
    let share = volumes[i].place.w;
    return grain_in(i, at, volume_slab(i, 1.0, at), floor(turns), jit) * share
        + grain_in(i, at, volume_slab(i, 2.0, at), floor(turns + 0.5) + 0.5, jit) * sqrt(1.0 - share * share);
}

fn gas_at(i: u32, at: vec3<f32>, aside: vec3<f32>, least: Least, step_px: f32, before: f32, jit: f32) -> Gas {
    var gas = Gas(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), -1.0);
    let lit = volume_slab(i, 0.0, at);
    if (lit.a <= 0.0) {
        return gas;
    }
    let cells = volumes[i].cells.xyz;
    let warp = WARP * volumes[i].detail.x * mix(1.0, WARP_HOT, smoothstep(-0.05, 0.25, before));
    let grain = grain_at(i, at, jit);
    let f = volume_raw(i, at + (aside + grain.yzw * warp) / cells) * near_side(i, at);
    if (!gas_shows(i, f, least)) {
        return gas;
    }
    let base = volumes[i].base.w;
    let dense = max(f.r + grain.x * volumes[i].detail.x * f.r / (0.5 + 2.0 * f.r), 0.0) * min(f.r * 50.0, 1.0);
    gas.hot = f.g * (1.0 + grain.y * volumes[i].detail.y) - volumes[i].flame.x;
    let was = select(gas.hot, before, before > -1.0);
    if (gas.hot > 0.0 || was > 0.0) {
        if (abs(gas.hot - was) > 0.03) {
            gas.fire = (ramp_at(i, gas.hot, 1.0).rgb - ramp_at(i, was, 1.0).rgb) / (gas.hot - was);
        } else {
            gas.fire = ramp_at(i, (gas.hot + was) * 0.5, 0.0).rgb;
        }
        gas.fire = gas.fire * volumes[i].flame.y;
    }
    if (base > 0.0) {
        let blue = f.b * smoothstep(0.1, 0.6, f.g);
        gas.fire = gas.fire + volumes[i].base.rgb * blue * blue * base;
    }
    gas.thick = dense * volumes[i].cells.w * (1.0 - 0.85 * smoothstep(0.0, 0.5, gas.hot));
    if (gas.thick * step_px > 1e-4) {
        gas.made = volumes[i].smoke.rgb * lit.rgb * gas.thick;
    }
    return gas;
}

fn fire_seen(i: u32, fire: vec3<f32>) -> vec3<f32> {
    let most = max(fire.r, max(fire.g, fire.b));
    if (most <= 0.0) {
        return vec3<f32>(0.0);
    }
    let each = FIRE_TOP * (vec3<f32>(1.0) - exp(-fire / FIRE_TOP));
    let even = fire * (FIRE_TOP * (1.0 - exp(-most / FIRE_TOP)) / most);
    return mix(even, each, volumes[i].flame.w) * volumes[i].flame.z;
}

fn nothing_seen() -> VolumeSeen {
    return VolumeSeen(vec3<f32>(0.0), 1.0, 1e30, -1e30, vec2<f32>(0.0));
}

fn weighed(made: f32, fire: vec3<f32>, t: f32) -> vec2<f32> {
    let share = made + dot(fire, vec3<f32>(1.0 / 3.0));
    return vec2<f32>(share * t, share);
}

fn volume_ray(d: vec3<f32>, dl: f32, end: f32, jit: f32) -> VolumeSeen {
    let span = box_span(0u, h.eye.xyz, d);
    let a = max(span.x, 0.0);
    let b = min(span.y, end);
    if (b <= a) {
        return nothing_seen();
    }
    let way = into_box(0u, vec4<f32>(d, 0.0));
    let from_eye = into_box(0u, vec4<f32>(h.eye.xyz, 1.0));
    let dt = 1.0 / max(length(way * volumes[0].cells.xyz), 1e-9);
    let step_px = dt * dl;
    let least = least_of(0u, step_px);
    let n = rooms_each_way(0u);
    let size = volumes[0].cells.xyz / f32(ROOM);
    let go = way * size;
    let safe = select(go, vec3<f32>(1e-12), abs(go) < vec3<f32>(1e-12));
    let ahead = select(vec3<f32>(0.0), vec3<f32>(1.0), safe > vec3<f32>(0.0));
    let start = from_eye * size;
    var light = vec3<f32>(0.0);
    var fire = vec3<f32>(0.0);
    var left: f32 = 1.0;
    var t = a + dt * jit;
    var before: f32 = -1.0;
    let aside = ray_corner(jit);
    var middle = vec2<f32>(0.0);
    for (var j: u32 = 0u; j < ROOM_STEPS && t < b; j = j + 1u) {
        let room = clamp(vec3<i32>(floor(start + go * t)), vec3<i32>(0), n - vec3<i32>(1));
        let far = (vec3<f32>(room) + ahead - start) / safe;
        let out_t = min(min(far.x, min(far.y, far.z)), b);
        if (room_empty(0u, room, n, least)) {
            t = t + (floor(max(out_t - t, 0.0) / dt) + 1.0) * dt;
            before = -1.0;
            continue;
        }
        for (var turn: u32 = 0u; turn < ROOM_TURNS; turn = turn + 1u) {
            let gas = gas_at(0u, from_eye + way * t, aside, least, step_px, before, jit);
            before = gas.hot;
            let thick = gas.thick * step_px;
            if (thick > 1e-4) {
                let through = exp(-thick);
                let k = left * (1.0 - through) / gas.thick;
                light = light + gas.made * k;
                fire = fire + gas.fire * k;
                middle = middle + weighed(gas.thick * k, gas.fire * k, t);
                left = left * through;
            } else {
                fire = fire + gas.fire * (left * step_px);
                middle = middle + weighed(0.0, gas.fire * (left * step_px), t);
            }
            t = t + dt;
            if (t >= out_t || left < OPAQUE) {
                break;
            }
        }
        if (left < OPAQUE) {
            left = 0.0;
            break;
        }
    }
    return VolumeSeen(light + fire_seen(0u, fire), left, a, b, middle);
}

fn room_lasts(i: u32, at: vec3<f32>, along: vec3<f32>, least: Least) -> f32 {
    let n = rooms_each_way(i);
    let size = volumes[i].cells.xyz / f32(ROOM);
    let q = at * size;
    let g = clamp(vec3<i32>(floor(q)), vec3<i32>(0), n - vec3<i32>(1));
    let way = along * size;
    let safe = select(way, vec3<f32>(1e-12), abs(way) < vec3<f32>(1e-12));
    let wall = vec3<f32>(g) + select(vec3<f32>(0.0), vec3<f32>(1.0), safe > vec3<f32>(0.0));
    let far = (wall - q) / safe;
    let lasts = max(min(far.x, min(far.y, far.z)), 1e-9);
    return select(-lasts, lasts, room_empty(i, g, n, least));
}

fn volumes_ray(d: vec3<f32>, dl: f32, end: f32, jit: f32) -> VolumeSeen {
    var seen = nothing_seen();
    let count = min(u32(h.view.w), MAX_VOLUMES);
    if (count == 1u) {
        return volume_ray(d, dl, end, jit);
    }
    var spans: array<vec2<f32>, 4>;
    var ways: array<vec3<f32>, 4>;
    var fires: array<vec3<f32>, 4>;
    var hots: array<f32, 4>;
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        let s = box_span(i, h.eye.xyz, d);
        spans[i] = vec2<f32>(max(s.x, 0.0), min(s.y, end));
        ways[i] = into_box(i, vec4<f32>(d, 0.0));
        fires[i] = vec3<f32>(0.0);
        hots[i] = -1.0;
    }
    var from_t: f32 = 0.0;
    let aside = ray_corner(jit);
    for (var lots: u32 = 0u; lots < count; lots = lots + 1u) {
        var a: f32 = 1e30;
        var b: f32 = -1e30;
        for (var i: u32 = 0u; i < count; i = i + 1u) {
            let lo = max(spans[i].x, from_t);
            if (spans[i].y > lo && lo < a) {
                a = lo;
                b = spans[i].y;
            }
        }
        if (b <= a) {
            break;
        }
        var rate: f32 = 0.0;
        for (var k: u32 = 0u; k < count; k = k + 1u) {
            for (var i: u32 = 0u; i < count; i = i + 1u) {
                if (spans[i].y > spans[i].x && spans[i].x <= b && spans[i].y >= a) {
                    b = max(b, spans[i].y);
                    rate = max(rate, length(ways[i] * volumes[i].cells.xyz));
                }
            }
        }
        let steps = clamp(u32(ceil((b - a) * rate)), 4u, VOLUME_STEPS);
        let dt = (b - a) / f32(steps);
        let step_px = dt * dl;
        seen.first = min(seen.first, a);
        seen.last = max(seen.last, b);
        var busy: f32 = -1e30;
        var quiet: f32 = -1e30;
        for (var s: u32 = 0u; s < steps; s = s + 1u) {
            let t = a + (f32(s) + jit) * dt;
            if (t < quiet) {
                s = max(s, u32(max((quiet - a) / dt - jit - 2.0, 0.0)));
                continue;
            }
            if (t >= busy) {
                var clear = 1e30;
                for (var i: u32 = 0u; i < count; i = i + 1u) {
                    if (t < spans[i].x) {
                        clear = min(clear, spans[i].x - t);
                    } else if (t <= spans[i].y) {
                        let at = into_box(i, vec4<f32>(h.eye.xyz + d * t, 1.0));
                        let lasts = room_lasts(i, at, ways[i], least_of(i, step_px));
                        clear = min(clear, lasts);
                        if (lasts < 0.0) {
                            busy = t - lasts;
                            break;
                        }
                    }
                }
                if (clear > 0.0) {
                    quiet = t + clear;
                    continue;
                }
            }
            var thick: f32 = 0.0;
            var made = vec3<f32>(0.0);
            var now: array<vec3<f32>, 4>;
            for (var i: u32 = 0u; i < count; i = i + 1u) {
                now[i] = vec3<f32>(0.0);
                if (t < spans[i].x || t > spans[i].y) {
                    continue;
                }
                let at = into_box(i, vec4<f32>(h.eye.xyz + d * t, 1.0));
                let gas = gas_at(i, at, aside, least_of(i, step_px), step_px, hots[i], jit);
                hots[i] = gas.hot;
                thick = thick + gas.thick;
                made = made + gas.made;
                now[i] = gas.fire;
            }
            let through = exp(-thick * step_px);
            let k = seen.left * select(step_px, (1.0 - through) / max(thick, 1e-9), thick * step_px > 1e-4);
            seen.light = seen.light + made * k;
            for (var i: u32 = 0u; i < count; i = i + 1u) {
                fires[i] = fires[i] + now[i] * k;
                seen.middle = seen.middle + weighed(0.0, now[i] * k, t);
            }
            seen.middle = seen.middle + weighed(thick * k, vec3<f32>(0.0), t);
            seen.left = seen.left * through;
            if (seen.left < OPAQUE) {
                break;
            }
        }
        if (seen.left < OPAQUE) {
            break;
        }
        from_t = b;
    }
    for (var i: u32 = 0u; i < count; i = i + 1u) {
        seen.light = seen.light + fire_seen(i, fires[i]);
    }
    return seen;
}

fn past_volumes(t: f32, seen: VolumeSeen) -> f32 {
    if (seen.left >= 1.0) {
        return 1.0;
    }
    return mix(1.0, seen.left, clamp((t - seen.first) / max(seen.last - seen.first, 1e-6), 0.0, 1.0));
}

fn box_jitter(x: u32, y: u32) -> f32 {
    return (f32((x ^ y) & 1u) * 2.0 + f32(y & 1u) + 0.5) * 0.25;
}

@compute @workgroup_size(8, 8)
fn boxes_march(@builtin(global_invocation_id) gid: vec3<u32>) {
    let size = textureDimensions(wide_out);
    if (gid.x >= size.x || gid.y >= size.y) {
        return;
    }
    let ray = ray_of(gid);
    textureStore(wide_out, vec2<i32>(gid.xy), march_ray(gid, ray));
    if (h.grain[2].w > 0.5) {
        let m = ray.seen.middle;
        textureStore(middle_out, vec2<i32>(gid.xy),
            vec4<f32>(select(0.0, m.x / max(m.y, 1e-9), m.y > 1e-3), 0.0, 0.0, 0.0));
    }
}

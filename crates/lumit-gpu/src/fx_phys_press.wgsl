struct PressGrid {
    cells: vec4<u32>,
    low: vec4<f32>,
    high: vec4<f32>,
};

const PRESS_TILE: vec3<i32> = vec3<i32>(8, 8, 4);
const PRESS_EASES: u32 = 8u;
const PRESS_POOL: u32 = 1024u;
const PRESS_SETTLES: u32 = 16u;
const PRESS_OVER: f32 = 1.15;
const PRESS_PUSH: f32 = 1.5;

@group(0) @binding(0) var<uniform> press_fine: PressGrid;
@group(0) @binding(1) var<uniform> press_wide: PressGrid;
@group(0) @binding(2) var<storage, read> press_was: array<f32>;
@group(0) @binding(3) var<storage, read> press_due: array<f32>;
@group(0) @binding(4) var<storage, read_write> press_now: array<f32>;
@group(0) @binding(5) var<storage, read_write> press_more: array<f32>;

fn press_inside(g: PressGrid, c: vec3<i32>) -> bool {
    return all(c >= vec3<i32>(0)) && all(c < vec3<i32>(g.cells.xyz));
}

fn press_at(g: PressGrid, c: vec3<i32>) -> u32 {
    let n = vec3<i32>(g.cells.xyz);
    return u32((c.z * n.y + c.y) * n.x + c.x);
}

fn press_solid(g: PressGrid, c: vec3<i32>) -> bool {
    if (s.cells.w == 0u) {
        return false;
    }
    let p = (s.origin.w * g.low.w) * (vec3<f32>(c) + 0.5) + s.origin.xyz;
    let reach = (abs(s.up.x) + abs(s.up.y) + abs(s.up.z)) * (s.origin.w * (g.low.w - 1.0) * 0.5);
    return phys_dot(s.up.xyz, p) + reach < s.up.w;
}

fn press_open(g: PressGrid, c: vec3<i32>) -> bool {
    return press_inside(g, c) && !press_solid(g, c);
}

fn press_side(g: PressGrid, q: vec3<i32>, beyond: f32) -> f32 {
    if (!press_inside(g, q)) {
        return beyond;
    }
    return select(1.0, 0.0, press_solid(g, q));
}

fn press_sides(g: PressGrid, c: vec3<i32>) -> f32 {
    let x = vec3<i32>(1, 0, 0);
    let y = vec3<i32>(0, 1, 0);
    let z = vec3<i32>(0, 0, 1);
    return press_side(g, c + x, g.high.x) + press_side(g, c - x, g.low.x)
        + press_side(g, c + y, g.high.y) + press_side(g, c - y, g.low.y)
        + press_side(g, c + z, g.high.z) + press_side(g, c - z, g.low.z);
}

fn press_area(g: PressGrid) -> f32 {
    let h = s.origin.w * g.low.w;
    return h * h;
}

fn press_gathered(q: vec3<i32>) -> f32 {
    let g = press_fine;
    var sum = 0.0;
    var flux = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        let c = q * 2 + o;
        if (!press_open(g, c)) {
            continue;
        }
        let i = press_at(g, c);
        let p = press_was[i];
        sum = sum + press_due[i];
        for (var a = 0; a < 3; a++) {
            var d = vec3<i32>(0);
            d[a] = o[a] * 2 - 1;
            let out = c + d;
            if (!press_inside(g, out)) {
                flux = flux - select(g.low[a], g.high[a], d[a] > 0) * p;
            } else if (!press_solid(g, out)) {
                flux = flux + (press_was[press_at(g, out)] - p);
            }
            if (!press_inside(g, c - d)) {
                flux = flux - g.high[a] * p;
            }
        }
    }
    return (sum - flux / press_area(g)) * 0.125;
}

fn press_mix(near: f32, far: f32) -> f32 {
    return (far - near) * 0.25 + near;
}

fn press_far(q: vec3<i32>, own: f32) -> f32 {
    if (!press_inside(press_wide, q)) {
        return 0.0;
    }
    if (press_solid(press_wide, q)) {
        return own;
    }
    return press_was[press_at(press_wide, q)];
}

fn press_raised(c: vec3<i32>) -> f32 {
    if (!press_open(press_fine, c)) {
        return 0.0;
    }
    let q = c / 2;
    let d = (c & vec3<i32>(1)) * 2 - 1;
    let own = press_was[press_at(press_wide, q)];
    let x0 = press_mix(own, press_far(q + vec3<i32>(d.x, 0, 0), own));
    let x1 = press_mix(press_far(q + vec3<i32>(0, d.y, 0), own), press_far(q + vec3<i32>(d.x, d.y, 0), own));
    let x2 = press_mix(press_far(q + vec3<i32>(0, 0, d.z), own), press_far(q + vec3<i32>(d.x, 0, d.z), own));
    let x3 = press_mix(press_far(q + vec3<i32>(0, d.y, d.z), own), press_far(q + d, own));
    return press_mix(press_mix(x0, x1), press_mix(x2, x3)) + press_more[press_at(press_fine, c)];
}

fn press_held(c: vec3<i32>) -> f32 {
    if (!press_open(press_fine, c)) {
        return 0.0;
    }
    return press_was[press_at(press_fine, c)];
}

var<workgroup> press_near: array<f32, 600>;

fn press_spot(l: vec3<i32>) -> u32 {
    return u32(((l.z + 1) * 10 + l.y + 1) * 10 + l.x + 1);
}

fn press_rim(i: i32) -> vec3<i32> {
    if (i < 128) {
        return vec3<i32>(i & 7, (i >> 3u) & 7, select(-1, 4, i >= 64));
    }
    if (i < 192) {
        return vec3<i32>(i & 7, select(-1, 8, i >= 160), (i >> 3u) & 3);
    }
    return vec3<i32>(select(-1, 8, i >= 224), i & 7, (i >> 3u) & 3);
}

fn press_smooth(g: PressGrid, c: vec3<i32>, l: vec3<i32>, due: f32) -> f32 {
    let me = press_spot(l);
    let sides = press_sides(g, c);
    let moves = press_open(g, c) && sides > 0.0;
    let pull = press_area(g) * due;
    let share = 1.0 / max(sides, 1.0);
    let colour = u32(c.x + c.y + c.z) & 1u;
    for (var k = 0u; k < PRESS_EASES; k++) {
        workgroupBarrier();
        if (moves && colour == (k & 1u)) {
            let sum = press_near[me + 1u] + press_near[me - 1u] + press_near[me + 10u] + press_near[me - 10u]
                + press_near[me + 100u] + press_near[me - 100u];
            let p = press_near[me];
            press_near[me] = PRESS_OVER * ((sum - pull) * share - p) + p;
        }
    }
    return press_near[me];
}

@compute @workgroup_size(8, 8, 4)
fn press_ease(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let base = vec3<i32>(wid) * PRESS_TILE;
    let l = vec3<i32>(lid);
    let c = base + l;
    let rim = press_rim(i32(lane));
    press_near[press_spot(l)] = press_held(c);
    press_near[press_spot(rim)] = press_held(base + rim);
    let within = press_inside(press_fine, c);
    var due = 0.0;
    if (within) {
        due = press_due[press_at(press_fine, c)];
    }
    let p = press_smooth(press_fine, c, l, due);
    if (within) {
        press_now[press_at(press_fine, c)] = p;
    }
}

@compute @workgroup_size(8, 8, 4)
fn press_down(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let l = vec3<i32>(lid);
    let c = vec3<i32>(wid) * PRESS_TILE + l;
    press_near[press_spot(l)] = 0.0;
    press_near[press_spot(press_rim(i32(lane)))] = 0.0;
    let within = press_inside(press_wide, c);
    var due = 0.0;
    if (within) {
        due = press_gathered(c);
    }
    let p = press_smooth(press_wide, c, l, due);
    if (within) {
        let i = press_at(press_wide, c);
        press_now[i] = p;
        press_more[i] = due;
    }
}

@compute @workgroup_size(8, 8, 4)
fn press_up(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(local_invocation_index) lane: u32) {
    let base = vec3<i32>(wid) * PRESS_TILE - PRESS_TILE / 2;
    let l = vec3<i32>(lid);
    let c = base + l;
    let rim = press_rim(i32(lane));
    press_near[press_spot(l)] = press_raised(c);
    press_near[press_spot(rim)] = press_raised(base + rim);
    let within = press_inside(press_fine, c);
    var due = 0.0;
    if (within) {
        due = press_due[press_at(press_fine, c)];
    }
    let p = press_smooth(press_fine, c, l, due);
    if (within) {
        press_now[press_at(press_fine, c)] = p;
    }
}

var<workgroup> press_pool: array<f32, PRESS_POOL>;

fn press_solve(lane: u32, alone: bool) {
    let g = press_wide;
    let n = g.cells;
    let count = n.x * n.y * n.z;
    var gates: array<u32, 4>;
    var pull: array<f32, 4>;
    var share: array<f32, 4>;
    for (var k = 0u; k < 4u; k++) {
        let i = k * 256u + lane;
        gates[k] = 0u;
        if (i >= count) {
            continue;
        }
        let row = i / n.x;
        let c = vec3<i32>(vec3<u32>(i - row * n.x, row % n.y, row / n.y));
        let sides = press_sides(g, c);
        let moves = press_open(g, c) && sides > 0.0;
        press_pool[i] = 0.0;
        if (alone && moves) {
            press_pool[i] = press_now[i];
        }
        if (!moves) {
            continue;
        }
        var gate = 64u << (u32(c.x + c.y + c.z) & 1u);
        for (var a = 0u; a < 3u; a++) {
            var d = vec3<i32>(0);
            d[a] = 1;
            gate = gate | (u32(press_open(g, c + d)) << (a * 2u)) | (u32(press_open(g, c - d)) << (a * 2u + 1u));
        }
        gates[k] = gate;
        if (alone) {
            pull[k] = press_area(g) * press_due[i];
        } else {
            pull[k] = press_area(g) * press_gathered(c);
        }
        share[k] = 1.0 / sides;
    }
    let up = n.x;
    let over = n.x * n.y;
    for (var t = 0u; t < PRESS_SETTLES; t++) {
        workgroupBarrier();
        for (var k = 0u; k < 4u; k++) {
            let gate = gates[k];
            if ((gate & (64u << (t & 1u))) == 0u) {
                continue;
            }
            let i = k * 256u + lane;
            var sum = 0.0;
            if ((gate & 1u) != 0u) { sum = sum + press_pool[i + 1u]; }
            if ((gate & 2u) != 0u) { sum = sum + press_pool[i - 1u]; }
            if ((gate & 4u) != 0u) { sum = sum + press_pool[i + up]; }
            if ((gate & 8u) != 0u) { sum = sum + press_pool[i - up]; }
            if ((gate & 16u) != 0u) { sum = sum + press_pool[i + over]; }
            if ((gate & 32u) != 0u) { sum = sum + press_pool[i - over]; }
            let p = press_pool[i];
            press_pool[i] = PRESS_PUSH * ((sum - pull[k]) * share[k] - p) + p;
        }
    }
    for (var k = 0u; k < 4u; k++) {
        let i = k * 256u + lane;
        if (i < count) {
            press_now[i] = press_pool[i];
        }
    }
}

@compute @workgroup_size(256)
fn press_settle(@builtin(local_invocation_index) lane: u32) {
    press_solve(lane, false);
}

@compute @workgroup_size(256)
fn press_alone(@builtin(local_invocation_index) lane: u32) {
    press_solve(lane, true);
}

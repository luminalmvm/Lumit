struct Level {
    cells: vec4<u32>,
    other: vec4<u32>,
    low: vec4<f32>,
    high: vec4<f32>,
};

@group(0) @binding(0) var<storage, read_write> pressure: array<f32>;
@group(0) @binding(1) var<storage, read_write> spread: array<f32>;
@group(0) @binding(2) var<storage, read_write> faces: array<u32>;
@group(0) @binding(3) var<storage, read> solid: array<vec2<u32>>;

@group(1) @binding(0) var<uniform> v: Level;

override SOLIDS: bool = false;

fn cell_of(c: vec3<u32>) -> u32 {
    return v.cells.w + c.x + (c.y + c.z * v.cells.y) * v.cells.x;
}

fn other_of(c: vec3<u32>) -> u32 {
    return v.other.w + c.x + (c.y + c.z * v.other.y) * v.other.x;
}

fn coloured(gid: vec3<u32>, colour: u32) -> vec3<u32> {
    return vec3<u32>(gid.x * 2u + ((gid.y + gid.z + colour) & 1u), gid.y, gid.z);
}

struct Around {
    sum: f32,
    share: f32,
};

fn around(c: vec3<u32>, i: u32) -> Around {
    let last = v.cells.xyz - vec3<u32>(1u);
    let row = v.cells.x;
    let slab = row * v.cells.y;
    let lo = c > vec3<u32>(0u);
    let hi = c < last;
    let past = select(v.low.xyz, vec3<f32>(0.0), lo) + select(v.high.xyz, vec3<f32>(0.0), hi);
    var open_lo = select(vec3<f32>(0.0), vec3<f32>(1.0), lo);
    var open_hi = select(vec3<f32>(0.0), vec3<f32>(1.0), hi);
    var fluid = 1.0;
    let ix = select(i, i - 1u, lo.x);
    let iy = select(i, i - row, lo.y);
    let iz = select(i, i - slab, lo.z);
    if (SOLIDS) {
        let here = unpack4x8unorm(faces[i]);
        open_hi = here.xyz;
        open_lo = open_lo * vec3<f32>(unpack4x8unorm(faces[ix]).x, unpack4x8unorm(faces[iy]).y,
            unpack4x8unorm(faces[iz]).z);
        fluid = here.w;
    }
    let below = vec3<f32>(pressure[ix], pressure[iy], pressure[iz]);
    let above = vec3<f32>(pressure[select(i, i + 1u, hi.x)], pressure[select(i, i + row, hi.y)],
        pressure[select(i, i + slab, hi.z)]);
    let one = vec3<f32>(1.0);
    return Around(dot(open_lo, below) + dot(open_hi, above),
        dot(open_lo + open_hi, one) + dot(past, one) * fluid);
}

fn smoothed(c: vec3<u32>) {
    if (any(c >= v.cells.xyz)) {
        return;
    }
    let i = cell_of(c);
    let a = around(c, i);
    pressure[i] = select(0.0, (a.sum - spread[i]) / a.share, a.share > 1e-3);
}

@compute @workgroup_size(4, 4, 4)
fn solve_red(@builtin(global_invocation_id) gid: vec3<u32>) {
    smoothed(coloured(gid, 0u));
}

@compute @workgroup_size(4, 4, 4)
fn solve_black(@builtin(global_invocation_id) gid: vec3<u32>) {
    smoothed(coloured(gid, 1u));
}

@compute @workgroup_size(4, 4, 4)
fn solve_down(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid >= v.other.xyz)) {
        return;
    }
    var sum: f32 = 0.0;
    for (var k: u32 = 0u; k < 4u; k = k + 1u) {
        let o = vec3<u32>(k & 1u, k >> 1u, (k & 1u) ^ (k >> 1u));
        let c = gid * 2u + o;
        if (all(c < v.cells.xyz)) {
            let i = cell_of(c);
            let a = around(c, i);
            if (a.share > 1e-3) {
                sum = sum + spread[i] - a.sum + a.share * pressure[i];
            }
        }
    }
    let at = other_of(gid);
    spread[at] = sum * 0.5;
    pressure[at] = 0.0;
}

@compute @workgroup_size(4, 4, 4)
fn solve_up(@builtin(global_invocation_id) gid: vec3<u32>) {
    let c = coloured(gid, 0u);
    if (any(c >= v.cells.xyz)) {
        return;
    }
    let i = cell_of(c);
    if (SOLIDS && unpack4x8unorm(faces[i]).w <= 0.0) {
        return;
    }
    let n = vec3<i32>(v.other.xyz);
    let half = vec3<i32>(c >> vec3<u32>(1u));
    let way = vec3<i32>(c & vec3<u32>(1u)) * 2 - vec3<i32>(1);
    var sum: f32 = 0.0;
    var kept: f32 = 0.0;
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        let o = vec3<u32>(k & 1u, (k >> 1u) & 1u, k >> 2u);
        var q = half + way * vec3<i32>(o);
        q.y = min(q.y, n.y - 1);
        if (any(q < vec3<i32>(0)) || any(q >= n)) {
            continue;
        }
        let share = select(0.75, 0.25, o.x == 1u) * select(0.75, 0.25, o.y == 1u)
            * select(0.75, 0.25, o.z == 1u);
        let at = other_of(vec3<u32>(q));
        if (SOLIDS) {
            if (unpack4x8unorm(faces[at]).w <= 0.0) {
                kept = kept + share;
                continue;
            }
        }
        sum = sum + pressure[at] * share;
    }
    pressure[i] = pressure[i] + sum / max(1.0 - kept, 0.125);
}

@compute @workgroup_size(4, 4, 4)
fn solve_faces(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (any(gid >= v.cells.xyz)) {
        return;
    }
    let i = cell_of(gid);
    if (v.other.x == 0u) {
        let last = v.cells.xyz - vec3<u32>(1u);
        let row = v.cells.x;
        let slab = row * v.cells.y;
        let hi = gid < last;
        let on = vec3<u32>(select(i, i + 1u, hi.x), select(i, i + row, hi.y), select(i, i + slab, hi.z));
        let here = unpack2x16float(solid[i].y).y <= 0.5;
        let next = vec3<bool>(unpack2x16float(solid[on.x].y).y <= 0.5,
            unpack2x16float(solid[on.y].y).y <= 0.5, unpack2x16float(solid[on.z].y).y <= 0.5);
        let open = select(vec3<f32>(0.0), vec3<f32>(1.0), hi & next & vec3<bool>(here));
        faces[i] = pack4x8unorm(vec4<f32>(open, select(0.0, 1.0, here)));
        return;
    }
    var open = vec4<f32>(0.0);
    for (var k: u32 = 0u; k < 8u; k = k + 1u) {
        let o = vec3<u32>(k & 1u, (k >> 1u) & 1u, k >> 2u);
        let c = gid * 2u + o;
        if (all(c < v.other.xyz)) {
            let w = unpack4x8unorm(faces[other_of(c)]);
            open = open + w * vec4<f32>(select(vec3<f32>(0.0), vec3<f32>(0.25), o == vec3<u32>(1u)), 0.125);
        }
    }
    faces[i] = pack4x8unorm(open);
}

const MOST: u32 = 512u;
const THREADS: u32 = 64u;

var<workgroup> held: array<f32, 512>;

fn held_at(c: vec3<u32>) -> u32 {
    return c.x + (c.y + c.z * v.cells.y) * v.cells.x;
}

fn sweep(lid: u32, colour: u32) {
    let n = v.cells.xyz;
    let count = min(n.x * n.y * n.z, MOST);
    let last = n - vec3<u32>(1u);
    let row = n.x;
    let slab = row * n.y;
    for (var j = lid; j < count; j = j + THREADS) {
        let c = vec3<u32>(j % row, (j / row) % n.y, j / slab);
        if (((c.x + c.y + c.z) & 1u) != colour) {
            continue;
        }
        let lo = c > vec3<u32>(0u);
        let hi = c < last;
        let past = select(v.low.xyz, vec3<f32>(0.0), lo) + select(v.high.xyz, vec3<f32>(0.0), hi);
        var open_lo = select(vec3<f32>(0.0), vec3<f32>(1.0), lo);
        var open_hi = select(vec3<f32>(0.0), vec3<f32>(1.0), hi);
        var fluid = 1.0;
        let jx = select(j, j - 1u, lo.x);
        let jy = select(j, j - row, lo.y);
        let jz = select(j, j - slab, lo.z);
        if (SOLIDS) {
            let at = v.cells.w;
            let here = unpack4x8unorm(faces[at + j]);
            open_hi = here.xyz;
            open_lo = open_lo * vec3<f32>(unpack4x8unorm(faces[at + jx]).x,
                unpack4x8unorm(faces[at + jy]).y, unpack4x8unorm(faces[at + jz]).z);
            fluid = here.w;
        }
        let one = vec3<f32>(1.0);
        let share = dot(open_lo + open_hi, one) + dot(past, one) * fluid;
        let sum = dot(open_lo, vec3<f32>(held[jx], held[jy], held[jz]))
            + dot(open_hi, vec3<f32>(held[select(j, j + 1u, hi.x)], held[select(j, j + row, hi.y)],
                held[select(j, j + slab, hi.z)]));
        if (share > 1e-3) {
            held[j] = mix(held[j], (sum - spread[v.cells.w + j]) / share, v.low.w);
        }
    }
}

@compute @workgroup_size(64)
fn solve_least(@builtin(local_invocation_index) lid: u32) {
    let count = min(v.cells.x * v.cells.y * v.cells.z, MOST);
    for (var j = lid; j < count; j = j + THREADS) {
        held[j] = pressure[v.cells.w + j];
    }
    workgroupBarrier();
    let rounds = u32(v.high.w);
    for (var k: u32 = 0u; k < rounds; k = k + 1u) {
        sweep(lid, 0u);
        workgroupBarrier();
        sweep(lid, 1u);
        workgroupBarrier();
    }
    for (var j = lid; j < count; j = j + THREADS) {
        pressure[v.cells.w + j] = held[j];
    }
}

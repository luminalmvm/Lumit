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
    pad: u32,
};

const PHYS_SKIP: u32 = 0x20000u;
const PHYS_KID_BLOCK: u32 = 256u;
const PHYS_ROW: u32 = 65535u;
const PHYS_RAW: u32 = 0u;
const PHYS_USED: u32 = 1u;
const PHYS_BASE: u32 = 2u;
const PHYS_COUNT: u32 = 3u;
const PHYS_TAIL: u32 = 4u;
const PHYS_PARENTS: u32 = 5u;

@group(0) @binding(0) var<uniform> ps: PhysPass;
@group(0) @binding(3) var<storage, read_write> state: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read_write> moved: array<vec4<u32>>;
@group(0) @binding(5) var<storage, read_write> counts: array<u32>;
@group(0) @binding(10) var<storage, read> kids: array<vec4<u32>>;
@group(0) @binding(11) var<storage, read> kid_keys: array<vec2<u32>>;
@group(0) @binding(12) var<storage, read_write> head: array<u32>;

var<workgroup> phys_kid_sh: array<u32, 256>;

fn phys_kid_scan_shared(lid: u32) {
    for (var o = 1u; o < PHYS_KID_BLOCK; o = o << 1u) {
        var add = 0u;
        if (lid >= o) {
            add = phys_kid_sh[lid - o];
        }
        workgroupBarrier();
        phys_kid_sh[lid] = phys_kid_sh[lid] + add;
        workgroupBarrier();
    }
}

fn phys_kid_id(wid: vec3<u32>, lid: u32, lanes: u32) -> u32 {
    return (wid.y * PHYS_ROW + wid.x) * lanes + lid;
}

@compute @workgroup_size(1)
fn phys_kid_open() {
    head[PHYS_RAW] = 0u;
    head[PHYS_USED] = 0u;
    head[PHYS_BASE] = 0u;
    head[PHYS_COUNT] = 0u;
    head[PHYS_TAIL] = state[0].y;
    head[PHYS_PARENTS] = state[0].y;
}

@compute @workgroup_size(256)
fn phys_kid_scan(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let block = wid.y * PHYS_ROW + wid.x;
    if (block >= ps.blocks) {
        return;
    }
    let i = block * PHYS_KID_BLOCK + lid;
    let n = head[PHYS_PARENTS];
    var k = 0u;
    if (i < n) {
        k = counts[i];
    }
    phys_kid_sh[lid] = k;
    workgroupBarrier();
    phys_kid_scan_shared(lid);
    if (i < n) {
        counts[i] = phys_kid_sh[lid] - k;
    }
    if (lid == PHYS_KID_BLOCK - 1u) {
        counts[ps.room + block] = phys_kid_sh[lid];
    }
}

@compute @workgroup_size(256)
fn phys_kid_sums(@builtin(local_invocation_index) lid: u32) {
    let blocks = (head[PHYS_PARENTS] + PHYS_KID_BLOCK - 1u) / PHYS_KID_BLOCK;
    let per = (blocks + PHYS_KID_BLOCK - 1u) / PHYS_KID_BLOCK;
    let b0 = lid * per;
    let b1 = min(b0 + per, blocks);
    var total = 0u;
    for (var b = b0; b < b1; b = b + 1u) {
        total = total + counts[ps.room + b];
    }
    phys_kid_sh[lid] = total;
    workgroupBarrier();
    phys_kid_scan_shared(lid);
    var run = phys_kid_sh[lid] - total;
    for (var b = b0; b < b1; b = b + 1u) {
        let k = counts[ps.room + b];
        counts[ps.room + b] = run;
        run = run + k;
    }
    workgroupBarrier();
    if (lid == PHYS_KID_BLOCK - 1u) {
        let born = phys_kid_sh[lid];
        let tail = head[PHYS_TAIL];
        let fits = min(born, ps.room - min(tail, ps.room));
        let count = select(fits, 0u, head[PHYS_RAW] > ps.kid_cap);
        head[PHYS_USED] = min(head[PHYS_RAW], ps.kid_cap);
        head[PHYS_RAW] = 0u;
        head[PHYS_BASE] = tail;
        head[PHYS_COUNT] = count;
        head[PHYS_TAIL] = tail + count;
        head[PHYS_PARENTS] = count;
        state[0].y = tail + count;
    }
}

@compute @workgroup_size(64)
fn phys_kid_clear(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = phys_kid_id(wid, lid, 64u);
    if (i >= head[PHYS_COUNT]) {
        return;
    }
    moved[(head[PHYS_BASE] + i) * 4u + 4u] = vec4<u32>(0u, 0u, 0u, PHYS_SKIP);
}

@compute @workgroup_size(64)
fn phys_kid_place(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let r = phys_kid_id(wid, lid, 64u);
    if (r >= head[PHYS_USED]) {
        return;
    }
    let key = kid_keys[r];
    let at = counts[key.x] + counts[ps.room + key.x / PHYS_KID_BLOCK] + key.y;
    if (at >= head[PHYS_COUNT]) {
        return;
    }
    let dst = 1u + (head[PHYS_BASE] + at) * 4u;
    let src = r * 4u;
    moved[dst] = kids[src];
    moved[dst + 1u] = kids[src + 1u];
    moved[dst + 2u] = kids[src + 2u];
    moved[dst + 3u] = kids[src + 3u];
}

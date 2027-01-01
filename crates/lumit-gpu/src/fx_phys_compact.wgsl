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
};

const PHYS_SKIP: u32 = 0x20000u;
const PHYS_SCAN_BLOCK: u32 = 256u;
const PHYS_ROW: u32 = 65535u;

@group(0) @binding(0) var<uniform> ps: PhysPass;
@group(0) @binding(3) var<storage, read_write> state: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> moved: array<vec4<u32>>;
@group(0) @binding(5) var<storage, read_write> counts: array<u32>;

fn phys_alive(i: u32) -> bool {
    return (moved[i * 4u + 4u].w & PHYS_SKIP) == 0u;
}

@compute @workgroup_size(1)
fn phys_open() {
    state[0].y = min(state[0].x + ps.births, ps.cap);
}

@compute @workgroup_size(1)
fn phys_close() {
    state[0].y = state[0].x;
}

var<workgroup> phys_sums_sh: array<u32, 256>;

fn phys_scan_shared(lid: u32) {
    for (var o = 1u; o < PHYS_SCAN_BLOCK; o = o << 1u) {
        var add = 0u;
        if (lid >= o) {
            add = phys_sums_sh[lid - o];
        }
        workgroupBarrier();
        phys_sums_sh[lid] = phys_sums_sh[lid] + add;
        workgroupBarrier();
    }
}

@compute @workgroup_size(256)
fn phys_scan(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let block = wid.y * PHYS_ROW + wid.x;
    if (block >= ps.blocks) {
        return;
    }
    let i = block * PHYS_SCAN_BLOCK + lid;
    var kept = 0u;
    if (i < state[0].y && phys_alive(i)) {
        kept = 1u;
    }
    phys_sums_sh[lid] = kept;
    workgroupBarrier();
    phys_scan_shared(lid);
    if (i < state[0].y) {
        counts[i] = phys_sums_sh[lid] - kept;
    }
    if (lid == PHYS_SCAN_BLOCK - 1u) {
        counts[ps.room + block] = phys_sums_sh[lid];
    }
}

@compute @workgroup_size(256)
fn phys_sums(@builtin(local_invocation_index) lid: u32) {
    let blocks = min((state[0].y + PHYS_SCAN_BLOCK - 1u) / PHYS_SCAN_BLOCK, ps.blocks);
    let per = (blocks + PHYS_SCAN_BLOCK - 1u) / PHYS_SCAN_BLOCK;
    let b0 = lid * per;
    let b1 = min(b0 + per, blocks);
    var total = 0u;
    for (var b = b0; b < b1; b = b + 1u) {
        total = total + counts[ps.room + b];
    }
    phys_sums_sh[lid] = total;
    workgroupBarrier();
    phys_scan_shared(lid);
    var run = phys_sums_sh[lid] - total;
    for (var b = b0; b < b1; b = b + 1u) {
        let k = counts[ps.room + b];
        counts[ps.room + b] = run;
        run = run + k;
    }
    if (lid == PHYS_SCAN_BLOCK - 1u) {
        state[0].x = min(phys_sums_sh[lid], ps.cap);
    }
}

@compute @workgroup_size(64)
fn phys_place(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let i = (wid.y * PHYS_ROW + wid.x) * 64u + lid;
    if (i >= state[0].y || !phys_alive(i)) {
        return;
    }
    let slot = counts[i] + counts[ps.room + i / PHYS_SCAN_BLOCK];
    if (slot >= ps.cap) {
        return;
    }
    let was = 1u + i * 4u;
    let now = 1u + slot * 4u;
    state[now] = moved[was];
    state[now + 1u] = moved[was + 1u];
    state[now + 2u] = moved[was + 2u];
    state[now + 3u] = moved[was + 3u];
    let row = 1u + ps.room * 4u + i * ps.hist;
    let into = 1u + ps.cap * 4u + slot * ps.hist;
    for (var k = 0u; k < ps.hist; k++) {
        if (i < ps.cap) {
            state[into + k] = moved[row + k];
        } else {
            state[into + k] = select(vec4<u32>(0u), vec4<u32>(moved[was].xyz, 0x3F800000u), k == 0u);
        }
    }
}

const PHYS_FLOCK_SKIP: u32 = 0x20100u;

@group(0) @binding(1) var<uniform> phys_s: array<vec4<u32>, PHYS_SETTINGS_VEC4S>;
@group(0) @binding(3) var<storage, read> state: array<vec4<u32>>;
@group(0) @binding(15) var<storage, read_write> cells: array<atomic<i32>>;
@group(0) @binding(16) var<storage, read> cells_in: array<i32>;

fn phys_flock_f(i: u32) -> f32 {
    return bitcast<f32>(phys_s[i >> 2u][i & 3u]);
}

fn phys_flock_slot(wid: vec3<u32>, lid: u32) -> u32 {
    let slot = (wid.y * 65535u + wid.x) * 64u + lid;
    if (slot >= state[0].y || (state[slot * 4u + 4u].w & PHYS_FLOCK_SKIP) != 0u) {
        return 0xffffffffu;
    }
    return slot;
}

@compute @workgroup_size(64)
fn phys_flock_add(@builtin(workgroup_id) wid: vec3<u32>, @builtin(local_invocation_index) lid: u32) {
    let slot = phys_flock_slot(wid, lid);
    if (slot == 0xffffffffu) {
        return;
    }
    let a = state[slot * 4u + 1u];
    let b = state[slot * 4u + 2u];
    let r = phys_flock_f(PS_FLOCK);
    let at = vec3<f32>(bitcast<f32>(a.x), bitcast<f32>(a.y), bitcast<f32>(a.z));
    let vel = vec3<f32>(bitcast<f32>(a.w), bitcast<f32>(b.x), bitcast<f32>(b.y));
    sim_flock_put(at, vel, r, 16.0 / r);
}

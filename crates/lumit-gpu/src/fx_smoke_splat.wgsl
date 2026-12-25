// Particles laid into a grid for smoke to emit from (fx/smoke.rs). Each adds a
// whole number to the eight cells round it, by how near it is. Adding whole
// numbers gives the same sum in any order, which is why nothing here is a float.

struct Splat {
    to_cells: array<vec4<f32>, 3>,
    cells: vec4<u32>,
};

@group(0) @binding(0) var<storage, read> parts: array<vec4<u32>>;
@group(0) @binding(1) var<storage, read_write> emitted: array<atomic<i32>>;
@group(0) @binding(2) var<uniform> u: Splat;

const DEAD: u32 = 0x20000u;
const FASTEST: f32 = 1000.0;
const SHARES: f32 = 256.0;
const SPEEDS: f32 = 8.0;
const ACROSS: u32 = 65536u;

@compute @workgroup_size(256)
fn smoke_splat(@builtin(global_invocation_id) gid: vec3<u32>) {
    let slot = gid.x + gid.y * ACROSS;
    if (slot >= min(parts[0].x, u.cells.w)) {
        return;
    }
    let at = 1u + slot * 4u;
    if ((parts[at + 3u].w & DEAD) != 0u) {
        return;
    }
    let a = parts[at];
    let q = vec4<f32>(bitcast<vec3<f32>>(a.xyz), 1.0);
    let m = vec3<f32>(dot(u.to_cells[0], q), dot(u.to_cells[1], q), dot(u.to_cells[2], q))
        - vec3<f32>(0.5);
    let speed = bitcast<vec3<f32>>(vec3<u32>(a.w, parts[at + 1u].xy));
    let way = clamp(vec3<f32>(dot(u.to_cells[0].xyz, speed), dot(u.to_cells[1].xyz, speed),
        dot(u.to_cells[2].xyz, speed)), vec3<f32>(-FASTEST), vec3<f32>(FASTEST));
    let low = floor(m);
    let f = m - low;
    let n = vec3<i32>(u.cells.xyz);
    let base = vec3<i32>(low);
    for (var k: i32 = 0; k < 8; k = k + 1) {
        let o = vec3<i32>(k & 1, (k >> 1u) & 1, (k >> 2u) & 1);
        let c = base + o;
        if (any(c < vec3<i32>(0)) || any(c >= n)) {
            continue;
        }
        let w = mix(vec3<f32>(1.0) - f, f, vec3<f32>(o));
        let i = u32(c.x + c.y * n.x + c.z * n.x * n.y) * 4u;
        let share = w.x * w.y * w.z;
        let carried = way * share * SPEEDS;
        atomicAdd(&emitted[i], i32(share * SHARES));
        atomicAdd(&emitted[i + 1u], i32(carried.x));
        atomicAdd(&emitted[i + 2u], i32(carried.y));
        atomicAdd(&emitted[i + 3u], i32(carried.z));
    }
}

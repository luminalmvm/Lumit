struct FlowPass {
    origin: vec4<f32>,
    cell: vec4<f32>,
    seeds: vec4<u32>,
    grid: vec4<f32>,
    cells: vec4<u32>,
    detail: vec4<f32>,
    at: vec4<f32>,
    axis: vec4<f32>,
    hash: vec4<u32>,
};

@group(0) @binding(0) var<storage, read> flow_motion: array<vec4<f32>>;
@group(0) @binding(1) var<uniform> flow: FlowPass;
@group(0) @binding(2) var<uniform> flow_wind: PhysAir;
@group(0) @binding(3) var<uniform> phys_forces: PhysForces;

const FLOW_DETAIL_SALT: u32 = 13859345u;
const FLOW_SEED_SALT: u32 = 388817u;
const FLOW_NEAR: f32 = 0.01;
const FLOW_DOT: f32 = 0.55;

fn flow_bspline(t: f32) -> vec3<f32> {
    let a = 1.5 - t;
    let b = t - 1.0;
    let c = t - 0.5;
    return vec3<f32>(0.5 * (a * a), 0.75 - b * b, 0.5 * (c * c));
}

fn flow_grid(x: vec3<f32>) -> vec3<f32> {
    let n = vec3<i32>(flow.cells.xyz);
    let g = (x - flow.grid.xyz) * flow.grid.w - 0.5;
    let edge = min(g, vec3<f32>(n - 1) - g);
    let e = min(edge.x, min(edge.y, edge.z));
    if (!(e > 0.0)) {
        return vec3<f32>(0.0);
    }
    let base = floor(g - 0.5);
    let t = g - base;
    let wx = flow_bspline(t.x);
    let wy = flow_bspline(t.y);
    let wz = flow_bspline(t.z);
    let b = vec3<i32>(base);
    var sum = vec3<f32>(0.0);
    for (var k = 0; k < 3; k++) {
        for (var j = 0; j < 3; j++) {
            for (var i = 0; i < 3; i++) {
                let c = clamp(b + vec3<i32>(i, j, k), vec3<i32>(0), n - 1);
                let w = wx[i] * wy[j] * wz[k];
                sum = w * flow_motion[u32((c.z * n.y + c.y) * n.x + c.x)].xyz + sum;
            }
        }
    }
    return sum * min(e * 0.5, 1.0);
}

fn flow_speed(x: vec3<f32>) -> vec3<f32> {
    let t = flow.cell.w;
    var g = vec3<f32>(0.0);
    if (flow.cells.w != 0u) {
        g = flow_grid(x);
    }
    var v = g + phys_air_speed(flow_wind, flow.at.xyz, flow.axis.xyz, x, t, 1.0, true).air;
    if (flow.cells.w != 0u && flow.detail.x > 0.0) {
        let s = phys_len(g);
        let k = flow.detail.y;
        let c = phys_curl_field(x * k, (t * ((s * 0.6) * k + 0.5)) * 0.25, flow.hash.x ^ FLOW_DETAIL_SALT);
        v = c * (s * flow.detail.x) + v;
    }
    return v;
}

fn flow_tint(speed: f32) -> vec3<f32> {
    var stops = array<vec3<f32>, 6>(
        vec3<f32>(0.05, 0.08, 0.5),
        vec3<f32>(0.1, 0.35, 1.0),
        vec3<f32>(0.1, 0.95, 1.0),
        vec3<f32>(0.55, 1.0, 0.3),
        vec3<f32>(1.0, 0.7, 0.15),
        vec3<f32>(1.0, 0.95, 0.85),
    );
    let t = clamp((log2(max(speed, 0.0001)) * 0.30103 + 1.3) * 0.359712243, 0.0, 1.0) * 5.0;
    let i = min(i32(t), 4);
    let a = stops[i];
    return (t - f32(i)) * (stops[i + 1] - a) + a;
}

@compute @workgroup_size(128)
fn phys_flow(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let nx = flow.seeds.x;
    let ny = flow.seeds.y;
    if (i >= nx * ny * flow.seeds.z) {
        return;
    }
    let h1 = phys_mix32(phys_mix32((i * 0x9E3779B9u) ^ FLOW_SEED_SALT));
    let h2 = phys_mix32(h1);
    let h3 = phys_mix32(h2);
    let lattice = vec3<f32>(f32(i % nx), f32((i / nx) % ny), f32(i / (nx * ny)));
    let jitter = vec3<f32>(f32(h1 >> 8u), f32(h2 >> 8u), f32(h3 >> 8u)) * 5.96046448e-08;
    var x = flow.cell.xyz * (jitter + lattice) + flow.origin.xyz;
    let eye = phys_eye_at(0.5);
    var was = phys_project(x, eye);
    var seen = was.z >= FLOW_NEAR;
    let n = flow.seeds.w;
    let dt = flow.origin.w / f32(n);
    var speed = 0.0;
    for (var s = 0u; s < n; s++) {
        let k1 = flow_speed(x);
        let k2 = flow_speed((dt * 0.5) * k1 + x);
        x = dt * k2 + x;
        speed = phys_len(k2);
        let now = phys_project(x, eye);
        let here = now.z >= FLOW_NEAR;
        if (seen && here) {
            let d = now.xy - was.xy;
            let len = sqrt(dot(d, d));
            if (len < 4000.0) {
                let m = clamp(i32(ceil(len / 0.75)), 1, 64);
                let e = flow_tint(speed) * ((f32(s + 1u) * 0.9) / f32(n)) * (len / f32(m));
                for (var k = 0; k < m; k++) {
                    let q = d * ((f32(k) + 0.5) / f32(m)) + was.xy;
                    phys_lay_point(0u, q.x, q.y, FLOW_DOT, e, false, 0.0);
                }
            }
        }
        was = now;
        seen = here;
    }
    if (seen) {
        phys_lay_point(0u, was.x, was.y, FLOW_DOT, flow_tint(speed) * 1.6, false, 0.0);
    }
}

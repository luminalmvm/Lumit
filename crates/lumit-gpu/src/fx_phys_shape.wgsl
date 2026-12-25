struct ShapeGlowArgs {
    to_cell: array<vec4<f32>, 3>,
    axis: array<vec4<f32>, 3>,
    centre: vec4<f32>,
    size: vec4<u32>,
    gain: vec4<f32>,
    count: vec4<u32>,
}

@group(0) @binding(20) var<storage, read_write> shape_fixed: array<atomic<u32>>;
@group(0) @binding(21) var<storage, read_write> shape_lights: array<vec4<f32>>;
@group(0) @binding(22) var<uniform> shape: ShapeGlowArgs;
@group(0) @binding(23) var<storage, read> shape_far: array<f32>;
@group(0) @binding(24) var<storage, read_write> shape_probes: array<vec4<f32>>;

const SHAPE_SIDE: u32 = 16u;
const SHAPE_LEVELS: u32 = 6u;
const SHAPE_CELLS: u32 = 24576u;
const SHAPE_WORDS: u32 = 12u;
const SHAPE_ROOM: f32 = 1.25;
const SHAPE_PROBES: u32 = 20u;
const SHAPE_SAMPLES: f32 = 8.0;
const SHAPE_SKIN: f32 = 0.75;
const SHAPE_NEARER: f32 = 0.998;

fn shape_place(p: vec3<f32>) -> vec3<f32> {
    let q = p - shape.centre.xyz;
    return vec3<f32>(phys_dot(q, shape.axis[0].xyz), phys_dot(q, shape.axis[1].xyz), phys_dot(q, shape.axis[2].xyz));
}

fn shape_half(level: u32) -> f32 {
    return shape.centre.w * SHAPE_ROOM * f32(1u << level);
}

fn shape_add(i: u32, v: f32) {
    if (!(v > 0.0) || v > 1e30) {
        return;
    }
    let x = phys_to_fixed(v, PHYS_TWO_POW_32);
    let old = atomicAdd(&shape_fixed[i], x.x);
    let up = x.y + select(0u, 1u, old > ~x.x);
    if (up != 0u) {
        atomicAdd(&shape_fixed[i + 1u], up);
    }
}

fn shape_lay(p: vec3<f32>, c: vec3<f32>) {
    let y = shape_place(p);
    let far = max(abs(y.x), max(abs(y.y), abs(y.z))) / shape_half(0u);
    let level = u32(clamp(ceil(log2(max(far, 1e-6))), 0.0, 31.0));
    if (level >= SHAPE_LEVELS || !(far >= 0.0)) {
        return;
    }
    let u = (y / shape_half(level) * 0.5 + vec3<f32>(0.5)) * f32(SHAPE_SIDE);
    let cell = clamp(floor(u), vec3<f32>(0.0), vec3<f32>(f32(SHAPE_SIDE) - 1.0));
    let f = clamp(u - cell, vec3<f32>(0.0), vec3<f32>(1.0));
    let k = vec3<u32>(cell);
    let at = (((level * SHAPE_SIDE + k.z) * SHAPE_SIDE + k.y) * SHAPE_SIDE + k.x) * SHAPE_WORDS;
    let l = phys_luma(c);
    shape_add(at, c.x);
    shape_add(at + 2u, c.y);
    shape_add(at + 4u, c.z);
    shape_add(at + 6u, f.x * l);
    shape_add(at + 8u, f.y * l);
    shape_add(at + 10u, f.z * l);
}

fn shape_job(job: PhysJob) {
    let c = vec3<f32>(job.r, job.g, job.b);
    let sum = c.x + c.y + c.z;
    if (!(sum > 1e-12) || !phys_finite(sum) || !phys_finite(job.diameter) || !phys_finite(job.weight)) {
        return;
    }
    let k = job.diameter * job.diameter * 0.785398185 * job.weight * shape.gain.y;
    let p0 = vec3<f32>(job.p0x, job.p0y, job.p0z);
    let d = vec3<f32>(job.p1x, job.p1y, job.p1z) - p0;
    let steps = ceil(length(d) * f32(SHAPE_SIDE) / (2.0 * shape_half(0u)));
    let n = u32(clamp(select(1.0, steps, steps == steps), 1.0, SHAPE_SAMPLES));
    let each = c * (k / f32(n));
    for (var i = 0u; i < n; i = i + 1u) {
        shape_lay(p0 + d * ((f32(i) + 0.5) / f32(n)), each);
    }
}

@compute @workgroup_size(64)
fn shape_state(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k < phys_pick.count) {
        shape_job(phys_state_job(phys_pick.first + k));
    }
}

@compute @workgroup_size(64)
fn shape_jobs(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let k = phys_index(wg, groups, lane);
    if (k < shape.count.x) {
        shape_job(phys_jobs[k]);
    }
}

fn shape_word(i: u32) -> f32 {
    return phys_from_fixed(vec2<u32>(atomicLoad(&shape_fixed[i]), atomicLoad(&shape_fixed[i + 1u])), PHYS_TWO_POW_32);
}

@compute @workgroup_size(64)
fn shape_list(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= SHAPE_CELLS) {
        return;
    }
    let at = i * SHAPE_WORDS;
    let c = vec3<f32>(shape_word(at), shape_word(at + 2u), shape_word(at + 4u));
    let l = phys_luma(c);
    if (!(l > 0.0)) {
        return;
    }
    let f = vec3<f32>(shape_word(at + 6u), shape_word(at + 8u), shape_word(at + 10u)) / l;
    let level = i / (SHAPE_SIDE * SHAPE_SIDE * SHAPE_SIDE);
    let cell = vec3<f32>(vec3<u32>(i, i / SHAPE_SIDE, i / (SHAPE_SIDE * SHAPE_SIDE)) % vec3<u32>(SHAPE_SIDE));
    let half = shape_half(level);
    let y = ((cell + clamp(f, vec3<f32>(0.0), vec3<f32>(1.0))) / f32(SHAPE_SIDE) * 2.0 - vec3<f32>(1.0)) * half;
    let soft = max(half / f32(SHAPE_SIDE), shape.gain.z);
    let to = atomicAdd(&shape_fixed[SHAPE_CELLS * SHAPE_WORDS], 1u);
    shape_lights[to * 2u] = vec4<f32>(y, soft * soft);
    shape_lights[to * 2u + 1u] = vec4<f32>(c, 0.0);
}

fn shape_reach() -> vec3<f32> {
    return vec3<f32>(shape.axis[0].w, shape.axis[1].w, shape.axis[2].w);
}

@compute @workgroup_size(64)
fn shape_probe(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= SHAPE_PROBES * SHAPE_PROBES * SHAPE_PROBES) {
        return;
    }
    let id = vec3<f32>(vec3<u32>(i, i / SHAPE_PROBES, i / (SHAPE_PROBES * SHAPE_PROBES)) % vec3<u32>(SHAPE_PROBES));
    let y = (id / f32(SHAPE_PROBES - 1u) * 2.0 - vec3<f32>(1.0)) * shape_reach();
    var red = array<vec3<f32>, 2>();
    var green = array<vec3<f32>, 2>();
    var blue = array<vec3<f32>, 2>();
    let count = min(atomicLoad(&shape_fixed[SHAPE_CELLS * SHAPE_WORDS]), SHAPE_CELLS);
    for (var k = 0u; k < count; k = k + 1u) {
        let at = shape_lights[k * 2u];
        let c = shape_lights[k * 2u + 1u].xyz;
        let d = at.xyz - y;
        let r = inverseSqrt(dot(d, d) + at.w);
        let e = d * (r * r * r);
        let up = max(e, vec3<f32>(0.0));
        let down = max(-e, vec3<f32>(0.0));
        red[0] += up * c.x;
        green[0] += up * c.y;
        blue[0] += up * c.z;
        red[1] += down * c.x;
        green[1] += down * c.y;
        blue[1] += down * c.z;
    }
    for (var k = 0u; k < 3u; k = k + 1u) {
        shape_probes[i * 6u + k] = vec4<f32>(red[0][k], green[0][k], blue[0][k], 0.0);
        shape_probes[i * 6u + 3u + k] = vec4<f32>(red[1][k], green[1][k], blue[1][k], 0.0);
    }
}

fn shape_distance(g: vec3<f32>) -> f32 {
    let size = shape.size.xyz;
    let q = clamp(g, vec3<f32>(0.0), vec3<f32>(size) - vec3<f32>(1.001));
    let i = vec3<u32>(floor(q));
    let x = q - floor(q);
    let base = shape.size.w + i.x + (i.y + i.z * size.y) * size.x;
    let dy = size.x;
    let dz = size.x * size.y;
    let near = mix(mix(shape_far[base], shape_far[base + 1u], x.x),
        mix(shape_far[base + dy], shape_far[base + dy + 1u], x.x), x.y);
    let away = mix(mix(shape_far[base + dz], shape_far[base + dz + 1u], x.x),
        mix(shape_far[base + dz + dy], shape_far[base + dz + dy + 1u], x.x), x.y);
    return mix(near, away, x.z);
}

fn shape_glow(y: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let most = f32(SHAPE_PROBES - 1u);
    let u = clamp((y / shape_reach() * 0.5 + vec3<f32>(0.5)) * most - n * 0.5, vec3<f32>(0.0), vec3<f32>(most - 0.001));
    let low = vec3<u32>(floor(u));
    let f = u - floor(u);
    let side = select(vec3<u32>(0u), vec3<u32>(3u), n < vec3<f32>(0.0)) + vec3<u32>(0u, 1u, 2u);
    let share = n * n;
    var e = vec3<f32>(0.0);
    for (var k = 0u; k < 8u; k = k + 1u) {
        let o = vec3<u32>(k & 1u, (k >> 1u) & 1u, k >> 2u);
        let c = low + o;
        let w = mix(vec3<f32>(1.0) - f, f, vec3<f32>(o));
        let at = ((c.z * SHAPE_PROBES + c.y) * SHAPE_PROBES + c.x) * 6u;
        let here = shape_probes[at + side.x].xyz * share.x + shape_probes[at + side.y].xyz * share.y
            + shape_probes[at + side.z].xyz * share.z;
        e = e + here * (w.x * w.y * w.z);
    }
    return e;
}

@compute @workgroup_size(8, 8)
fn shape_paint(@builtin(global_invocation_id) gid: vec3<u32>) {
    let w = phys_view.size.x;
    let h = phys_view.size.y;
    if (gid.x >= w || gid.y >= h || !phys_flag(2u)) {
        return;
    }
    let dims = vec2<i32>(textureDimensions(phys_occluder));
    let behind = textureLoad(phys_occluder, clamp(vec2<i32>(gid.xy), vec2<i32>(0), dims - 1), 0).r + phys_view.depth.y;
    let z = behind / phys_view.depth.x;
    if (!(z > 0.0) || !(z < 1e9)) {
        return;
    }
    let eye = phys_eye_at(0.5);
    let xn = (f32(gid.x) + 0.5 - phys_view.lens.y) / phys_view.lens.x;
    let yn = (f32(gid.y) + 0.5 - phys_view.lens.z) / phys_view.lens.x;
    let p = eye.pos + (eye.fwd + eye.right * xn - eye.up * yn) * z;
    let q = vec4<f32>(p, 1.0);
    let g = vec3<f32>(dot(shape.to_cell[0], q), dot(shape.to_cell[1], q), dot(shape.to_cell[2], q));
    let top = vec3<f32>(shape.size.xyz) - vec3<f32>(1.0);
    if (any(g < vec3<f32>(0.0)) || any(g > top)) {
        return;
    }
    let on = 1.0 - smoothstep(0.6, 1.4, abs(shape_distance(g) + SHAPE_SKIN));
    if (on <= 0.0) {
        return;
    }
    let e = 1.0;
    let slope = vec3<f32>(
        shape_distance(g + vec3<f32>(e, 0.0, 0.0)) - shape_distance(g - vec3<f32>(e, 0.0, 0.0)),
        shape_distance(g + vec3<f32>(0.0, e, 0.0)) - shape_distance(g - vec3<f32>(0.0, e, 0.0)),
        shape_distance(g + vec3<f32>(0.0, 0.0, e)) - shape_distance(g - vec3<f32>(0.0, 0.0, e)),
    );
    let n = phys_normalize(slope * top / shape_reach());
    let glow = shape_glow(shape_place(p), n) * (shape.gain.x * on);
    if (glow.x + glow.y + glow.z > 0.0) {
        phys_deposit((gid.y * w + gid.x) * PHYS_LIGHT_WORDS, glow, z * SHAPE_NEARER);
    }
}

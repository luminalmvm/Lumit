@group(0) @binding(13) var<storage, read> phys_dust_state: array<vec4<u32>>;
@group(0) @binding(29) var<storage, read_write> phys_dust_words: array<f32>;
@group(0) @binding(30) var<storage, read_write> phys_dust_sigma: array<atomic<u32>>;
@group(0) @binding(31) var<storage, read_write> phys_haze_soften: array<f32>;
@group(0) @binding(32) var<storage, read_write> phys_dust_bounds: array<atomic<u32>>;
@group(0) @binding(33) var<storage, read> phys_dust_sigma_in: array<u32>;

const PHYS_DUST_HEAD: u32 = 20u;
const PHYS_DUST_SIDE: u32 = 32u;
const PHYS_DUST_CELLS: u32 = 32768u;
const PHYS_DUST_FIXED: f32 = 256.0;
const PHYS_DUST_PUFF: f32 = 1000.0;
const PHYS_DUST_SKIP: u32 = 0x24000u;

fn phys_dust_lit(i: u32) -> vec4<f32> {
    let k = i * 4u;
    return vec4<f32>(phys_dust_words[k], phys_dust_words[k + 1u], phys_dust_words[k + 2u], phys_dust_words[k + 3u]);
}

fn phys_dust_put(i: u32, v: vec4<f32>) {
    let k = i * 4u;
    phys_dust_words[k] = v.x;
    phys_dust_words[k + 1u] = v.y;
    phys_dust_words[k + 2u] = v.z;
    phys_dust_words[k + 3u] = v.w;
}

fn phys_dust_key(f: f32) -> u32 {
    let u = bitcast<u32>(f);
    return select(~u, u | 0x80000000u, f >= 0.0);
}

fn phys_dust_unkey(k: u32) -> f32 {
    return bitcast<f32>(select(~k, k & 0x7FFFFFFFu, (k & 0x80000000u) != 0u));
}

fn phys_dust_slot(i: u32) -> vec4<f32> {
    if (i >= phys_dust_state[0].y) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let at = 1u + i * 4u;
    let d = phys_dust_state[at + 3u];
    if ((d.w & PHYS_DUST_SKIP) != 0u) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    let a = phys_dust_state[at];
    let p = vec3<f32>(bitcast<f32>(a.x), bitcast<f32>(a.y), bitcast<f32>(a.z));
    if (!(abs(p.x) < 1e9 && abs(p.y) < 1e9 && abs(p.z) < 1e9)) {
        return vec4<f32>(0.0, 0.0, 0.0, -1.0);
    }
    return vec4<f32>(p, bitcast<f32>(phys_dust_state[at + 2u].x));
}

fn phys_dust_dims() -> vec3<i32> {
    return vec3<i32>(phys_dust_lit(18u).xyz);
}

fn phys_dust_index(c: vec3<i32>, d: vec3<i32>) -> u32 {
    return u32((c.z * d.y + c.y) * d.x + c.x);
}

@compute @workgroup_size(64)
fn phys_dust_bounds_pass(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let i = (wg.y * groups.x + wg.x) * 64u + lane;
    let s = phys_dust_slot(i);
    if (s.w < 0.0) {
        return;
    }
    for (var k = 0u; k < 3u; k = k + 1u) {
        let key = phys_dust_key(s[k]);
        atomicMin(&phys_dust_bounds[k], key);
        atomicMax(&phys_dust_bounds[3u + k], key);
    }
}

@compute @workgroup_size(1)
fn phys_dust_frame() {
    let lo = vec3<f32>(phys_dust_unkey(atomicLoad(&phys_dust_bounds[0])), phys_dust_unkey(atomicLoad(&phys_dust_bounds[1])), phys_dust_unkey(atomicLoad(&phys_dust_bounds[2])));
    let hi = vec3<f32>(phys_dust_unkey(atomicLoad(&phys_dust_bounds[3])), phys_dust_unkey(atomicLoad(&phys_dust_bounds[4])), phys_dust_unkey(atomicLoad(&phys_dust_bounds[5])));
    if (!(all(hi >= lo))) {
        phys_dust_put(18u, vec4<f32>(0.0, 0.0, 0.0, phys_dust_lit(18u).w));
        return;
    }
    let e = hi - lo;
    let cell = max(max(max(e.x, e.y), e.z) / f32(PHYS_DUST_SIDE - 2u), 1e-4);
    let d = min(ceil(e / cell) + 2.0, vec3<f32>(f32(PHYS_DUST_SIDE)));
    phys_dust_put(17u, vec4<f32>(lo - cell, 1.0 / cell));
    phys_dust_put(18u, vec4<f32>(d, phys_dust_lit(18u).w));
}

@compute @workgroup_size(64)
fn phys_haze_gather(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let i = (wg.y * groups.x + wg.x) * 64u + lane;
    let s = phys_dust_slot(i);
    let d = phys_dust_dims();
    if (s.w < 0.0 || d.x < 1) {
        return;
    }
    let o = phys_dust_lit(17u);
    let g = (s.xyz - o.xyz) * o.w;
    let c = vec3<i32>(floor(g));
    if (any(g < vec3<f32>(0.0)) || any(c >= d)) {
        return;
    }
    let r = s.w * 0.5;
    let sigma = o.w * o.w * o.w * phys_dust_lit(1u).w * PHYS_DUST_PUFF * 3.14159274 * r * r;
    atomicAdd(&phys_dust_sigma[phys_dust_index(c, d)], u32(min(sigma, 10000.0) * PHYS_DUST_FIXED));
}

@compute @workgroup_size(64)
fn phys_dust_blur_pass(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let i = (wg.y * groups.x + wg.x) * 64u + lane;
    let d = phys_dust_dims();
    let n = u32(max(d.x * d.y * d.z, 0));
    if (i >= n) {
        return;
    }
    let c = vec3<i32>(i32(i) % d.x, (i32(i) / d.x) % d.y, i32(i) / (d.x * d.y));
    var sum = 0.0;
    for (var k = 0; k < 27; k = k + 1) {
        let o = vec3<i32>(k % 3 - 1, (k / 3) % 3 - 1, k / 9 - 1);
        let at = c + o;
        if (any(at < vec3<i32>(0)) || any(at >= d)) {
            continue;
        }
        let w = select(0.5, 0.25, o.x != 0) * select(0.5, 0.25, o.y != 0) * select(0.5, 0.25, o.z != 0);
        sum = sum + w * f32(phys_dust_sigma_in[phys_dust_index(at, d)]) / PHYS_DUST_FIXED;
    }
    phys_haze_soften[i] = sum;
}

fn phys_dust_sample(g: vec3<f32>, d: vec3<i32>) -> f32 {
    let c = vec3<i32>(floor(g));
    let f = g - vec3<f32>(c);
    var t = 0.0;
    for (var k = 0u; k < 8u; k = k + 1u) {
        let at = c + vec3<i32>(i32(k & 1u), i32((k >> 1u) & 1u), i32(k >> 2u));
        if (any(at < vec3<i32>(0)) || any(at >= d)) {
            continue;
        }
        let w = select(1.0 - f.x, f.x, (k & 1u) != 0u) * select(1.0 - f.y, f.y, (k & 2u) != 0u) * select(1.0 - f.z, f.z, (k & 4u) != 0u);
        t = t + w * phys_haze_soften[phys_dust_index(at, d)];
    }
    return t;
}

@compute @workgroup_size(64)
fn phys_haze_trace(@builtin(workgroup_id) wg: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>, @builtin(local_invocation_index) lane: u32) {
    let i = (wg.y * groups.x + wg.x) * 64u + lane;
    let d = phys_dust_dims();
    let n = u32(max(d.x * d.y * d.z, 0));
    let volumes = u32(phys_dust_lit(18u).w);
    if (i >= n * volumes) {
        return;
    }
    let v = i / n;
    let cell = i % n;
    let c = vec3<i32>(i32(cell) % d.x, (i32(cell) / d.x) % d.y, i32(cell) / (d.x * d.y));
    let o = phys_dust_lit(17u);
    let h = 1.0 / o.w;
    let x = o.xyz + (vec3<f32>(c) + 0.5) * h;
    var dir = -phys_dust_lit(1u).xyz;
    var dmax = 1e30;
    if (u32(phys_dust_lit(0u).w) > 0u) {
        let pos = phys_dust_lit(5u + v * 3u);
        let kind = u32(pos.w);
        if (kind == 1u || kind == 2u) {
            let to = pos.xyz - x;
            dmax = length(to);
            dir = to / max(dmax, 1e-6);
        } else if (kind == 0u) {
            dir = -phys_dust_lit(6u + v * 3u).xyz;
        }
    }
    let dv = vec3<f32>(d);
    var tau = 0.0;
    for (var k = 1; k <= 510; k = k + 1) {
        let s = h * (f32(k) - 0.5);
        if (s > dmax) {
            break;
        }
        let g = (x + dir * s - o.xyz) * o.w - 0.5;
        if (any(g > dv) || min(min(g.x, g.y), g.z) < -1.0) {
            break;
        }
        tau = tau + h * phys_dust_sample(g, d);
        if (tau > 40.0) {
            break;
        }
    }
    let a = phys_dust_lit(19u).x;
    let t = (exp(-tau) + a * 0.5 * exp(-tau * 0.5) + a * a * 0.25 * exp(-tau * 0.25)) / (1.0 + a * 0.5 + a * a * 0.25);
    phys_dust_words[PHYS_DUST_HEAD * 4u + v * n + cell] = t;
}

@group(0) @binding(0) var stir_out: texture_storage_3d<rgba8snorm, write>;
@group(0) @binding(1) var fine_out: texture_storage_3d<rgba8snorm, write>;
@group(0) @binding(2) var finer: texture_3d<f32>;

fn pcg3d(v0: vec3<u32>) -> vec3<u32> {
    var v = v0 * 1664525u + 1013904223u;
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    v = v ^ (v >> vec3<u32>(16u));
    v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
    return v;
}
fn hash3(c: vec3<i32>, p: i32, seed: u32) -> vec3<f32> {
    let w = ((c % p) + p) % p;
    let h = pcg3d(vec3<u32>(w) + vec3<u32>(seed, seed * 7u + 3u, seed * 13u + 5u));
    return vec3<f32>(h) * (1.0 / 4294967295.0);
}
fn grad(c: vec3<i32>, p: i32, seed: u32) -> vec3<f32> {
    return normalize(hash3(c, p, seed) * 2.0 - 1.0 + vec3<f32>(1e-4));
}
fn perlin(p: vec3<f32>, period: i32, seed: u32) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var v: array<f32, 8>;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u);
        v[k] = dot(grad(i + o, period, seed), f - vec3<f32>(o));
    }
    let a = mix(mix(v[0], v[1], u.x), mix(v[2], v[3], u.x), u.y);
    let b = mix(mix(v[4], v[5], u.x), mix(v[6], v[7], u.x), u.y);
    return mix(a, b, u.z);
}
fn fbm(p: vec3<f32>, freq: i32, octaves: i32, seed: u32) -> f32 {
    var sum = 0.0; var amp = 1.0; var norm = 0.0; var f = freq;
    for (var o = 0; o < octaves; o++) {
        sum += perlin(p * f32(f), f, seed + u32(o) * 101u) * amp;
        norm += amp; amp *= 0.5; f *= 2;
    }
    return sum / norm;
}
fn worley(p01: vec3<f32>, cells: i32, seed: u32) -> f32 {
    let p = p01 * f32(cells);
    let i = vec3<i32>(floor(p));
    let f = fract(p);
    var best = 10.0;
    for (var z = -1; z <= 1; z++) { for (var y = -1; y <= 1; y++) { for (var x = -1; x <= 1; x++) {
        let o = vec3<i32>(x, y, z);
        let d = vec3<f32>(o) + hash3(i + o, cells, seed) - f;
        best = min(best, dot(d, d));
    } } }
    return 1.0 - clamp(sqrt(best), 0.0, 1.0);
}
fn potential(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(fbm(p, 4, 2, 3u), fbm(p, 4, 2, 29u), fbm(p, 4, 2, 57u));
}
@compute @workgroup_size(4, 4, 4)
fn gen_stir(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = 64.0;
    if (any(id >= vec3<u32>(64u))) { return; }
    let p = (vec3<f32>(id) + 0.5) / n;
    let e = 0.5 / n;
    let x = potential(p + vec3<f32>(e, 0.0, 0.0)) - potential(p - vec3<f32>(e, 0.0, 0.0));
    let y = potential(p + vec3<f32>(0.0, e, 0.0)) - potential(p - vec3<f32>(0.0, e, 0.0));
    let z = potential(p + vec3<f32>(0.0, 0.0, e)) - potential(p - vec3<f32>(0.0, 0.0, e));
    let c = vec3<f32>(y.z - z.y, z.x - x.z, x.y - y.x) / (2.0 * e) * 0.16;
    textureStore(stir_out, vec3<i32>(id), vec4<f32>(c, fbm(p, 4, 4, 91u) * 1.6) * 0.5);
}
@compute @workgroup_size(4, 4, 4)
fn gen_fine(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = 96.0;
    if (any(id >= vec3<u32>(96u))) { return; }
    let p = (vec3<f32>(id) + 0.5) / n;
    let w = worley(p, 6, 41u) * 0.55 + worley(p, 12, 61u) * 0.3 + worley(p, 24, 81u) * 0.15;
    let r = fbm(p + vec3<f32>(0.37), 6, 4, 131u) * 1.6;
    let o = fbm(p + vec3<f32>(0.71), 6, 4, 211u) * 1.6;
    let q = fbm(p + vec3<f32>(0.1), 6, 4, 171u) * 1.6;
    textureStore(fine_out, vec3<i32>(id), vec4<f32>((w - 0.45) * 0.9 + q * 0.5, q, r, o) * 0.5);
}
@compute @workgroup_size(4, 4, 4)
fn gen_less(@builtin(global_invocation_id) id: vec3<u32>) {
    if (any(id >= textureDimensions(fine_out))) { return; }
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k++) {
        sum += textureLoad(finer, vec3<i32>(id) * 2 + vec3<i32>(k & 1, (k >> 1u) & 1, k >> 2u), 0);
    }
    textureStore(fine_out, vec3<i32>(id), sum * 0.125);
}

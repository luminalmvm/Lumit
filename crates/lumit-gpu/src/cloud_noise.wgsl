@group(0) @binding(0) var shape_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(1) var detail_out: texture_storage_3d<rgba16float, write>;
@group(0) @binding(2) var weather_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(3) var weather_in: texture_2d<f32>;
@group(0) @binding(4) var room_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(5) var shape_in: texture_3d<f32>;
@group(0) @binding(6) var shape_room_out: texture_storage_3d<rgba16float, write>;

fn pcg3d(v0: vec3<u32>) -> vec3<u32> {
  var v = v0 * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v = v ^ (v >> vec3<u32>(16u));
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  return v;
}

fn wrapi(c: vec3<i32>, p: i32) -> vec3<i32> {
  var r = c;
  r = select(r, r + vec3<i32>(p), r < vec3<i32>(0));
  r = select(r, r - vec3<i32>(p), r >= vec3<i32>(p));
  return r;
}

fn hash3(c: vec3<i32>, seed: u32) -> vec3<f32> {
  let h = pcg3d(vec3<u32>(c) + vec3<u32>(seed, seed * 7u + 3u, seed * 13u + 5u));
  return vec3<f32>(h) * (1.0 / 4294967295.0);
}

fn grad(c: vec3<i32>, period: i32, seed: u32, f: vec3<f32>) -> f32 {
  let g = normalize(hash3(wrapi(c, period), seed) * 2.0 - 1.0 + vec3<f32>(1e-4));
  return dot(g, f);
}

fn perlin(p: vec3<f32>, period: i32, seed: u32) -> f32 {
  let i = vec3<i32>(floor(p));
  let f = fract(p);
  let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
  let n000 = grad(i + vec3<i32>(0, 0, 0), period, seed, f - vec3<f32>(0.0, 0.0, 0.0));
  let n100 = grad(i + vec3<i32>(1, 0, 0), period, seed, f - vec3<f32>(1.0, 0.0, 0.0));
  let n010 = grad(i + vec3<i32>(0, 1, 0), period, seed, f - vec3<f32>(0.0, 1.0, 0.0));
  let n110 = grad(i + vec3<i32>(1, 1, 0), period, seed, f - vec3<f32>(1.0, 1.0, 0.0));
  let n001 = grad(i + vec3<i32>(0, 0, 1), period, seed, f - vec3<f32>(0.0, 0.0, 1.0));
  let n101 = grad(i + vec3<i32>(1, 0, 1), period, seed, f - vec3<f32>(1.0, 0.0, 1.0));
  let n011 = grad(i + vec3<i32>(0, 1, 1), period, seed, f - vec3<f32>(0.0, 1.0, 1.0));
  let n111 = grad(i + vec3<i32>(1, 1, 1), period, seed, f - vec3<f32>(1.0, 1.0, 1.0));
  let x00 = mix(n000, n100, u.x);
  let x10 = mix(n010, n110, u.x);
  let x01 = mix(n001, n101, u.x);
  let x11 = mix(n011, n111, u.x);
  return mix(mix(x00, x10, u.y), mix(x01, x11, u.y), u.z);
}

fn perlin_fbm(p01: vec3<f32>, freq: i32, octaves: i32, seed: u32) -> f32 {
  var sum = 0.0;
  var amp = 1.0;
  var norm = 0.0;
  var f = freq;
  for (var o = 0; o < octaves; o = o + 1) {
    sum += perlin(p01 * f32(f), f, seed + u32(o) * 101u) * amp;
    norm += amp;
    amp *= 0.5;
    f *= 2;
  }
  return sum / norm;
}

fn worley(p01: vec3<f32>, cells: i32, seed: u32) -> f32 {
  let p = p01 * f32(cells);
  let i = vec3<i32>(floor(p));
  let f = fract(p);
  var best = 10.0;
  for (var z = -1; z <= 1; z = z + 1) {
    for (var y = -1; y <= 1; y = y + 1) {
      for (var x = -1; x <= 1; x = x + 1) {
        let o = vec3<i32>(x, y, z);
        let pt = vec3<f32>(o) + hash3(wrapi(i + o, cells), seed) - f;
        best = min(best, dot(pt, pt));
      }
    }
  }
  return 1.0 - clamp(sqrt(best), 0.0, 1.0);
}

fn worley_fbm(p01: vec3<f32>, cells: i32, seed: u32) -> f32 {
  return worley(p01, cells, seed) * 0.625 + worley(p01, cells * 2, seed + 17u) * 0.25 + worley(p01, cells * 4, seed + 31u) * 0.125;
}

fn remap(x: f32, l0: f32, h0: f32, l1: f32, h1: f32) -> f32 {
  return l1 + (x - l0) * (h1 - l1) / (h0 - l0);
}

@compute @workgroup_size(4, 4, 4)
fn gen_shape(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = 128u;
  if (any(id >= vec3<u32>(n))) { return; }
  let p = (vec3<f32>(id) + 0.5) / f32(n);
  let pf = clamp(perlin_fbm(p, 4, 5, 11u) * 0.75 + 0.5, 0.0, 1.0);
  let w0 = worley_fbm(p, 4, 41u);
  let pw = clamp(remap(pf, 0.0, 1.0, w0, 1.0), 0.0, 1.0);
  let w1 = worley_fbm(p, 8, 53u);
  let w2 = worley_fbm(p, 16, 67u);
  textureStore(shape_out, vec3<i32>(id), vec4<f32>(pw, w0, w1, w2));
}

@compute @workgroup_size(4, 4, 4)
fn gen_detail(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = 32u;
  if (any(id >= vec3<u32>(n))) { return; }
  let p = (vec3<f32>(id) + 0.5) / f32(n);
  let a = worley_fbm(p, 2, 71u);
  let b = worley_fbm(p, 4, 83u);
  let c = worley_fbm(p, 8, 97u);
  textureStore(detail_out, vec3<i32>(id), vec4<f32>(a, b, c, 1.0));
}

@compute @workgroup_size(8, 8, 1)
fn gen_weather(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = 512u;
  if (any(id.xy >= vec2<u32>(n))) { return; }
  let p = vec3<f32>((vec2<f32>(id.xy) + 0.5) / f32(n), 0.37);
  let cov = clamp(perlin_fbm(p, 6, 5, 211u) * 0.9 + 0.5, 0.0, 1.0);
  let w = worley(p, 12, 223u);
  let kind = clamp(perlin_fbm(p, 3, 3, 227u) * 0.9 + 0.5, 0.0, 1.0);
  textureStore(weather_out, vec2<i32>(id.xy), vec4<f32>(clamp(remap(cov, 0.0, 1.0, w * 0.6, 1.0), 0.0, 1.0), kind, w, 1.0));
}

@compute @workgroup_size(8, 8, 1)
fn gen_room(@builtin(global_invocation_id) id: vec3<u32>) {
  if (any(id.xy >= vec2<u32>(128u, 512u))) { return; }
  var pushed = array<vec2<i32>, 4>(vec2<i32>(1), vec2<i32>(9, 7), vec2<i32>(17, 12), vec2<i32>(27, 19));
  let by = pushed[id.y / 128u];
  let lo = vec2<i32>(vec2<u32>(id.x, id.y % 128u)) * 4 - by;
  var top = vec2<f32>(0.0);
  for (var y = 0; y < 4 + 2 * by.y; y = y + 1) {
    for (var x = 0; x < 4 + 2 * by.x; x = x + 1) {
      let c = (lo + vec2<i32>(x, y) + vec2<i32>(512)) % vec2<i32>(512);
      top = max(top, textureLoad(weather_in, c, 0).rg);
    }
  }
  textureStore(room_out, vec2<i32>(id.xy), vec4<f32>(top, 0.0, 1.0));
}

@compute @workgroup_size(4, 4, 4)
fn gen_shape_room(@builtin(global_invocation_id) id: vec3<u32>) {
  if (any(id >= vec3<u32>(32u))) { return; }
  let lo = vec3<i32>(id) * 4 - vec3<i32>(1);
  var top = 0.0;
  var low = 1e9;
  for (var z = 0; z < 6; z = z + 1) {
    for (var y = 0; y < 6; y = y + 1) {
      for (var x = 0; x < 6; x = x + 1) {
        let s = textureLoad(shape_in, (lo + vec3<i32>(x, y, z) + vec3<i32>(128)) % vec3<i32>(128), 0);
        top = max(top, s.r);
        low = min(low, s.g * 0.625 + s.b * 0.25 + s.a * 0.125);
      }
    }
  }
  textureStore(shape_room_out, vec3<i32>(id), vec4<f32>(top, low, 0.0, 1.0));
}

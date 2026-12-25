@group(1) @binding(21) var<storage, read_write> gas_cache_acc: array<vec4<f32>>;
@group(1) @binding(22) var<storage, read_write> gas_cache_occ: array<u32>;
@group(1) @binding(23) var<storage, read> gas_cache_icdf: array<f32>;
@group(1) @binding(24) var<uniform> gas_cache_run: vec4<u32>;
@group(1) @binding(26) var<storage, read_write> gas_cache_fill: array<u32>;
@group(1) @binding(25) var gas_cache_out: texture_storage_3d<rgba16float, write>;

const GAS_FINE: i32 = 4;
const GAS_INCH: f32 = 0.002;

struct GasRng { s: u32 };

fn gas_pcg(v: u32) -> u32 {
  let s = v * 747796405u + 2891336453u;
  let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
  return (w >> 22u) ^ w;
}

fn gas_rnd(r: ptr<function, GasRng>) -> f32 {
  (*r).s = gas_pcg((*r).s);
  return f32((*r).s >> 8u) * (1.0 / 16777216.0);
}

fn gas_cells() -> vec3<u32> {
  let c = gas.clouds[0];
  return vec3<u32>(u32(c.cache_size.w), u32(c.cache_lo.w), u32(c.cache_size.w));
}

fn gas_cell_size() -> vec3<f32> {
  let c = gas.clouds[0];
  return vec3<f32>(c.cache_size.x, c.extent.y, c.cache_size.z) / vec3<f32>(gas_cells());
}

fn gas_cell_centre(id: vec3<u32>) -> vec3<f32> {
  let c = gas.clouds[0];
  let lo = vec3<f32>(c.cache_lo.x, 0.0, c.cache_lo.z);
  return lo + (vec3<f32>(id) + 0.5) * gas_cell_size();
}

fn gas_cell_index(id: vec3<u32>) -> u32 {
  let n = gas_cells();
  return (id.z * n.y + id.y) * n.x + id.x;
}

fn gas_cell_count() -> u32 {
  let n = gas_cells();
  return n.x * n.y * n.z;
}

fn gas_bake_span(o: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[0];
  let hi_box = c.extent.xyz;
  let safe = select(d, vec3<f32>(1e-12), abs(d) < vec3<f32>(1e-12));
  let t0 = -o / safe;
  let t1 = (hi_box - o) / safe;
  let lo = min(t0, t1);
  let hi = max(t0, t1);
  var s = vec2<f32>(lo.y, hi.y);
  if (c.extent.w < 0.5) {
    s = vec2<f32>(max(s.x, max(lo.x, lo.z)), min(s.y, min(hi.x, hi.z)));
  }
  return vec2<f32>(max(s.x, 0.0), min(s.y, c.light.z));
}

fn gas_bake_density(q: vec3<f32>, r: ptr<function, GasRng>) -> f32 {
  let n = vec3<i32>(gas_cells()) * GAS_FINE;
  var v = vec3<i32>(floor(q * f32(GAS_FINE) - 0.5 + vec3<f32>(gas_rnd(r), gas_rnd(r), gas_rnd(r))));
  if (gas.clouds[0].extent.w > 0.5) {
    v.x = ((v.x % n.x) + n.x) % n.x;
    v.z = ((v.z % n.z) + n.z) % n.z;
  }
  v = clamp(v, vec3<i32>(0), n - 1);
  let word = gas_cache_fill[u32((v.z * n.y + v.y) * (n.x / 4) + v.x / 4)];
  return f32((word >> (8u * u32(v.x % 4))) & 255u) * ((1.0 - GAS_ALBEDO * GAS_PEAK) / 255.0);
}

fn gas_bake_jump(q: vec3<f32>, pace: vec3<f32>, clear: f32) -> f32 {
  let safe = select(pace, vec3<f32>(1e-12), abs(pace) < vec3<f32>(1e-12));
  let at = floor(q);
  let wall = select(at - (clear - 1.0) - GAS_INCH, at + clear + GAS_INCH, safe > vec3<f32>(0.0));
  let out = (wall - q) / safe;
  return min(out.x, min(out.y, out.z));
}

fn gas_bake_flight(o: vec3<f32>, d: vec3<f32>, r: ptr<function, GasRng>) -> f32 {
  let c = gas.clouds[0];
  let sigma = c.shape.w;
  let seg = gas_bake_span(o, d);
  var t = seg.x;
  if (sigma <= 0.0) { return -1.0; }
  let n = vec3<i32>(gas_cells());
  let size = gas_cell_size();
  let lo = vec3<f32>(c.cache_lo.x, 0.0, c.cache_lo.z);
  let pace = d / size;
  for (var turn = 0u; turn < 65536u; turn = turn + 1u) {
    if (!(t < seg.y)) { break; }
    let q = (o + d * t - lo) / size;
    let at = floor(q);
    var cell = vec3<i32>(at);
    cell.y = clamp(cell.y, 0, n.y - 1);
    if (c.extent.w > 0.5) {
      cell.x = ((cell.x % n.x) + n.x) % n.x;
      cell.z = ((cell.z % n.z) + n.z) % n.z;
    } else {
      cell = clamp(cell, vec3<i32>(0), n - 1);
    }
    let clear = f32(gas_cache_occ[2u * gas_cell_count() + gas_cell_index(vec3<u32>(cell))]);
    if (clear > 0.0) {
      t += gas_bake_jump(q, pace, clear);
      continue;
    }
    t += -log(1.0 - gas_rnd(r)) / sigma;
    if (t >= seg.y) { break; }
    if (gas_rnd(r) < gas_bake_density((o + d * t - lo) / size, r)) { return t; }
  }
  return -1.0;
}

fn gas_bake_sun(p: vec3<f32>) -> f32 {
  return gas_sun_tau(0u, p).w;
}

fn gas_bake_cos(u: f32) -> f32 {
  let n = arrayLength(&gas_cache_icdf);
  let x = u * f32(n - 1u);
  let k = min(u32(x), n - 2u);
  return clamp(mix(gas_cache_icdf[k], gas_cache_icdf[k + 1u], x - f32(k)), -1.0, 1.0);
}

fn gas_bake_turn(d: vec3<f32>, r: ptr<function, GasRng>) -> vec3<f32> {
  let c = gas_bake_cos(gas_rnd(r));
  let s = sqrt(max(0.0, 1.0 - c * c));
  let ph = 2.0 * GAS_PI * gas_rnd(r);
  let sg = select(-1.0, 1.0, d.z >= 0.0);
  let a = -1.0 / (sg + d.z);
  let b = d.x * d.y * a;
  let t = vec3<f32>(1.0 + sg * d.x * d.x * a, sg * b, -sg * d.x);
  let bb = vec3<f32>(b, sg + d.y * d.y * a, -d.y);
  return normalize(t * (s * cos(ph)) + bb * (s * sin(ph)) + d * c);
}

fn gas_bake_sky(d: vec3<f32>) -> f32 {
  let c = gas.clouds[0];
  if (gas_env.colour.w > 0.5) {
    let w = vec3<f32>(0.2126, 0.7152, 0.0722);
    let world = normalize(c.to_deck[0].xyz * d.x + c.to_deck[1].xyz * d.y + c.to_deck[2].xyz * d.z);
    let up = dot(textureSampleLevel(gas_env_irr, gas_env_samp, env_turn(gas_env, c.up.xyz), 0.0).rgb, w) / GAS_PI;
    let seen = textureSampleLevel(gas_env_spec, gas_env_samp, env_turn(gas_env, world), 0.25 * gas_env.turn0.w).rgb;
    return dot(seen, w) / max(up, 1e-6);
  }
  return 1.0;
}

fn gas_balanced(a: f32, b: f32) -> f32 {
  return a * b / (a + b);
}

fn gas_bake_path(o0: vec3<f32>, d0: vec3<f32>, r: ptr<function, GasRng>) -> vec2<f32> {
  let c = gas.clouds[0];
  let s = c.sun.xyz;
  let albedo = GAS_ALBEDO * (1.0 - GAS_PEAK) / (1.0 - GAS_ALBEDO * GAS_PEAK);
  var o = o0;
  var d = d0;
  var thr = 1.0;
  var sun = 0.0;
  var sky = 0.0;
  var bounce = 0u;
  var before = 0.0;
  loop {
    let t = gas_bake_flight(o, d, r);
    if (t < 0.0) {
      sky += thr * gas_bake_sky(d);
      break;
    }
    o += d * t;
    thr *= albedo;
    let phase = gas_rest(dot(d, s));
    let weight = select(phase, gas_balanced(before, phase), bounce > 0u);
    sun += thr * weight * gas_bake_sun(o);
    bounce += 1u;
    if (bounce >= 512u) { break; }
    let guided = gas_bake_turn(s, r);
    let next = gas_bake_flight(o, guided, r);
    if (next >= 0.0) {
      let w = gas_balanced(gas_rest(dot(d, guided)), gas_rest(dot(guided, s)));
      sun += thr * albedo * w * gas_bake_sun(o + guided * next);
    }
    let turned = gas_bake_turn(d, r);
    before = gas_rest(dot(d, turned));
    d = turned;
    if (bounce > 16u) {
      if (gas_rnd(r) > thr) { break; }
      thr = 1.0;
    }
  }
  return vec2<f32>(sun, sky);
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_occupy(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = gas_cells();
  if (any(id >= n)) { return; }
  let size = gas_cell_size();
  let lo = gas_cell_centre(id) - 0.5 * size;
  var hit = 0u;
  for (var k = 0u; k < 64u; k = k + 1u) {
    let f = (vec3<f32>(f32(k % 4u), f32((k / 4u) % 4u), f32(k / 16u)) + 0.5) / 4.0;
    if (gas_base(0u, lo + f * size) > 0.0) {
      hit = 1u;
      break;
    }
  }
  gas_cache_occ[gas_cell_index(id)] = hit;
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_fine(@builtin(global_invocation_id) id0: vec3<u32>) {
  let n = gas_cells() * u32(GAS_FINE);
  let id = vec3<u32>(id0.x, id0.y, id0.z + gas_cache_run.z);
  if (id.x * 4u >= n.x || id.y >= n.y || id.z >= n.z) { return; }
  let c = gas.clouds[0];
  let lo = vec3<f32>(c.cache_lo.x, 0.0, c.cache_lo.z);
  let size = gas_cell_size() / f32(GAS_FINE);
  var word = 0u;
  for (var k = 0u; k < 4u; k = k + 1u) {
    let p = lo + (vec3<f32>(f32(id.x * 4u + k), f32(id.y), f32(id.z)) + 0.5) * size;
    let part = clamp(gas_full(0u, p, gas_base(0u, p)) / max(c.shape.w, 1e-30), 0.0, 1.0);
    word |= u32(part * 255.0 + 0.5) << (8u * k);
  }
  gas_cache_fill[(id.z * n.y + id.y) * (n.x / 4u) + id.x] = word;
}

fn gas_cache_near(id: vec3<u32>, k: i32) -> vec3<u32> {
  let n = vec3<i32>(gas_cells());
  var q = vec3<i32>(id) + vec3<i32>(k % 3 - 1, (k / 3) % 3 - 1, k / 9 - 1);
  q.y = clamp(q.y, 0, n.y - 1);
  if (gas.clouds[0].extent.w > 0.5) {
    q = vec3<i32>((q.x + n.x) % n.x, q.y, (q.z + n.z) % n.z);
  } else {
    q = clamp(q, vec3<i32>(0), n - 1);
  }
  return vec3<u32>(q);
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_need(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = gas_cells();
  if (any(id >= n)) { return; }
  var need = 0u;
  for (var k = 0; k < 27; k = k + 1) {
    need = max(need, gas_cache_occ[gas_cell_index(gas_cache_near(id, k))]);
  }
  gas_cache_occ[gas_cell_count() + gas_cell_index(id)] = need;
  gas_cache_occ[2u * gas_cell_count() + gas_cell_index(id)] = select(gas_cache_run.w, 0u, need != 0u);
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_reach(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = gas_cells();
  if (any(id >= n)) { return; }
  let clear = 2u * gas_cell_count();
  var most = gas_cache_occ[clear + gas_cell_index(id)];
  if (most == 0u) { return; }
  for (var k = 0; k < 27; k = k + 1) {
    most = min(most, gas_cache_occ[clear + gas_cell_index(gas_cache_near(id, k))] + 1u);
  }
  gas_cache_occ[clear + gas_cell_index(id)] = most;
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_trace(@builtin(global_invocation_id) id0: vec3<u32>) {
  let n = gas_cells();
  let id = vec3<u32>(id0.x, id0.y + (gas_cache_run.w >> 16u), id0.z + gas_cache_run.z);
  if (any(id >= n) || id0.z >= (gas_cache_run.w & 0xffffu)) { return; }
  let cell = gas_cell_index(id);
  if (gas_cache_occ[gas_cell_count() + cell] == 0u) { return; }
  let p = gas_cell_centre(id);
  let base = cell * 5u;
  var a: array<vec4<f32>, 5>;
  for (var j = 0u; j < 5u; j = j + 1u) { a[j] = gas_cache_acc[base + j]; }
  for (var i = 0u; i < gas_cache_run.y; i = i + 1u) {
    var r: GasRng;
    r.s = gas_pcg(cell * 9781u + gas_pcg((gas_cache_run.x + i) * 6271u + 1u));
    let z = 1.0 - 2.0 * gas_rnd(&r);
    let ph = 2.0 * GAS_PI * gas_rnd(&r);
    let rr = sqrt(max(0.0, 1.0 - z * z));
    let w = vec3<f32>(rr * cos(ph), z, rr * sin(ph));
    let l = gas_bake_path(p, w, &r);
    let y = gas_sh9(w);
    a[0] += l.x * vec4<f32>(y[0], y[1], y[2], y[3]);
    a[1] += l.x * vec4<f32>(y[4], y[5], y[6], y[7]);
    a[2] += vec4<f32>(l.x * y[8], l.y * vec3<f32>(y[0], y[1], y[2]));
    a[3] += l.y * vec4<f32>(y[3], y[4], y[5], y[6]);
    a[4] += l.y * vec4<f32>(y[7], y[8], 0.0, 0.0);
  }
  for (var j = 0u; j < 5u; j = j + 1u) { gas_cache_acc[base + j] = a[j]; }
}

@compute @workgroup_size(4, 4, 4)
fn gas_cache_resolve(@builtin(global_invocation_id) id: vec3<u32>) {
  let n = gas_cells();
  if (any(id >= n)) { return; }
  let cells = gas_cell_count();
  var sum: array<vec4<f32>, 5>;
  var weight = 0.0;
  if (gas_cache_occ[cells + gas_cell_index(id)] != 0u) {
    for (var k = 0; k < 27; k = k + 1) {
      let q = gas_cache_near(id, k);
      let at = gas_cell_index(q);
      if (gas_cache_occ[cells + at] == 0u) { continue; }
      let o = vec3<i32>(k % 3, (k / 3) % 3, k / 9);
      let w = f32((1 + o.x % 2) * (1 + o.y % 2) * (1 + o.z % 2));
      weight += w;
      for (var j = 0u; j < 5u; j = j + 1u) { sum[j] += w * gas_cache_acc[at * 5u + j]; }
    }
  }
  let k = select(0.0, 4.0 * GAS_PI / (f32(max(gas_cache_run.x, 1u)) * weight), weight > 0.0);
  for (var j = 0u; j < 5u; j = j + 1u) {
    textureStore(gas_cache_out, vec3<i32>(vec3<u32>(id.x, id.y + j * n.y, id.z)), sum[j] * k);
  }
}

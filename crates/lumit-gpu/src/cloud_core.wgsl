struct GasCloud {
  to_deck: array<vec4<f32>, 3>,
  extent: vec4<f32>,
  scale: vec4<f32>,
  shape: vec4<f32>,
  off_shape: vec4<f32>,
  off_detail: vec4<f32>,
  off_weather: vec4<f32>,
  sun: vec4<f32>,
  sun_col: vec4<f32>,
  sky: vec4<f32>,
  up: vec4<f32>,
  light: vec4<f32>,
  grid_lo: vec4<f32>,
  grid_size: vec4<f32>,
  cache_lo: vec4<f32>,
  cache_size: vec4<f32>,
};

struct Gas {
  eye: vec4<f32>,
  right: vec4<f32>,
  down: vec4<f32>,
  forward: vec4<f32>,
  px: vec4<f32>,
  steps: vec4<f32>,
  clouds: array<GasCloud, 4>,
  shutter: vec4<f32>,
  views: array<vec4<f32>, 132>,
  shifts: array<vec4<f32>, 132>,
};

var<private> gas_sample: u32 = 0u;

struct GasSeen {
  light: vec3<f32>,
  left: f32,
  middle: f32,
};

const GAS_PI: f32 = 3.14159265;
const GAS_OPAQUE: f32 = 0.003;
const GAS_DROPLET: f32 = 10.0;
const GAS_PEAK: f32 = 0.518045;
const GAS_PEAK_G: f32 = 0.988177;
const GAS_P1: f32 = 0.864164;
const GAS_P2: f32 = 0.787629;
const GAS_ALBEDO: f32 = 0.99;
const GAS_PLANES: f32 = 5.0;
const GAS_THICK: f32 = 0.7;
const GAS_PARTS: f32 = 8.0;
const GAS_MAP: u32 = 1024u;
const GAS_VARY: f32 = 0.7;
const GAS_PUSH: f32 = 0.4;

fn gas_remap(x: f32, l0: f32, h0: f32, l1: f32, h1: f32) -> f32 {
  return l1 + (x - l0) * (h1 - l1) / (h0 - l0);
}

fn gas_point(i: u32, q: vec4<f32>) -> vec3<f32> {
  let m = gas.clouds[i].to_deck;
  return vec3<f32>(dot(m[0], q), dot(m[1], q), dot(m[2], q)) + gas.shifts[gas_sample * 4u + i].xyz * q.w;
}

fn gas_map_texel(i: u32, at: vec2<u32>) -> f32 {
  let k = (i * GAS_MAP + at.y) * GAS_MAP + at.x;
  let pair = unpack2x16unorm(gas_map[k >> 1u]);
  return select(pair.x, pair.y, (k & 1u) == 1u);
}

fn gas_mapped(i: u32, p: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  if (c.off_weather.z < 0.5) { return 1.0; }
  let uv = vec2<f32>(p.x / c.extent.x, 1.0 - p.z / c.extent.z);
  if (any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0))) { return 1.0; }
  let f = clamp(uv * f32(GAS_MAP) - 0.5, vec2<f32>(0.0), vec2<f32>(f32(GAS_MAP - 1u)));
  let a = vec2<u32>(floor(f));
  let b = min(a + 1u, vec2<u32>(GAS_MAP - 1u));
  let t = f - floor(f);
  let near = mix(gas_map_texel(i, a), gas_map_texel(i, vec2<u32>(b.x, a.y)), t.x);
  let far = mix(gas_map_texel(i, vec2<u32>(a.x, b.y)), gas_map_texel(i, b), t.x);
  return mix(near, far, t.y);
}

fn gas_varied(i: u32, p: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  if (c.off_weather.w < 0.5) { return c.scale.w; }
  let u = p.xz / c.scale.z + c.off_weather.xy;
  let at = vec2<f32>(2.0 * u.x - u.y, u.x + 2.0 * u.y) / 5.0;
  let v = textureSampleLevel(gas_weather, gas_samp, at, 0.0).g;
  return c.scale.w * (1.0 - GAS_VARY * (1.0 - c.scale.w) * (1.0 - smoothstep(0.3, 0.7, v)));
}

fn gas_cover(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  if (c.scale.w <= 0.0 || h <= 0.0 || h >= 1.0) { return vec2<f32>(0.0); }
  let round = c.off_detail.w;
  var s = vec4<f32>(0.5);
  if (round > 0.0) {
    s = textureSampleLevel(gas_shape, gas_samp, p / (c.scale.x * 1.6) + c.off_shape.zxy, 0.0);
  }
  let push = vec3<f32>(GAS_PUSH * (s.g - 0.5), 0.0, 0.7 * GAS_PUSH * (s.b - 0.5)) * (2.0 * round * c.scale.x);
  let w = textureSampleLevel(gas_weather, gas_samp, (p.xz + push.xz) / c.scale.z + c.off_weather.xy, 0.0);
  let top = mix(0.3, mix(0.45, 1.0, w.g), c.shape.x);
  let hg = gas_rise(h, top);
  if (hg <= 0.0 || w.r <= 1.0 - c.scale.w) { return vec2<f32>(0.0); }
  let most = gas_varied(i, p);
  if (w.r <= 1.0 - most) { return vec2<f32>(0.0); }
  let boxed = c.extent.w < 0.5;
  let q = p + 2.0 * push;
  var need = 0.0;
  if (round > 0.0) {
    let rise = clamp(h / top, 0.0, 1.0);
    let up = max(rise - 0.2, 0.0) / 0.8;
    let low = 1.0 - smoothstep(0.0, 0.3, rise);
    need = min(round * (0.6 * up * up + 0.15 * low + 0.3 * (1.0 - s.g) + 0.1 * (1.0 - s.b)), 0.95);
  }
  let cover = most * gas_mapped(i, q);
  if (cover <= 0.0) { return vec2<f32>(0.0); }
  var fade = 1.0;
  if (boxed) {
    let side = min(min(min(q.x, c.extent.x - q.x), min(q.z, c.extent.z - q.z)), min(min(p.x, c.extent.x - p.x), min(p.z, c.extent.z - p.z)));
    if (side <= 0.0) { return vec2<f32>(0.0); }
    fade = smoothstep(0.0, min(c.scale.x, 0.5 * min(c.extent.x, c.extent.z)), side);
  }
  let flat_cov = clamp(gas_remap(w.r, 1.0 - cover, 1.0, 0.0, 1.0), 0.0, 1.0) * fade;
  let cov = clamp((flat_cov - need) / (1.0 - need), 0.0, 1.0);
  if (cov <= 0.0) { return vec2<f32>(0.0); }
  return vec2<f32>(cov, hg);
}

fn gas_shaped(i: u32, p: vec3<f32>, ch: vec2<f32>) -> f32 {
  let c = gas.clouds[i];
  let s = textureSampleLevel(gas_shape, gas_samp, p / c.scale.x + c.off_shape.xyz, 0.0);
  let lf = s.g * 0.625 + s.b * 0.25 + s.a * 0.125;
  let base = clamp(gas_remap(s.r, -(1.0 - lf) * (c.shape.y / 0.6), 1.0, 0.0, 1.0), 0.0, 1.0);
  return clamp(gas_remap(base * ch.y, 1.0 - ch.x, 1.0, 0.0, 1.0), 0.0, 1.0) * ch.x;
}

fn gas_base(i: u32, p: vec3<f32>) -> f32 {
  let ch = gas_cover(i, p);
  if (ch.x <= 0.0) { return 0.0; }
  return gas_shaped(i, p, ch);
}

fn gas_full(i: u32, p: vec3<f32>, b: f32) -> f32 {
  if (b <= 0.0) { return 0.0; }
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  let turned = vec3<f32>(dot(p, vec3<f32>(2.0, 3.0, 6.0)), dot(p, vec3<f32>(3.0, -6.0, 2.0)), dot(p, vec3<f32>(6.0, 2.0, -3.0))) / 7.0;
  let other = vec3<f32>(dot(p, vec3<f32>(1.0, 4.0, 8.0)), dot(p, vec3<f32>(4.0, 7.0, -4.0)), dot(p, vec3<f32>(8.0, -4.0, 1.0))) / 9.0;
  let d = textureSampleLevel(gas_detail, gas_samp, turned / c.scale.y + c.off_detail.xyz, 0.0);
  let e = textureSampleLevel(gas_detail, gas_samp, other / (c.scale.y * 1.83) + c.off_detail.yzx, 0.0);
  let fine = d.r * 0.625 + d.g * 0.25 + d.b * 0.125;
  let wide = e.r * 0.625 + e.g * 0.25 + e.b * 0.125;
  let df = clamp(0.5 + 1.39 * (0.6 * (fine - 0.5) + 0.4 * (wide - 0.5)), 0.0, 1.0);
  let dm = mix(df, 1.0 - df, clamp(h * 4.0, 0.0, 1.0));
  return clamp(c.off_shape.w * gas_remap(b, min(dm * c.shape.z * (1.0 - b), 0.99999), 1.0, 0.0, 1.0), 0.0, 1.0) * c.shape.w;
}

fn gas_tau(i: u32, p: vec3<f32>, dir: vec3<f32>, steps: u32, d0: f32, full: u32) -> f32 {
  var tau = 0.0;
  var t = 0.0;
  var len = d0;
  for (var k = 0u; k < steps; k = k + 1u) {
    let q = p + dir * (t + 0.5 * len);
    let b = gas_base(i, q);
    if (b > 0.0) {
      if (k < full) {
        tau += gas_full(i, q, b) * len;
      } else {
        tau += b * gas.clouds[i].shape.w * len;
      }
    }
    t += len;
    len *= 2.0;
  }
  return tau;
}

fn gas_sun_depth(i: u32, p: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  var tau = 0.0;
  var t = 0.0;
  var len = c.light.x;
  for (var k = 0u; k < 32u; k = k + 1u) {
    let q = p + c.sun.xyz * (t + 0.5 * len);
    if (q.y <= 0.0 || q.y >= c.extent.y) { break; }
    tau += gas_full(i, q, gas_base(i, q)) * len;
    t += len;
    len *= 1.17;
  }
  return tau;
}

fn gas_depths(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  return vec2<f32>(gas_sun_depth(i, p), gas_tau(i, p, vec3<f32>(0.0, 1.0, 0.0), 4u, c.light.y, 2u));
}

fn gas_grid(i: u32, uvw: vec3<f32>) -> vec4<f32> {
  switch (i) {
    case 0u: { return textureSampleLevel(gas_light0, gas_samp, uvw, 0.0); }
    case 1u: { return textureSampleLevel(gas_light1, gas_samp, uvw, 0.0); }
    case 2u: { return textureSampleLevel(gas_light2, gas_samp, uvw, 0.0); }
    default: { return textureSampleLevel(gas_light3, gas_samp, uvw, 0.0); }
  }
}

fn gas_shade(d: vec2<f32>) -> vec4<f32> {
  return vec4<f32>(d, exp(-d.x), exp(-(1.0 - GAS_ALBEDO * GAS_PEAK) * d.x));
}

fn gas_sun_tau(i: u32, p: vec3<f32>) -> vec4<f32> {
  let c = gas.clouds[i];
  if (c.light.w > 0.5) {
    let uvw = (p - c.grid_lo.xyz) / c.grid_size.xyz;
    let endless = c.extent.w > 0.5;
    if (endless || (all(uvw.xz >= vec2<f32>(0.0)) && all(uvw.xz <= vec2<f32>(1.0)))) {
      let edge = vec3<f32>(0.5) / vec3<f32>(c.grid_size.w, c.grid_lo.w, c.grid_size.w);
      let at = clamp(uvw, edge, vec3<f32>(1.0) - edge);
      return gas_grid(i, select(at, vec3<f32>(uvw.x, at.y, uvw.z), endless));
    }
  }
  return gas_shade(gas_depths(i, p));
}

fn gas_hg(c: f32, g: f32) -> f32 {
  let g2 = g * g;
  return (1.0 - g2) / (4.0 * GAS_PI * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

fn gas_draine(c: f32, g: f32, a: f32) -> f32 {
  let g2 = g * g;
  return ((1.0 - g2) * (1.0 + a * c * c)) / (4.0 * GAS_PI * (1.0 + a * (1.0 + 2.0 * g2) / 3.0) * pow(max(1.0 + g2 - 2.0 * g * c, 1e-6), 1.5));
}

fn gas_mie(c: f32, k: f32) -> f32 {
  let d = GAS_DROPLET;
  let g_hg = exp(-0.0990567 / (d - 1.67154)) * k;
  let g_d = exp(-2.20679 / (d + 3.91029) - 0.428934) * k;
  let alpha = exp(3.62489 - 8.29288 / (d + 5.52825));
  let w_d = exp(-0.599085 / (d - 0.641583) - 0.665888);
  return (1.0 - w_d) * gas_hg(c, g_hg) + w_d * gas_draine(c, g_d, alpha);
}

fn gas_sky(i: u32) -> vec3<f32> {
  let c = gas.clouds[i];
  if (gas_env.colour.w > 0.5) {
    return env_irradiance(gas_env_irr, gas_env_samp, gas_env, c.up.xyz) / GAS_PI * c.sky.w;
  }
  return c.sky.rgb;
}

fn gas_sh9(w: vec3<f32>) -> array<f32, 9> {
  return array<f32, 9>(0.282095, 0.488603 * w.y, 0.488603 * w.z, 0.488603 * w.x,
    1.092548 * w.x * w.y, 1.092548 * w.y * w.z, 0.315392 * (3.0 * w.z * w.z - 1.0), 1.092548 * w.x * w.z, 0.546274 * (w.x * w.x - w.y * w.y));
}

fn gas_rest(c: f32) -> f32 {
  let d = GAS_DROPLET;
  let g_d = exp(-2.20679 / (d + 3.91029) - 0.428934);
  let alpha = exp(3.62489 - 8.29288 / (d + 5.52825));
  return gas_draine(c, g_d, alpha);
}

fn gas_cache_plane(i: u32, uvw: vec3<f32>, j: f32) -> vec4<f32> {
  let planes = f32(textureDimensions(gas_cache).y) / gas.clouds[i].cache_lo.w;
  let y = (f32(i) * GAS_PLANES + j + uvw.y) / planes;
  return textureSampleLevel(gas_cache, gas_samp, vec3<f32>(uvw.x, y, uvw.z), 0.0);
}

fn gas_cached(i: u32, p: vec3<f32>, v: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  var uvw = (p - c.cache_lo.xyz) / c.cache_size.xyz;
  let ey = 0.5 / c.cache_lo.w;
  uvw.y = clamp(uvw.y, ey, 1.0 - ey);
  if (c.extent.w < 0.5) {
    let ex = 0.5 / c.cache_size.w;
    uvw.x = clamp(uvw.x, ex, 1.0 - ex);
    uvw.z = clamp(uvw.z, ex, 1.0 - ex);
  }
  let a0 = gas_cache_plane(i, uvw, 0.0);
  let a1 = gas_cache_plane(i, uvw, 1.0);
  let a2 = gas_cache_plane(i, uvw, 2.0);
  let a3 = gas_cache_plane(i, uvw, 3.0);
  let a4 = gas_cache_plane(i, uvw, 4.0);
  let y = gas_sh9(v);
  let sun = a0.x * y[0] + GAS_P1 * (a0.y * y[1] + a0.z * y[2] + a0.w * y[3])
    + GAS_P2 * (a1.x * y[4] + a1.y * y[5] + a1.z * y[6] + a1.w * y[7] + a2.x * y[8]);
  let sky = a2.y * y[0] + GAS_P1 * (a2.z * y[1] + a2.w * y[2] + a3.x * y[3])
    + GAS_P2 * (a3.y * y[4] + a3.z * y[5] + a3.w * y[6] + a4.x * y[7] + a4.y * y[8]);
  return max(vec2<f32>(sun, sky), vec2<f32>(0.0));
}

fn gas_marked(i: u32, kind: u32) -> bool {
  return ((u32(gas.shutter.z) >> (kind * 4u + i)) & 1u) == 1u;
}

fn gas_past(i: u32, count: u32, world: vec3<f32>) -> f32 {
  if (gas.shutter.w <= 0.0 || (u32(gas.shutter.z) & 15u) == 0u || !gas_marked(i, 1u)) { return 1.0; }
  var past = 1.0;
  for (var j = 0u; j < count; j = j + 1u) {
    if (j == i || !gas_marked(j, 0u)) { continue; }
    let c = gas.clouds[j];
    let a = gas_point(j, vec4<f32>(world, 1.0));
    let safe = select(c.sun.xyz, vec3<f32>(1e-6), abs(c.sun.xyz) < vec3<f32>(1e-6));
    let t0 = -a / safe;
    let t1 = (c.extent.xyz - a) / safe;
    let lo = min(t0, t1);
    let hi = max(t0, t1);
    var s = vec2<f32>(lo.y, hi.y);
    if (c.extent.w < 0.5) {
      s = vec2<f32>(max(s.x, max(lo.x, lo.z)), min(s.y, min(hi.x, hi.z)));
    }
    s.x = max(s.x, 0.0);
    if (s.y <= s.x) { continue; }
    let tau = gas_sun_tau(j, a + c.sun.xyz * s.x).x;
    let direct = exp(-(1.0 - GAS_ALBEDO * GAS_PEAK) * tau);
    past *= 1.0 - gas.shutter.w * (1.0 - direct) * (1.0 - 0.6 / (1.0 + 0.11 * tau));
  }
  return past;
}

fn gas_light(i: u32, p: vec3<f32>, v: vec3<f32>, cs: f32, sky_up: vec3<f32>, past: f32) -> vec3<f32> {
  let c = gas.clouds[i];
  if (c.cache_size.w < 0.5) { return gas_light_fitted(i, p, cs, sky_up, past); }
  let lit = gas_sun_tau(i, p);
  let tau = lit.x;
  let broad = 1.0 / (4.0 * GAS_PI);
  let s = c.sun.w;
  let single = lit.z;
  let first = (1.0 - min(s, 1.0)) * broad + min(s, 1.0) * gas_mie(cs, 1.0) + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  let x = GAS_ALBEDO * GAS_PEAK * tau;
  let n = x / max(1.0 - exp(-x), 1e-6);
  let sharp = GAS_PEAK * gas_hg(cs, pow(GAS_PEAK_G, n + 1.0)) + (1.0 - GAS_PEAK) * gas_rest(cs);
  let peak = (1.0 - min(s, 1.0)) * broad + min(s, 1.0) * sharp + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  let j = gas_cached(i, p, v);
  let sun = first * single + c.sun_col.w * (peak * max(lit.w - single, 0.0) + j.x);
  return (c.sun_col.rgb * (sun * past) + j.y * sky_up) * GAS_ALBEDO;
}

fn gas_light_fitted(i: u32, p: vec3<f32>, cs: f32, sky_up: vec3<f32>, past: f32) -> vec3<f32> {
  let c = gas.clouds[i];
  let taus = gas_sun_tau(i, p);
  let tau = taus.x;
  let broad = 1.0 / (4.0 * GAS_PI);
  let single = taus.z;
  let su = max(c.sun.y, 0.0);
  let sky_light = exp(-0.045 * taus.y);
  let scatter = 0.037362 * gas_mie(cs, 0.57) / (1.0 + 0.14 * tau)
    + 1.245741 * su * exp(-0.1 * tau) * gas_mie(cs, 0.85)
    + 0.364438 * exp(-0.21 * tau) * broad;
  let diffuse = 0.186987 * exp(-0.04 * tau) * gas_hg(cs, 0.35)
    + (0.195704 * su + 0.124088) * sky_light * broad
    + 0.281430 * exp(-0.3 * tau) * gas_mie(cs, 0.55);
  let s = c.sun.w;
  let first = (1.0 - min(s, 1.0)) * broad + min(s, 1.0) * gas_mie(cs, 1.0) + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  let sun = first * single + c.sun_col.w * ((1.0 - single) * scatter + diffuse);
  return (c.sun_col.rgb * (sun * past) + 0.555026 * sky_up) * GAS_ALBEDO;
}

fn gas_span(i: u32, o: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
  if (gas_marked(i, 2u)) { return vec2<f32>(1.0, 0.0); }
  let c = gas.clouds[i];
  let a = gas_point(i, vec4<f32>(o, 1.0));
  let b = gas_point(i, vec4<f32>(d, 0.0));
  let hi_box = vec3<f32>(c.extent.x, (mix(0.3, 1.0, c.shape.x) + 1e-3) * c.extent.y, c.extent.z);
  let safe = select(b, vec3<f32>(1e-12), abs(b) < vec3<f32>(1e-12));
  let t0 = -a / safe;
  let t1 = (hi_box - a) / safe;
  let lo = min(t0, t1);
  let hi = max(t0, t1);
  var s = vec2<f32>(lo.y, hi.y);
  if (c.extent.w < 0.5) {
    s = vec2<f32>(max(s.x, max(lo.x, lo.z)), min(s.y, min(hi.x, hi.z)));
  }
  return vec2<f32>(max(s.x, 0.0), min(s.y, c.light.z));
}

fn gas_room(i: u32, p: vec3<f32>, b: vec3<f32>, m: f32) -> vec3<f32> {
  let c = gas.clouds[i];
  let cell = floor((p.xz / c.scale.z + c.off_weather.xy) * 128.0);
  let pushed = select(select(select(3, 2, c.off_detail.w < 0.6001), 1, c.off_detail.w < 0.3001), 0, c.off_detail.w <= 0.0);
  let o = textureLoad(gas_room_map, vec2<i32>(cell - 128.0 * floor(cell / 128.0)) + vec2<i32>(0, 128 * pushed), 0);
  let lo = (cell / 128.0 - c.off_weather.xy) * c.scale.z;
  let hi = ((cell + 1.0) / 128.0 - c.off_weather.xy) * c.scale.z;
  let safe = select(b.xz, vec2<f32>(1e-12), abs(b.xz) < vec2<f32>(1e-12));
  let out = max((lo - p.xz) / safe, (hi - p.xz) / safe);
  let room = max(min(out.x, out.y), 0.0);
  let top = mix(0.3, mix(0.45, 1.0, o.g), c.shape.x) + 1e-3;
  let above = p.y >= top * c.extent.y && p.y + b.y * room >= top * c.extent.y;
  let cover = clamp(gas_remap(o.r + 1e-3, 1.0 - c.scale.w, 1.0, 0.0, 1.0), 0.0, 1.0);
  return vec3<f32>(m + room, select(cover, -1.0, o.r + 1e-3 <= 1.0 - c.scale.w || above), top);
}

fn gas_rise(h: f32, top: f32) -> f32 {
  return clamp(gas_remap(h, 0.0, 0.08, 0.0, 1.0), 0.0, 1.0) * clamp(gas_remap(h, top * 0.55, top, 1.0, 0.0), 0.0, 1.0);
}

fn gas_kept(i: u32, cover: f32, h: f32, top: f32) -> f32 {
  let up = max(clamp(h / top, 0.0, 1.0) - 0.2, 0.0) / 0.8;
  let need = min(gas.clouds[i].off_detail.w * 0.6 * up * up, 0.95);
  return clamp((cover - need) / (1.0 - need), 0.0, 1.0);
}

fn gas_bare(i: u32, p: vec3<f32>, r: vec3<f32>, m: f32, dir: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  let at = p / c.scale.x + c.off_shape.xyz;
  let cell = floor(at * 32.0);
  let s = textureLoad(gas_shape_room, vec3<i32>(cell - 32.0 * floor(cell / 32.0)), 0);
  let base = clamp(gas_remap(s.r + 1e-3, -(1.0 - (s.g - 1e-3)) * (c.shape.y / 0.6), 1.0, 0.0, 1.0), 0.0, 1.0);
  if (base * (gas_rise(h, r.z) + 1e-3) > 1.0 - gas_kept(i, r.y, h, r.z) - 1e-3) { return vec2<f32>(base, 0.0); }
  let b = gas_point(i, vec4<f32>(dir, 0.0));
  let lo = (cell / 32.0 - c.off_shape.xyz) * c.scale.x;
  let hi = ((cell + 1.0) / 32.0 - c.off_shape.xyz) * c.scale.x;
  let safe = select(b, vec3<f32>(1e-12), abs(b) < vec3<f32>(1e-12));
  let out = max((lo - p) / safe, (hi - p) / safe);
  let far = clamp(min(min(out.x, out.y), out.z), 0.0, max(r.x - m, 0.0));
  let h1 = (p.y + b.y * far) / c.extent.y;
  var most = max(gas_rise(min(h, h1), r.z), gas_rise(max(h, h1), r.z));
  if (max(h, h1) >= 0.08 && min(h, h1) <= 0.55 * r.z) { most = 1.0; }
  return vec2<f32>(-1.0, select(0.0, far, base * (most + 1e-3) <= 1.0 - gas_kept(i, r.y, min(h, h1), r.z) - 1e-3));
}

fn gas_steps(s0: f32) -> vec3<f32> {
  let flat = gas.steps.x / gas.steps.y;
  let k = select(ceil((flat - s0) / gas.steps.x), 0.0, s0 >= flat);
  return vec3<f32>(s0, k, s0 + k * gas.steps.x);
}

fn gas_at(n: f32, g: vec3<f32>) -> f32 {
  if (n <= g.y) { return g.x + n * gas.steps.x; }
  return g.z * exp2((n - g.y) * gas.steps.z);
}

fn gas_index(x: f32, g: vec3<f32>) -> f32 {
  if (x <= g.z) { return max(floor((x - g.x) / gas.steps.x), 0.0); }
  return g.y + floor(log2(x / g.z) / gas.steps.z);
}

fn gas_pixel(at: vec2<f32>) -> vec2<f32> {
  return gas.px.zw + at * gas.px.xy;
}

fn gas_seen(world: vec3<f32>, dir: vec3<f32>, m: f32, count: u32, spans: ptr<function, array<vec2<f32>, 4>>, rooms: ptr<function, array<vec3<f32>, 4>>, skip: ptr<function, array<f32, 4>>, views: ptr<function, array<vec3<f32>, 4>>, cosines: ptr<function, array<f32, 4>>, skies: ptr<function, array<vec3<f32>, 4>>) -> vec4<f32> {
  var sigma = 0.0;
  var light = vec3<f32>(0.0);
  for (var i = 0u; i < count; i = i + 1u) {
    if (m < (*spans)[i].x || m > (*spans)[i].y || m < (*skip)[i] || ((*rooms)[i].y < 0.0 && m < (*rooms)[i].x)) { continue; }
    let p = gas_point(i, vec4<f32>(world, 1.0));
    if (m >= (*rooms)[i].x) {
      (*rooms)[i] = gas_room(i, p, gas_point(i, vec4<f32>(dir, 0.0)), m);
      if ((*rooms)[i].y < 0.0) { continue; }
    }
    let bare = gas_bare(i, p, (*rooms)[i], m, dir);
    if (bare.x < 0.0) {
      (*skip)[i] = m + bare.y;
      continue;
    }
    let ch = gas_cover(i, p);
    if (ch.x <= 0.0 || bare.x * (ch.y + 1e-3) <= 1.0 - ch.x - 1e-3) { continue; }
    var e = gas_full(i, p, gas_shaped(i, p, ch));
    let fade = gas.clouds[i].up.w;
    if (fade > 0.0) {
      e *= 1.0 - smoothstep(0.5 * fade, fade, m);
    }
    if (e <= 0.0) { continue; }
    sigma += e;
    light += e * gas_light(i, p, (*views)[i], (*cosines)[i], (*skies)[i], gas_past(i, count, world));
  }
  return vec4<f32>(light, sigma);
}

fn gas_march(q: vec2<f32>, w_end: f32) -> GasSeen {
  var out = GasSeen(vec3<f32>(0.0), 1.0, 0.0);
  let eye = gas.views[gas_sample * 4u];
  let right = gas.views[gas_sample * 4u + 1u];
  let down = gas.views[gas_sample * 4u + 2u];
  let forward = gas.views[gas_sample * 4u + 3u];
  let count = min(u32(forward.w), 4u);
  let d = right.xyz * (q.x - right.w * 0.5) + down.xyz * (q.y - down.w * 0.5) + forward.xyz * eye.w;
  let dl = length(d);
  if (count == 0u || dl <= 0.0) { return out; }
  let dir = d / dl;
  let z = w_end * dl;
  var spans: array<vec2<f32>, 4>;
  var skies: array<vec3<f32>, 4>;
  var cosines: array<f32, 4>;
  var views: array<vec3<f32>, 4>;
  var rooms: array<vec3<f32>, 4>;
  var skip: array<f32, 4>;
  var used: array<bool, 4>;
  for (var i = 0u; i < count; i = i + 1u) {
    spans[i] = gas_span(i, eye.xyz, dir);
    skies[i] = gas_sky(i);
    views[i] = normalize(gas_point(i, vec4<f32>(dir, 0.0)));
    cosines[i] = dot(views[i], gas.clouds[i].sun.xyz);
    rooms[i] = vec3<f32>(-1.0, 0.0, 0.0);
    skip[i] = -1.0;
  }
  let cap = u32(gas.steps.w);
  var iters = 0u;
  var t = 0.0;
  loop {
    var a = 1e30;
    var k = 4u;
    for (var i = 0u; i < count; i = i + 1u) {
      if (!used[i] && spans[i].x < spans[i].y && spans[i].x < a) {
        a = spans[i].x;
        k = i;
      }
    }
    if (k == 4u || a >= z) { break; }
    used[k] = true;
    var b = spans[k].y;
    loop {
      var grew = false;
      for (var i = 0u; i < count; i = i + 1u) {
        if (!used[i] && spans[i].x < spans[i].y && spans[i].x <= b) {
          b = max(b, spans[i].y);
          used[i] = true;
          grew = true;
        }
      }
      if (!grew) { break; }
    }
    let g = gas_steps(max(a, t));
    var n = 0.0;
    loop {
      var s = gas_at(n, g);
      if (s >= b || s >= z || out.left < GAS_OPAQUE || iters >= cap) { break; }
      var next = 1e30;
      for (var i = 0u; i < count; i = i + 1u) {
        let start = max(max(spans[i].x, skip[i]), select(-1.0, rooms[i].x, rooms[i].y < 0.0));
        if (start <= spans[i].y && spans[i].y >= s) { next = min(next, start); }
      }
      next = min(next, min(b, z));
      var dt = min(min(b - s, gas_at(n + 1.0, g) - s), z - s);
      if (s + 0.5 * dt < next) {
        let was = n;
        n = max(n + 1.0, gas_index(next, g) - 2.0);
        loop {
          s = gas_at(n, g);
          dt = min(min(b - s, gas_at(n + 1.0, g) - s), z - s);
          if (s + 0.5 * dt >= next || s >= b || s >= z || n - was >= gas.steps.w) { break; }
          n += 1.0;
        }
        iters += u32(n - was);
        if (s >= b || s >= z || iters >= cap) { break; }
      }
      iters += 1u;
      var parts = 1u;
      var part = 0u;
      for (var turn = 0u; turn <= u32(GAS_PARTS); turn = turn + 1u) {
        let ds = dt / f32(parts);
        let m = s + (f32(part) + 0.5) * ds;
        let seen = gas_seen(eye.xyz + dir * m, dir, m, count, &spans, &rooms, &skip, &views, &cosines, &skies);
        if (parts == 1u && seen.w * dt > GAS_THICK) {
          parts = u32(clamp(ceil(seen.w * dt / GAS_THICK), 2.0, GAS_PARTS));
          for (var i = 0u; i < count; i = i + 1u) { skip[i] = min(skip[i], s); rooms[i] = vec3<f32>(-1.0, 0.0, 0.0); }
          continue;
        }
        if (seen.w > 0.0) {
          let st = exp(-seen.w * ds);
          out.light += out.left * (1.0 - st) * seen.rgb / seen.w;
          out.middle += out.left * (1.0 - st) * m / dl;
          out.left *= st;
        }
        part += 1u;
        if (part >= parts || out.left < GAS_OPAQUE) { break; }
      }
      n += 1.0;
    }
    t = b;
    if (out.left < GAS_OPAQUE || iters >= cap) { break; }
  }
  return out;
}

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
  form: vec4<f32>,
  lay: vec4<f32>,
  look: vec4<f32>,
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
const GAS_STRIDE: f32 = 4.0;
const GAS_CLOSE: u32 = 4u;
const GAS_NEAR: f32 = 0.1;
const GAS_LONGEST: f32 = 0.08;
const GAS_MAP: u32 = 1024u;
const GAS_AIR: vec3<u32> = vec3<u32>(256u, 64u, 256u);
const GAS_AIR_FAR: u32 = 8u;
const GAS_PUSH: f32 = 0.4;
const GAS_LEAN: f32 = 3.0;
const GAS_ROWS: f32 = 18.0;
const GAS_PUFFS: f32 = 8.0;
const GAS_SPREAD: f32 = 0.45;
const GAS_CURL: f32 = 0.28;
const GAS_CRUMB: f32 = 0.27;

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

fn gas_lay(i: u32, p: vec3<f32>) -> vec3<f32> {
  let c = gas.clouds[i];
  if (c.lay.w <= 0.0) { return p; }
  var q = p;
  if (c.extent.w < 0.5) {
    q = vec3<f32>(p.x * c.lay.x + p.z * c.lay.y, p.y, p.z * c.lay.x - p.x * c.lay.y);
  }
  return vec3<f32>((q.x + GAS_LEAN * c.form.w * q.y) * c.lay.z, q.y, q.z);
}

fn gas_curl(i: u32, l: vec3<f32>) -> vec3<f32> {
  let c = gas.clouds[i];
  if (c.form.w <= 0.0) { return vec3<f32>(0.0); }
  let u = 2.0 * GAS_PI * (l.xz / c.scale.z + c.off_weather.xy);
  let a = sin(3.0 * u.x + 2.0 * sin(2.0 * u.y));
  let b = sin(7.0 * u.x - 3.0 * u.y + 1.5 * sin(5.0 * u.y));
  return vec3<f32>(0.0, 0.0, c.form.w * GAS_CURL * c.scale.x * (0.7 * a + 0.3 * b));
}

fn gas_top(i: u32, w: vec2<f32>) -> f32 {
  let c = gas.clouds[i];
  let v = c.form.x;
  let tall = mix(w.y, smoothstep(0.3, 0.7, w.y), v);
  let whole = gas_wide(i);
  let deep = clamp((w.x - (1.0 - whole)) / max(whole, 1e-6), 0.0, 1.0);
  let dome = mix(1.0, 0.4 + 0.6 * smoothstep(0.0, 0.6, deep), v * (1.0 - c.form.y));
  return mix(0.3, mix(mix(0.45, 0.2, v), 1.0, tall) * dome, c.shape.x);
}

fn gas_wide(i: u32) -> f32 {
  let c = gas.clouds[i];
  return c.scale.w + GAS_SPREAD * c.form.y * (1.0 - c.scale.w);
}

fn gas_flare(i: u32, h: f32, top: f32) -> f32 {
  let c = gas.clouds[i];
  if (c.form.y <= 0.0) { return 0.0; }
  return c.form.y * smoothstep(0.5, 0.78, h / top) * smoothstep(0.55, 0.85, top);
}

fn gas_mapped(i: u32, at: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  if (c.off_weather.z < 0.5) { return 1.0; }
  var p = at;
  if (c.extent.w > 0.5) {
    p = vec3<f32>(at.x * c.lay.x - at.z * c.lay.y, at.y, at.z * c.lay.x + at.x * c.lay.y);
  }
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
  return c.scale.w * (1.0 - c.look.y * (1.0 - c.scale.w) * (1.0 - smoothstep(0.3, 0.7, v)));
}

fn gas_rippled(i: u32, l: vec3<f32>, w: vec2<f32>) -> f32 {
  let c = gas.clouds[i];
  if (c.look.z <= 0.0) { return 1.0; }
  let u = l.xz / c.scale.z + c.off_weather.xy;
  let cell = textureSampleLevel(gas_shape, gas_samp, vec3<f32>(u.x * GAS_PUFFS, 0.37, u.y * GAS_PUFFS), 0.0).g;
  let row = 0.5 + 0.5 * cos(2.0 * GAS_PI * (GAS_ROWS * u.x + 3.0 * w.y));
  return mix(1.0, smoothstep(0.32, 0.62, 0.78 * cell + 0.22 * row), c.look.z);
}

fn gas_cover(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  if (c.scale.w <= 0.0 || h <= 0.0 || h >= 1.0) { return vec2<f32>(0.0); }
  let round = c.off_detail.w;
  let l = gas_lay(i, p);
  var s = vec4<f32>(0.5);
  if (round > 0.0) {
    s = textureSampleLevel(gas_shape, gas_samp, l / (c.scale.x * 1.6) + c.off_shape.zxy, 0.0);
  }
  let curl = gas_curl(i, l);
  let push = vec3<f32>(GAS_PUSH * (s.g - 0.5), 0.0, 0.7 * GAS_PUSH * (s.b - 0.5)) * (2.0 * round * c.scale.x);
  let w = textureSampleLevel(gas_weather, gas_samp, (l.xz + push.xz + curl.xz) / c.scale.z + c.off_weather.xy, 0.0);
  let top = gas_top(i, w.rg);
  let hg = gas_rise(i, h, top);
  if (hg <= 0.0 || w.r <= 1.0 - gas_wide(i)) { return vec2<f32>(0.0); }
  let flare = gas_flare(i, h, top);
  let even = gas_varied(i, l);
  let most = even + flare * GAS_SPREAD * (1.0 - even);
  if (w.r <= 1.0 - most) { return vec2<f32>(0.0); }
  let boxed = c.extent.w < 0.5;
  let q = p + 2.0 * push;
  var need = 0.0;
  if (round > 0.0) {
    let rise = clamp(h / top, 0.0, 1.0);
    let up = max(rise - 0.2, 0.0) / 0.8;
    let low = 1.0 - smoothstep(0.0, 0.3, rise);
    need = min(round * (0.6 * up * up + 0.15 * low * (1.0 - c.form.x) + 0.3 * (1.0 - s.g) + 0.1 * (1.0 - s.b)), 0.95) * (1.0 - flare);
  }
  let cover = most * gas_mapped(i, q);
  if (cover <= 0.0) { return vec2<f32>(0.0); }
  var fade = 1.0;
  if (boxed) {
    let side = min(min(min(q.x, c.extent.x - q.x), min(q.z, c.extent.z - q.z)), min(min(p.x, c.extent.x - p.x), min(p.z, c.extent.z - p.z)));
    if (side <= 0.0) { return vec2<f32>(0.0); }
    fade = smoothstep(0.0, min(c.scale.x, 0.5 * min(c.extent.x, c.extent.z)), side);
  }
  let flat_cov = clamp(gas_remap(w.r, 1.0 - cover, 1.0, 0.0, 1.0), 0.0, 1.0) * fade * gas_rippled(i, l, w.rg);
  let kept = flat_cov * mix(1.0, smoothstep(0.0, 0.45, flat_cov), c.form.x);
  let cov = clamp((kept - need) / (1.0 - need), 0.0, 1.0);
  if (cov <= 0.0) { return vec2<f32>(0.0); }
  return vec2<f32>(cov, hg);
}

fn gas_margin(i: u32, p: vec3<f32>, ch: vec2<f32>) -> f32 {
  let c = gas.clouds[i];
  let l = gas_lay(i, p);
  let s = textureSampleLevel(gas_shape, gas_samp, (l + gas_curl(i, l)) / c.scale.x + c.off_shape.xyz, 0.0);
  let lf = s.g * 0.625 + s.b * 0.25 + s.a * 0.125;
  let base = clamp(gas_remap(s.r, -(1.0 - lf) * (c.shape.y / 0.6), 1.0, 0.0, 1.0), 0.0, 1.0);
  return gas_remap(base * ch.y, 1.0 - ch.x, 1.0, 0.0, 1.0);
}

fn gas_shaped(i: u32, p: vec3<f32>, ch: vec2<f32>) -> f32 {
  return clamp(gas_margin(i, p, ch), 0.0, 1.0) * ch.x;
}

fn gas_base(i: u32, p: vec3<f32>) -> f32 {
  let ch = gas_cover(i, p);
  if (ch.x <= 0.0) { return 0.0; }
  return gas_shaped(i, p, ch);
}

fn gas_full(i: u32, at: vec3<f32>, b: f32) -> f32 {
  return gas_eroded(i, at, b, 0.0);
}

fn gas_eroded(i: u32, at: vec3<f32>, b: f32, crisp: f32) -> f32 {
  if (b <= 0.0) { return 0.0; }
  let c = gas.clouds[i];
  let l = gas_lay(i, at);
  let p = l + gas_curl(i, l);
  let h = p.y / c.extent.y;
  let turned = vec3<f32>(dot(p, vec3<f32>(2.0, 3.0, 6.0)), dot(p, vec3<f32>(3.0, -6.0, 2.0)), dot(p, vec3<f32>(6.0, 2.0, -3.0))) / 7.0;
  let other = vec3<f32>(dot(p, vec3<f32>(1.0, 4.0, 8.0)), dot(p, vec3<f32>(4.0, 7.0, -4.0)), dot(p, vec3<f32>(8.0, -4.0, 1.0))) / 9.0;
  let d = textureSampleLevel(gas_detail, gas_samp, turned / c.scale.y + c.off_detail.xyz, 0.0);
  let fine = d.r * 0.625 + d.g * 0.25 + d.b * 0.125;
  let e = textureSampleLevel(gas_detail, gas_samp, other / (c.scale.y * 1.83) + c.off_detail.yzx, 0.0);
  let wide = e.r * 0.625 + e.g * 0.25 + e.b * 0.125;
  var df = clamp(0.5 + 1.39 * (0.6 * (fine - 0.5) + 0.4 * (wide - 0.5)), 0.0, 1.0);
  if (crisp > 0.0) {
    let f = textureSampleLevel(gas_detail, gas_samp, other / (c.scale.y * GAS_CRUMB) + c.off_detail.zxy, 0.0);
    df = clamp(df + crisp * smoothstep(0.02, 0.42, b) * (f.r * 0.625 + f.g * 0.25 + f.b * 0.125 - 0.5), 0.0, 1.0);
  }
  let thread = 1.0 - abs(2.0 * df - 1.0);
  let dm = mix(mix(df, 1.0 - df, clamp(h * 4.0, 0.0, 1.0)), 1.0 - thread, c.form.w);
  return mix(1.0, thread * thread * thread, c.form.w) * clamp(c.off_shape.w * gas_remap(b, min(dm * c.shape.z * (1.0 - b), 0.99999), 1.0, 0.0, 1.0), 0.0, 1.0) * c.shape.w;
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

fn gas_air_rows(across: u32) -> u32 {
  let texels = GAS_AIR.x * GAS_AIR.y * GAS_AIR.z / 4u;
  return (texels + across * across - 1u) / (across * across);
}

fn gas_room(i: u32, at: vec3<f32>, way: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  let p = gas_lay(i, at);
  let b = gas_lay(i, way);
  let cell = floor((p.xz / c.scale.z + c.off_weather.xy) * 128.0);
  let pushed = select(select(select(3, 2, c.off_detail.w < 0.6001), 1, c.off_detail.w < 0.3001), select(0, 3, c.form.w > 0.0), c.off_detail.w <= 0.0);
  let o = textureLoad(gas_room_map, vec2<i32>(cell - 128.0 * floor(cell / 128.0)) + vec2<i32>(0, 128 * pushed), 0);
  let lo = (cell / 128.0 - c.off_weather.xy) * c.scale.z;
  let hi = ((cell + 1.0) / 128.0 - c.off_weather.xy) * c.scale.z;
  let safe = select(b.xz, vec2<f32>(1e-12), abs(b.xz) < vec2<f32>(1e-12));
  let out = max((lo - p.xz) / safe, (hi - p.xz) / safe);
  let room = max(min(out.x, out.y), 0.0);
  let top = gas_top(i, o.rg + 1e-3) + 1e-3;
  let wide = gas_wide(i);
  let above = p.y >= top * c.extent.y && p.y + b.y * room >= top * c.extent.y;
  return select(0.0, room, o.r + 1e-3 <= 1.0 - wide || above);
}

fn gas_free(i: u32, p: vec3<f32>, way: vec3<f32>) -> f32 {
  let c = gas.clouds[i];
  if (c.light.w < 0.5) { return 0.0; }
  let n = vec3<f32>(GAS_AIR);
  let at = (p - c.grid_lo.xyz) / c.grid_size.xyz * n;
  let cell = floor(at);
  let b = select(cell, cell - n * floor(cell / n), vec3<bool>(c.extent.w > 0.5, false, c.extent.w > 0.5));
  if (any(b < vec3<f32>(0.0)) || any(b >= n)) { return 0.0; }
  let k = u32(b.x) + GAS_AIR.x * (u32(b.y) + GAS_AIR.y * u32(b.z));
  let across = u32(c.grid_size.w);
  let t = k >> 2u;
  let texel = vec3<i32>(vec3<u32>(t % across, u32(c.grid_lo.w) + t / (across * across), (t / across) % across));
  var held = vec4<f32>(0.0);
  switch (i) {
    case 0u: { held = textureLoad(gas_light0, texel, 0); }
    case 1u: { held = textureLoad(gas_light1, texel, 0); }
    case 2u: { held = textureLoad(gas_light2, texel, 0); }
    default: { held = textureLoad(gas_light3, texel, 0); }
  }
  let clear = dot(held, select(vec4<f32>(0.0), vec4<f32>(1.0), vec4<u32>(0u, 1u, 2u, 3u) == vec4<u32>(k & 3u))) - 1.0;
  if (clear < -2.5) { return gas_room(i, p, way); }
  if (clear < 0.0) { return 0.0; }
  let go = way / c.grid_size.xyz * n;
  let safe = select(go, vec3<f32>(1e-12), abs(go) < vec3<f32>(1e-12));
  let out = max((cell - clear - at) / safe, (cell + clear + 1.0 - at) / safe);
  return max(min(min(out.x, out.y), out.z), 0.0);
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
      let y = at.y * c.grid_lo.w / (c.grid_lo.w + f32(gas_air_rows(u32(c.grid_size.w))));
      return gas_grid(i, vec3<f32>(select(at.x, uvw.x, endless), y, select(at.z, uvw.z, endless)));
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

fn gas_deep(i: u32, tau: vec2<f32>, b: f32) -> vec2<f32> {
  let k = gas.clouds[i].look.x;
  if (k <= 0.0) { return vec2<f32>(1.0); }
  let nook = 0.25 + 1.0 * pow(1.0 - clamp(b, 0.0, 1.0), 2.0);
  return mix(vec2<f32>(1.0), nook * vec2<f32>(0.25 + 0.55 * exp(-0.05 * tau.x) + 1.1 * exp(-0.35 * tau.x), 0.5 + 0.5 * exp(-0.05 * tau.y)), k);
}

fn gas_sunlit(i: u32, sun: f32, deep: f32) -> vec3<f32> {
  let c = gas.clouds[i];
  let lit = c.sun_col.rgb * sun;
  if (c.look.x <= 0.0) { return lit; }
  let bold = lit * deep;
  let most = max(bold.r, max(bold.g, bold.b));
  let over = max(most - 0.6, 0.0);
  let eased = min(most, 0.6) + over / (1.0 + 1.7 * over);
  return bold * mix(1.0, eased / max(most, 1e-6), min(2.0 * c.look.x, 1.0));
}

fn gas_phase(i: u32, cs: f32) -> vec2<f32> {
  let s = gas.clouds[i].sun.w;
  let first = (1.0 - min(s, 1.0)) / (4.0 * GAS_PI) + min(s, 1.0) * gas_mie(cs, 1.0) + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  return vec2<f32>(first, gas_rest(cs));
}

fn gas_light(i: u32, p: vec3<f32>, v: vec3<f32>, phase: vec3<f32>, sky_up: vec3<f32>, past: f32, b: f32) -> vec3<f32> {
  let c = gas.clouds[i];
  let cs = phase.x;
  if (c.cache_size.w < 0.5) { return gas_light_fitted(i, p, cs, sky_up, past, b); }
  let lit = gas_sun_tau(i, p);
  let tau = lit.x;
  let broad = 1.0 / (4.0 * GAS_PI);
  let s = c.sun.w;
  let single = lit.z;
  let first = phase.y;
  let x = GAS_ALBEDO * GAS_PEAK * tau;
  let n = x / max(1.0 - exp(-x), 1e-6);
  let sharp = GAS_PEAK * gas_hg(cs, pow(GAS_PEAK_G, n + 1.0)) + (1.0 - GAS_PEAK) * phase.z;
  let peak = (1.0 - min(s, 1.0)) * broad + min(s, 1.0) * sharp + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  let j = gas_cached(i, p, v);
  let sun = first * single + c.sun_col.w * (peak * max(lit.w - single, 0.0) + j.x);
  let deep = gas_deep(i, lit.xy, b);
  return (gas_sunlit(i, sun, deep.x) * past + j.y * sky_up * deep.y) * GAS_ALBEDO;
}

fn gas_light_fitted(i: u32, p: vec3<f32>, cs: f32, sky_up: vec3<f32>, past: f32, b: f32) -> vec3<f32> {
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
  let deep = gas_deep(i, taus.xy, b);
  return (gas_sunlit(i, sun, deep.x) * past + (0.311 * exp(-0.1 * taus.y) + 0.975 * exp(-0.4 * taus.y)) * sky_up * deep.y) * GAS_ALBEDO;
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

fn gas_knees(i: u32, top: f32) -> vec2<f32> {
  let c = gas.clouds[i];
  return vec2<f32>(mix(0.08, 0.35, c.form.z), top * mix(0.55, 0.88, c.form.y));
}

fn gas_rise(i: u32, h: f32, top: f32) -> f32 {
  let k = gas_knees(i, top);
  return clamp(h / k.x, 0.0, 1.0) * clamp(gas_remap(h, k.y, top, 1.0, 0.0), 0.0, 1.0);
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

fn gas_crisp(i: u32, m: f32) -> f32 {
  let c = gas.clouds[i];
  return c.look.w * (1.0 - smoothstep(10.0, 40.0, m / c.scale.y));
}

fn gas_relief(i: u32, p: vec3<f32>, crisp: f32) -> f32 {
  let c = gas.clouds[i];
  let reach = 0.07 * c.scale.y;
  let q = p + c.sun.xyz * reach;
  let tau = 2.5 * reach * gas_eroded(i, q, gas_base(i, q), crisp);
  return mix(1.0, 0.3 + 1.05 * exp(-0.2 * tau), crisp);
}

struct GasRay {
  near: vec4<f32>,
  far: vec4<f32>,
  skip: vec4<f32>,
  view: array<vec4<f32>, 3>,
  sky: array<vec4<f32>, 3>,
  lit: array<vec4<f32>, 3>,
};

fn gas_pick(v: vec4<f32>, i: u32) -> f32 {
  if (i < 2u) { return select(v.x, v.y, i == 1u); }
  return select(v.z, v.w, i == 3u);
}

fn gas_put(v: vec4<f32>, i: u32, x: f32) -> vec4<f32> {
  return select(v, vec4<f32>(x), vec4<u32>(0u, 1u, 2u, 3u) == vec4<u32>(i));
}

fn gas_seen(world: vec3<f32>, dir: vec3<f32>, m: f32, count: u32, ray: ptr<function, GasRay>) -> vec4<f32> {
  var sigma = 0.0;
  var near = false;
  var light = vec3<f32>(0.0);
  for (var i = 0u; i < count; i = i + 1u) {
    if (m < max(gas_pick((*ray).near, i), gas_pick((*ray).skip, i)) || m > gas_pick((*ray).far, i)) { continue; }
    let p = gas_point(i, vec4<f32>(world, 1.0));
    let way = gas_point(i, vec4<f32>(dir, 0.0));
    let free = gas_free(i, p, way);
    if (free > 0.0) {
      (*ray).skip = gas_put((*ray).skip, i, m + free);
      continue;
    }
    let ch = gas_cover(i, p);
    if (ch.x <= 0.0 || ch.y <= 1.0 - (1.0 + GAS_NEAR) * ch.x) { continue; }
    let margin = gas_margin(i, p, ch);
    near = near || margin > -GAS_NEAR;
    let b = clamp(margin, 0.0, 1.0) * ch.x;
    if (b <= 0.0) { continue; }
    let crisp = gas_crisp(i, m);
    var e = gas_eroded(i, p, b, crisp);
    let fade = gas.clouds[i].up.w;
    if (fade > 0.0) {
      e *= 1.0 - smoothstep(0.5 * fade, fade, m);
    }
    if (e <= 0.0) { continue; }
    sigma += e;
    var past = gas_past(i, count, world);
    if (crisp > 0.0) { past *= gas_relief(i, p, crisp); }
    let view = vec3<f32>(gas_pick((*ray).view[0], i), gas_pick((*ray).view[1], i), gas_pick((*ray).view[2], i));
    let sky = vec3<f32>(gas_pick((*ray).sky[0], i), gas_pick((*ray).sky[1], i), gas_pick((*ray).sky[2], i));
    let lit = vec3<f32>(gas_pick((*ray).lit[0], i), gas_pick((*ray).lit[1], i), gas_pick((*ray).lit[2], i));
    light += e * gas_light(i, p, view, lit, sky, past, b);
  }
  return vec4<f32>(light, select(sigma, -1.0, near && sigma <= 0.0));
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
  var ray: GasRay;
  ray.near = vec4<f32>(1e30);
  ray.far = vec4<f32>(-1e30);
  ray.skip = vec4<f32>(-1.0);
  var longest = 1e30;
  for (var i = 0u; i < count; i = i + 1u) {
    let span = gas_span(i, eye.xyz, dir);
    if (span.x >= span.y) { continue; }
    ray.near = gas_put(ray.near, i, span.x);
    ray.far = gas_put(ray.far, i, span.y);
    let sky = gas_sky(i);
    let view = normalize(gas_point(i, vec4<f32>(dir, 0.0)));
    let cs = dot(view, gas.clouds[i].sun.xyz);
    let lit = vec3<f32>(cs, gas_phase(i, cs));
    ray.view[0] = gas_put(ray.view[0], i, view.x);
    ray.view[1] = gas_put(ray.view[1], i, view.y);
    ray.view[2] = gas_put(ray.view[2], i, view.z);
    ray.sky[0] = gas_put(ray.sky[0], i, sky.x);
    ray.sky[1] = gas_put(ray.sky[1], i, sky.y);
    ray.sky[2] = gas_put(ray.sky[2], i, sky.z);
    ray.lit[0] = gas_put(ray.lit[0], i, lit.x);
    ray.lit[1] = gas_put(ray.lit[1], i, lit.y);
    ray.lit[2] = gas_put(ray.lit[2], i, lit.z);
  }
  for (var i = 0u; i < count; i = i + 1u) { longest = min(longest, select(0.0, GAS_LONGEST * gas.clouds[i].extent.y, gas.clouds[i].form.x > 0.0)); }
  let cap = u32(gas.steps.w);
  var close = 0u;
  var iters = 0u;
  var t = -1.0;
  loop {
    let ahead = select(ray.near, vec4<f32>(1e30), ray.near < vec4<f32>(t));
    let a = min(min(ahead.x, ahead.y), min(ahead.z, ahead.w));
    if (a >= z || a >= 1e30) { break; }
    var b = a;
    for (var i = 0u; i < 4u; i = i + 1u) {
      let joined = select(vec4<f32>(b), ray.far, ahead <= vec4<f32>(b));
      b = max(b, max(max(joined.x, joined.y), max(joined.z, joined.w)));
    }
    let g = gas_steps(max(a, t));
    var n = 0.0;
    var began = 0.0;
    loop {
      var s = gas_at(n, g);
      if (s >= b || s >= z || out.left < GAS_OPAQUE || iters >= cap) { break; }
      let start = max(ray.near, ray.skip);
      let open = select(vec4<f32>(1e30), start, (start <= ray.far) & (ray.far >= vec4<f32>(s)));
      let next = min(min(min(open.x, open.y), min(open.z, open.w)), min(b, z));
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
        began = n;
        iters += u32(n - was);
        if (s >= b || s >= z || iters >= cap) { break; }
      }
      iters += 1u;
      let stride = select(1.0, GAS_STRIDE, close == 0u && GAS_STRIDE * (gas_at(n + 1.0, g) - s) < longest);
      dt = min(min(b - s, gas_at(n + stride, g) - s), z - s);
      var again = false;
      var parts = 1u;
      var part = 0u;
      for (var turn = 0u; turn <= u32(GAS_PARTS); turn = turn + 1u) {
        let ds = dt / f32(parts);
        let m = s + (f32(part) + 0.5) * ds;
        let seen = gas_seen(eye.xyz + dir * m, dir, m, count, &ray);
        if (stride > 1.0 && seen.w != 0.0) {
          close = GAS_CLOSE;
          n = max(n - 0.5 * GAS_STRIDE, began);
          ray.skip = min(ray.skip, vec4<f32>(gas_at(n, g)));
          again = true;
          break;
        }
        if (parts == 1u && seen.w * dt > GAS_THICK) {
          parts = u32(clamp(ceil(seen.w * dt / GAS_THICK), 2.0, GAS_PARTS));
          ray.skip = min(ray.skip, vec4<f32>(s));
          continue;
        }
        if (seen.w > 0.0) {
          close = GAS_CLOSE + 1u;
          let st = exp(-seen.w * ds);
          out.light += out.left * (1.0 - st) * seen.rgb / seen.w;
          out.middle += out.left * (1.0 - st) * m / dl;
          out.left *= st;
        } else if (seen.w < 0.0) {
          close = max(close, 2u);
        }
        part += 1u;
        if (part >= parts || out.left < GAS_OPAQUE) { break; }
      }
      if (again) { continue; }
      close = max(close, 1u) - 1u;
      n += stride;
    }
    t = b;
    if (out.left < GAS_OPAQUE || iters >= cap) { break; }
  }
  return out;
}

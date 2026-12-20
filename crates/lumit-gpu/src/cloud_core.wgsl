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
};

struct Gas {
  eye: vec4<f32>,
  right: vec4<f32>,
  down: vec4<f32>,
  forward: vec4<f32>,
  px: vec4<f32>,
  steps: vec4<f32>,
  clouds: array<GasCloud, 4>,
};

struct GasSeen {
  light: vec3<f32>,
  left: f32,
};

const GAS_PI: f32 = 3.14159265;
const GAS_OPAQUE: f32 = 0.003;
const GAS_DROPLET: f32 = 10.0;

fn gas_remap(x: f32, l0: f32, h0: f32, l1: f32, h1: f32) -> f32 {
  return l1 + (x - l0) * (h1 - l1) / (h0 - l0);
}

fn gas_point(i: u32, q: vec4<f32>) -> vec3<f32> {
  let m = gas.clouds[i].to_deck;
  return vec3<f32>(dot(m[0], q), dot(m[1], q), dot(m[2], q));
}

fn gas_cover(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  if (c.scale.w <= 0.0 || h <= 0.0 || h >= 1.0) { return vec2<f32>(0.0); }
  var fade = 1.0;
  if (c.extent.w < 0.5) {
    let side = min(min(p.x, c.extent.x - p.x), min(p.z, c.extent.z - p.z));
    if (side <= 0.0) { return vec2<f32>(0.0); }
    fade = smoothstep(0.0, min(c.scale.x, 0.5 * min(c.extent.x, c.extent.z)), side);
  }
  let w = textureSampleLevel(gas_weather, gas_samp, p.xz / c.scale.z + c.off_weather.xy, 0.0);
  let cov = clamp(gas_remap(w.r, 1.0 - c.scale.w, 1.0, 0.0, 1.0), 0.0, 1.0) * fade;
  if (cov <= 0.0) { return vec2<f32>(0.0); }
  let top = mix(0.3, mix(0.45, 1.0, w.g), c.shape.x);
  let hg = clamp(gas_remap(h, 0.0, 0.08, 0.0, 1.0), 0.0, 1.0) * clamp(gas_remap(h, top * 0.55, top, 1.0, 0.0), 0.0, 1.0);
  if (hg <= 0.0) { return vec2<f32>(0.0); }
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
  let d = textureSampleLevel(gas_detail, gas_samp, p / c.scale.y + c.off_detail.xyz, 0.0);
  let df = d.r * 0.625 + d.g * 0.25 + d.b * 0.125;
  let dm = mix(df, 1.0 - df, clamp(h * 4.0, 0.0, 1.0));
  return clamp(gas_remap(b, min(dm * c.shape.z, 0.99999), 1.0, 0.0, 1.0), 0.0, 1.0) * c.shape.w;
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

fn gas_depths(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  return vec2<f32>(gas_tau(i, p, c.sun.xyz, 8u, c.light.x, 3u), gas_tau(i, p, vec3<f32>(0.0, 1.0, 0.0), 4u, c.light.y, 2u));
}

fn gas_grid(i: u32, uvw: vec3<f32>) -> vec4<f32> {
  switch (i) {
    case 0u: { return textureSampleLevel(gas_light0, gas_samp, uvw, 0.0); }
    case 1u: { return textureSampleLevel(gas_light1, gas_samp, uvw, 0.0); }
    case 2u: { return textureSampleLevel(gas_light2, gas_samp, uvw, 0.0); }
    default: { return textureSampleLevel(gas_light3, gas_samp, uvw, 0.0); }
  }
}

fn gas_sun_tau(i: u32, p: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  if (c.light.w > 0.5) {
    let uvw = (p - c.grid_lo.xyz) / c.grid_size.xyz;
    if (all(uvw.xz >= vec2<f32>(0.0)) && all(uvw.xz <= vec2<f32>(1.0))) {
      let edge = vec3<f32>(0.5) / vec3<f32>(c.grid_size.w, c.grid_lo.w, c.grid_size.w);
      return gas_grid(i, clamp(uvw, edge, vec3<f32>(1.0) - edge)).xy;
    }
  }
  return gas_depths(i, p);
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

fn gas_light(i: u32, p: vec3<f32>, cs: f32, sky_up: vec3<f32>) -> vec3<f32> {
  let c = gas.clouds[i];
  let taus = gas_sun_tau(i, p);
  let tau = taus.x;
  let broad = 1.0 / (4.0 * GAS_PI);
  let single = exp(-tau);
  let scatter = 0.205622 * gas_mie(cs, 0.57) / (1.0 + 0.14 * tau)
    + 0.581318 * exp(-0.1 * tau) * gas_mie(cs, 0.85)
    + 0.145409 * exp(-0.21 * tau) * broad;
  let diffuse = 0.586276 * exp(-0.04 * tau) * gas_hg(cs, 0.35)
    + 0.294630 * exp(-0.045 * taus.y) * broad * max(c.sun.y, 0.0)
    + 0.086603 * exp(-0.3 * tau) * gas_mie(cs, 0.55);
  let s = c.sun.w;
  let first = (1.0 - min(s, 1.0)) * broad + min(s, 1.0) * gas_mie(cs, 1.0) + max(s - 1.0, 0.0) * gas_hg(cs, 0.9);
  let sun = first * single + c.sun_col.w * ((1.0 - single) * scatter + diffuse);
  return (c.sun_col.rgb * sun + 0.516478 * sky_up) * 0.99;
}

fn gas_span(i: u32, o: vec3<f32>, d: vec3<f32>) -> vec2<f32> {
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
  let o = textureLoad(gas_room_map, vec2<i32>(cell - 128.0 * floor(cell / 128.0)), 0);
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

fn gas_bare(i: u32, p: vec3<f32>, r: vec3<f32>, m: f32, dir: vec3<f32>) -> vec2<f32> {
  let c = gas.clouds[i];
  let h = p.y / c.extent.y;
  let at = p / c.scale.x + c.off_shape.xyz;
  let cell = floor(at * 32.0);
  let s = textureLoad(gas_shape_room, vec3<i32>(cell - 32.0 * floor(cell / 32.0)), 0);
  let base = clamp(gas_remap(s.r + 1e-3, -(1.0 - (s.g - 1e-3)) * (c.shape.y / 0.6), 1.0, 0.0, 1.0), 0.0, 1.0);
  let room = 1.0 - r.y - 1e-3;
  if (base * (gas_rise(h, r.z) + 1e-3) > room) { return vec2<f32>(base, 0.0); }
  let b = gas_point(i, vec4<f32>(dir, 0.0));
  let lo = (cell / 32.0 - c.off_shape.xyz) * c.scale.x;
  let hi = ((cell + 1.0) / 32.0 - c.off_shape.xyz) * c.scale.x;
  let safe = select(b, vec3<f32>(1e-12), abs(b) < vec3<f32>(1e-12));
  let out = max((lo - p) / safe, (hi - p) / safe);
  let far = clamp(min(min(out.x, out.y), out.z), 0.0, max(r.x - m, 0.0));
  let h1 = (p.y + b.y * far) / c.extent.y;
  var most = max(gas_rise(min(h, h1), r.z), gas_rise(max(h, h1), r.z));
  if (max(h, h1) >= 0.08 && min(h, h1) <= 0.55 * r.z) { most = 1.0; }
  return vec2<f32>(-1.0, select(0.0, far, base * (most + 1e-3) <= room));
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

fn gas_march(q: vec2<f32>, w_end: f32) -> GasSeen {
  var out = GasSeen(vec3<f32>(0.0), 1.0);
  let count = min(u32(gas.forward.w), 4u);
  let d = gas.right.xyz * (q.x - gas.right.w * 0.5) + gas.down.xyz * (q.y - gas.down.w * 0.5) + gas.forward.xyz * gas.eye.w;
  let dl = length(d);
  if (count == 0u || dl <= 0.0) { return out; }
  let dir = d / dl;
  let z = w_end * dl;
  var spans: array<vec2<f32>, 4>;
  var skies: array<vec3<f32>, 4>;
  var cosines: array<f32, 4>;
  var rooms: array<vec3<f32>, 4>;
  var skip: array<f32, 4>;
  var used: array<bool, 4>;
  for (var i = 0u; i < count; i = i + 1u) {
    spans[i] = gas_span(i, gas.eye.xyz, dir);
    skies[i] = gas_sky(i);
    cosines[i] = dot(gas_point(i, vec4<f32>(dir, 0.0)), gas.clouds[i].sun.xyz);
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
          if (s + 0.5 * dt >= next || s >= b || s >= z) { break; }
          n += 1.0;
        }
        iters += u32(n - was);
        if (s >= b || s >= z || iters >= cap) { break; }
      }
      iters += 1u;
      let m = s + 0.5 * dt;
      let world = vec4<f32>(gas.eye.xyz + dir * m, 1.0);
      var sigma = 0.0;
      var light = vec3<f32>(0.0);
      for (var i = 0u; i < count; i = i + 1u) {
        if (m < spans[i].x || m > spans[i].y || m < skip[i] || (rooms[i].y < 0.0 && m < rooms[i].x)) { continue; }
        let p = gas_point(i, world);
        if (m >= rooms[i].x) {
          rooms[i] = gas_room(i, p, gas_point(i, vec4<f32>(dir, 0.0)), m);
          if (rooms[i].y < 0.0) { continue; }
        }
        let bare = gas_bare(i, p, rooms[i], m, dir);
        if (bare.x < 0.0) {
          skip[i] = m + bare.y;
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
        light += e * gas_light(i, p, cosines[i], skies[i]);
      }
      if (sigma > 0.0) {
        let st = exp(-sigma * dt);
        out.light += out.left * (1.0 - st) * light / sigma;
        out.left *= st;
      }
      n += 1.0;
    }
    t = b;
    if (out.left < GAS_OPAQUE || iters >= cap) { break; }
  }
  return out;
}

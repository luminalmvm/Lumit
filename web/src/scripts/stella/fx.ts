// The effects the Stella project uses, each a port of the engine's own kernel
// (crates/lumit-gpu/src/fx_*.wgsl and the siceliot extension shaders). Every
// length is in raster pixels: the caller scales comp pixels to the picture it
// is drawing. Pictures are premultiplied, linear light, row 0 at the top.

import { GL, Tex } from "./gl";
import { NOISE } from "./noise";

const XY = `ivec2 xy = ivec2(gl_FragCoord.xy); vec2 pos = gl_FragCoord.xy;`;

// ---- Generators ----

const FRACTAL = `${NOISE}
uniform vec4 cso; uniform vec4 isz; uniform float bright, gain, lac; uniform uint seed; uniform int octaves; uniform int flags;
void main() { ${XY}
  float px = pos.x - cso.z, py = pos.y - cso.w;
  float qx = px * cso.x + py * cso.y;
  float qy = py * cso.x - px * cso.y;
  float n = nc_fractal(seed, octaves, gain, lac, (flags & 1) != 0, (flags & 2) != 0, qx * isz.x, qy * isz.y, isz.z);
  float v = clamp((n * 0.5 + 0.5 - 0.5) * isz.w + 0.5 + bright, 0.0, 1.0);
  if ((flags & 4) != 0) v = 1.0 - v;
  o = vec4(v, v, v, 1.0);
}`;

export interface Fractal {
  perlin?: boolean;
  turbulent?: boolean;
  invert?: boolean;
  contrast: number;
  brightness: number;
  rotation?: number;
  sx: number;
  sy: number;
  ox: number;
  oy: number;
  complexity: number;
  subInfluence: number;
  subScaling: number;
  evolution: number;
  seed: number;
}

// Fractal noise (fractal_noise.rs packed()): sizes and offset in raster px.
export function fractal(G: GL, w: number, h: number, f: Fractal): Tex {
  const rad = ((f.rotation ?? 0) * Math.PI) / 180;
  const flags = (f.perlin ?? true ? 1 : 0) | (f.turbulent ?? true ? 2 : 0) | (f.invert ? 4 : 0);
  return G.pass(FRACTAL, w, h, {
    cso: [Math.cos(rad), Math.sin(rad), f.ox, f.oy],
    isz: [1 / Math.max(f.sx, 1e-3), 1 / Math.max(f.sy, 1e-3), f.evolution / 360, Math.max(f.contrast, 0) / 100],
    bright: f.brightness / 100,
    gain: Math.min(Math.max(f.subInfluence / 100, 0), 1),
    lac: 100 / Math.min(Math.max(f.subScaling, 5), 100),
    seed: f.seed,
    octaves: Math.min(Math.max(f.complexity, 1), 10),
    flags,
  });
}

// ---- Distortions ----

const TURB = `${NOISE}
uniform sampler2D src; uniform vec4 oa; uniform vec4 pa; uniform float isz, z; uniform uint sx, sy; uniform int octaves;
void main() { ${XY}
  ivec2 n = size_of(src);
  float qx = (pos.x - oa.x) * isz, qy = (pos.y - oa.y) * isz;
  float nx = nc_fractal(sx, octaves, 0.5, 2.0, true, true, qx, qy, z);
  float ny = nc_fractal(sy, octaves, 0.5, 2.0, true, true, qx, qy, z);
  float fw = float(n.x), fh = float(n.y);
  float rx = clamp(min(pos.x - 0.5, fw - 0.5 - pos.x) * pa.w, 0.0, 1.0);
  float ry = clamp(min(pos.y - 0.5, fh - 0.5 - pos.y) * pa.w, 0.0, 1.0);
  float s = pa.z * (1.0 + pa.x * (rx - 1.0)) * (1.0 + pa.y * (ry - 1.0));
  o = bilinear(src, vec2(pos.x + nx * oa.z * s, pos.y + ny * oa.w * s));
}`;

export function turbulentDisplace(G: GL, src: Tex, p: { amount: number; size: number; complexity: number; ox: number; oy: number; evolution: number; pinning: number; seed: number }): Tex {
  const pin = [[0, 0], [1, 1], [1, 0], [0, 1]][p.pinning] ?? [0, 0];
  return G.pass(TURB, src.w, src.h, {
    src,
    oa: [p.ox, p.oy, 1, 1],
    pa: [pin[0], pin[1], p.amount, 1 / Math.max(Math.abs(p.amount), 1e-3)],
    isz: 1 / Math.max(p.size, 1e-3),
    z: p.evolution / 360,
    sx: p.seed,
    sy: (p.seed ^ 0x5bf03635) >>> 0,
    octaves: Math.min(Math.max(p.complexity, 1), 10),
  });
}

const POLAR = `uniform sampler2D src;
void main() { ${XY}
  ivec2 n = size_of(src);
  float fw = float(n.x), fh = float(n.y);
  float cx = fw * 0.5, cy = fh * 0.5;
  float radius = 0.5 * sqrt(fw * fw + fh * fh);
  float dx = pos.x - cx, dy = pos.y - cy;
  float turns = atan(dx, -dy) / 6.2831855;
  vec2 q = vec2((turns - floor(turns)) * fw, sqrt(dx * dx + dy * dy) / radius * fh);
  o = bilinear_clear(src, q);
}`;

// Polar coordinates, rectangular to polar, Interpolation 100.
export function polar(G: GL, src: Tex): Tex {
  return G.pass(POLAR, src.w, src.h, { src });
}

const WAVE = `uniform sampler2D src; uniform vec4 dp; uniform vec4 pin; uniform float height, iw, turns, ipb; uniform int shape;
uint sm32(uint x) { x += 0x9e3779b9u; x ^= x >> 16u; x *= 0x21f0aaadu; x ^= x >> 15u; x *= 0x735a2d97u; x ^= x >> 15u; return x; }
float knot(int k) { return float(sm32(uint(k)) >> 8u) / 8388608.0 - 1.0; }
float wshape(float t) {
  float f = t - floor(t);
  if (shape == 1) return f < 0.5 ? 1.0 : -1.0;
  if (shape == 2) { float q = t + 0.25; return 1.0 - 4.0 * abs((q - floor(q)) - 0.5); }
  if (shape == 3) return 2.0 * f - 1.0;
  if (shape == 7 || shape == 8) {
    float s = 2.0 * t; float k = floor(s); float g = s - k;
    if (shape == 8) g = g * g * (3.0 - 2.0 * g);
    float a = knot(int(k)); return a + (knot(int(k) + 1) - a) * g;
  }
  return sin(6.2831855 * t);
}
float ramp(float d) { return clamp(d * ipb, 0.0, 1.0); }
void main() { ${XY}
  ivec2 n = size_of(src);
  float fw = float(n.x), fh = float(n.y);
  float along = (pos.x - fw * 0.5) * dp.x + (pos.y - fh * 0.5) * dp.y;
  float wv = wshape(along * iw - turns);
  float pn = (1.0 + pin.x * (ramp(pos.x - 0.5) - 1.0)) * (1.0 + pin.y * (ramp(fw - 0.5 - pos.x) - 1.0))
           * (1.0 + pin.z * (ramp(pos.y - 0.5) - 1.0)) * (1.0 + pin.w * (ramp(fh - 0.5 - pos.y) - 1.0));
  float s = height * wv * pn;
  o = bilinear(src, vec2(pos.x + dp.z * s, pos.y + dp.w * s));
}`;

// Wave warp: travel is Wave speed times layer time, in turns.
export function waveWarp(G: GL, src: Tex, p: { type: number; height: number; width: number; direction: number; phase: number; travel: number }): Tex {
  const th = (p.direction * Math.PI) / 180;
  return G.pass(WAVE, src.w, src.h, {
    src,
    dp: [Math.sin(th), -Math.cos(th), Math.cos(th), Math.sin(th)],
    pin: [0, 0, 0, 0],
    height: p.height,
    iw: 1 / Math.max(p.width, 1e-3),
    turns: p.phase / 360 + p.travel,
    ipb: 1 / Math.max(Math.abs(p.height), 1e-3),
    shape: Math.min(p.type, 8),
  });
}

const MESH = `uniform sampler2D src; uniform int rows, cols, steps, count; uniform vec2 P[20]; uniform vec2 Hd[20]; uniform vec2 Vd[20];
vec4 wts(float t) { float s = 1.0 - t; return vec4(s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t); }
vec4 slp(float t) { float s = 1.0 - t; return vec4(-3.0 * s * s, 3.0 * s * s - 6.0 * s * t, 6.0 * s * t - 3.0 * t * t, 3.0 * t * t); }
void surf(float u, float v, out vec2 S, out vec2 Su, out vec2 Sv) {
  float fc = float(cols), fr = float(rows);
  float gu = u * fc, gv = v * fr;
  int i = clamp(int(floor(gu)), 0, cols - 1), j = clamp(int(floor(gv)), 0, rows - 1);
  vec4 wu = wts(gu - float(i)), du = slp(gu - float(i)), wv = wts(gv - float(j)), dv = slp(gv - float(j));
  int pr = cols + 1; int a = j * pr + i, b = a + 1, c = a + pr, d = c + 1;
  vec2 n[16];
  n[0] = P[a]; n[1] = P[a] + Hd[a]; n[2] = P[b] - Hd[b]; n[3] = P[b];
  n[4] = P[a] + Vd[a]; n[5] = P[a] + Hd[a] + Vd[a]; n[6] = P[b] - Hd[b] + Vd[b]; n[7] = P[b] + Vd[b];
  n[8] = P[c] - Vd[c]; n[9] = P[c] + Hd[c] - Vd[c]; n[10] = P[d] - Hd[d] - Vd[d]; n[11] = P[d] - Vd[d];
  n[12] = P[c]; n[13] = P[c] + Hd[c]; n[14] = P[d] - Hd[d]; n[15] = P[d];
  S = vec2(0.0); Su = vec2(0.0); Sv = vec2(0.0);
  for (int bb = 0; bb < 4; bb++) for (int aa = 0; aa < 4; aa++) {
    vec2 q = n[bb * 4 + aa];
    S += wu[aa] * wv[bb] * q; Su += du[aa] * wv[bb] * q * fc; Sv += wu[aa] * dv[bb] * q * fr;
  }
}
vec2 solve(vec2 st, vec2 t) {
  float u = st.x, v = st.y;
  for (int k = 0; k < 12; k++) { if (k >= steps) break;
    vec2 S, Su, Sv; surf(u, v, S, Su, Sv);
    vec2 f = S - t; float det = Su.x * Sv.y - Su.y * Sv.x;
    if (abs(det) < 1e-12) break;
    float inv = 1.0 / det;
    u -= (f.x * Sv.y - f.y * Sv.x) * inv; v -= (Su.x * f.y - Su.y * f.x) * inv;
  }
  return vec2(u, v);
}
bool lands(vec2 uv, vec2 t, vec2 F) {
  if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) return false;
  vec2 S, Su, Sv; surf(uv.x, uv.y, S, Su, Sv);
  return max(abs((S.x - t.x) * F.x), abs((S.y - t.y) * F.y)) <= 1.0;
}
void main() { ${XY}
  vec2 F = vec2(size_of(src));
  vec2 t = pos / F;
  vec2 uv = solve(t, t);
  bool found = lands(uv, t, F);
  if (!found) {
    float best = 3.4e38; int bi = 0;
    for (int i = 0; i < 20; i++) { if (i >= count) break;
      vec2 d = (P[i] - t) * F; float dd = dot(d, d); if (dd < best) { best = dd; bi = i; } }
    int pr = cols + 1; int c = bi % pr, r = bi / pr;
    vec2 q = P[bi];
    int sc = t.x > q.x ? 1 : -1, sr = t.y > q.y ? 1 : -1;
    for (int k = 0; k < 3; k++) { if (found) break;
      int dc = k == 1 ? sc : 0, dr = k == 2 ? sr : 0;
      vec2 st = vec2(float(clamp(c + dc, 0, cols)) / float(cols), float(clamp(r + dr, 0, rows)) / float(rows));
      uv = solve(st, t); found = lands(uv, t, F);
    }
  }
  // Where each pixel reads from, kept: the mesh never moves.
  o = found ? vec4(uv * F, 0.0, 1.0) : vec4(-1e6, -1e6, 0.0, 1.0);
}`;

const MESH_READ = `uniform sampler2D src; uniform sampler2D lut;
void main() { vec2 q = texelFetch(lut, ivec2(gl_FragCoord.xy), 0).rg; o = q.x < -1e5 ? vec4(0.0) : bilinear_clear(src, q); }`;

const meshLuts = new Map<string, Tex>();

// Mesh warp over the whole raster: each crossing as [x, y, hx, hy, vx, vy]
// in per cent of the frame, row by row; missing ones at rest.
export function meshWarp(G: GL, src: Tex, rows: number, cols: number, quality: number, pts: Record<string, number>): Tex {
  const P: number[] = [], H: number[] = [], V: number[] = [];
  for (let r = 0; r <= rows; r++)
    for (let c = 0; c <= cols; c++) {
      const k = (a: string, d: number) => (pts[`r${r}c${c}_${a}`] ?? d) / 100;
      P.push(k("x", (c * 100) / cols), k("y", (r * 100) / rows));
      H.push(k("hx", 100 / cols / 3), k("hy", 0));
      V.push(k("vx", 0), k("vy", 100 / rows / 3));
    }
  const pad = (a: number[]) => { const f = new Float32Array(40); f.set(a); return f; };
  const key = `${rows}x${cols} ${src.w}x${src.h} ${P.join()} ${H.join()} ${V.join()}`;
  let lut = meshLuts.get(key);
  if (!lut) {
    lut = G.keep(src.w, src.h, true);
    G.run(MESH, lut, { src, rows, cols, steps: Math.min(Math.max(quality, 1), 12), count: (rows + 1) * (cols + 1), P: pad(P), Hd: pad(H), Vd: pad(V) });
    // A dry frame's picture has nothing in it, so it is not kept.
    if (!G.dry) meshLuts.set(key, lut);
    // Two meshes in use; anything older is from a size since left behind.
    if (meshLuts.size > 4) {
      const [k0, t0] = meshLuts.entries().next().value as [string, Tex];
      G.drop(t0);
      meshLuts.delete(k0);
    }
  }
  return G.pass(MESH_READ, src.w, src.h, { src, lut });
}

// ---- Blurs ----

const GAUSS = `uniform sampler2D src; uniform vec2 dir; uniform float sigma; uniform int r; uniform int edge;
int eidx(int i, int len) {
  if (i >= 0 && i < len) return i;
  if (edge == 1) return clamp(i, 0, len - 1);
  return -1;
}
void main() { ${XY}
  ivec2 n = size_of(src);
  bool hz = dir.x > 0.5;
  int len = hz ? n.x : n.y; int along = hz ? xy.x : xy.y;
  vec4 acc = vec4(0.0); float ws = 0.0;
  for (int i = -r; i <= r; i++) {
    float d = float(i) / sigma; float wt = exp(-0.5 * d * d); ws += wt;
    int q = eidx(along + i, len);
    if (q >= 0) acc += texelFetch(src, hz ? ivec2(q, xy.y) : ivec2(xy.x, q), 0) * wt;
  }
  o = acc / ws;
}`;

const DOWN = `uniform sampler2D src; uniform vec2 k;
void main() {
  vec2 c = gl_FragCoord.xy * k; vec2 h = k * 0.25;
  vec2 n = vec2(size_of(src));
  o = 0.25 * (texture(src, (c + vec2(-h.x, -h.y)) / n) + texture(src, (c + vec2(h.x, -h.y)) / n) + texture(src, (c + vec2(-h.x, h.y)) / n) + texture(src, (c + vec2(h.x, h.y)) / n));
}`;

const UP = `uniform sampler2D src; uniform vec2 k;
void main() { vec2 n = vec2(size_of(src)); o = texture(src, gl_FragCoord.xy / k / n); }`;

// Shrinks a picture by whole steps so a wide blur reads few taps.
function shrink(G: GL, src: Tex, k: number): Tex {
  let cur = src;
  let left = k;
  while (left > 1.0001) {
    const s = Math.min(left, 2);
    const next = G.pass(DOWN, Math.max(1, Math.round(cur.w / s)), Math.max(1, Math.round(cur.h / s)), { src: cur, k: [cur.w / Math.max(1, Math.round(cur.w / s)), cur.h / Math.max(1, Math.round(cur.h / s))] });
    if (cur !== src) G.give(cur);
    cur = next;
    left /= s;
  }
  return cur;
}

export function grow(G: GL, src: Tex, w: number, h: number): Tex {
  return G.pass(UP, w, h, { src, k: [w / src.w, h / src.h] });
}

// The engine's gaussian (Ïƒ = radius / 2, taps out to ceil(radius)), run on a
// smaller copy once the radius is wide enough that nobody sees the difference.
export function gaussian(G: GL, src: Tex, radius: number, edge: 0 | 1, rx = radius, ry = radius): Tex {
  if (rx <= 0 && ry <= 0) return src;
  const big = Math.max(rx, ry);
  const k = big > 12 ? Math.min(big / 8, Math.max(src.w, src.h) / 8) : 1;
  const small = k > 1 ? shrink(G, src, k) : src;
  const kx = src.w / small.w, ky = src.h / small.h;
  let cur = small;
  for (const [d, rad, kk] of [[[1, 0], rx, kx], [[0, 1], ry, ky]] as const) {
    if (rad <= 0) continue;
    const r = rad / kk;
    const next = G.pass(GAUSS, cur.w, cur.h, { src: cur, dir: d as unknown as number[], sigma: Math.max(r * 0.5, 1e-3), r: Math.ceil(r), edge });
    if (cur !== src) G.give(cur);
    cur = next;
  }
  if (cur.w === src.w && cur.h === src.h) return cur;
  const out = grow(G, cur, src.w, src.h);
  G.give(cur);
  return out;
}

const DIRBLUR = `uniform sampler2D src; uniform vec2 d; uniform float len; uniform int taps; uniform int edge;
vec4 tapE(ivec2 p) {
  ivec2 n = size_of(src);
  if (edge == 1) return load(src, p);
  return load_or_clear(src, p);
}
vec4 bil(vec2 q) { vec2 f = q - 0.5; vec2 b = floor(f); vec2 t = f - b; ivec2 i = ivec2(b);
  return mix(mix(tapE(i), tapE(i + ivec2(1, 0)), t.x), mix(tapE(i + ivec2(0, 1)), tapE(i + ivec2(1, 1)), t.x), t.y); }
void main() { ${XY}
  vec4 acc = vec4(0.0); float nf = float(taps);
  for (int k = 0; k < 512; k++) { if (k >= taps) break;
    float t = ((float(k) + 0.5) / nf - 0.5) * len;
    acc += bil(pos + t * d);
  }
  o = acc / nf;
}`;

// Directional blur: a box along the angle, Length px long.
export function dirBlur(G: GL, src: Tex, length: number, angle: number, edge: 0 | 1): Tex {
  const r = (angle * Math.PI) / 180;
  return G.pass(DIRBLUR, src.w, src.h, { src, d: [Math.cos(r), Math.sin(r)], len: length, taps: Math.min(Math.max(Math.ceil(length), 1), 511), edge });
}

const RADIAL = `uniform sampler2D src; uniform vec2 c; uniform float amount; uniform int taps; uniform int kind; uniform int edge;
vec4 tapE(ivec2 p) { if (edge == 1) return load(src, p); return load_or_clear(src, p); }
vec4 bil(vec2 q) { vec2 f = q - 0.5; vec2 b = floor(f); vec2 t = f - b; ivec2 i = ivec2(b);
  return mix(mix(tapE(i), tapE(i + ivec2(1, 0)), t.x), mix(tapE(i + ivec2(0, 1)), tapE(i + ivec2(1, 1)), t.x), t.y); }
void main() { ${XY}
  vec2 n = vec2(size_of(src));
  float diag = sqrt(n.x * n.x + n.y * n.y);
  float k = amount / (0.5 * diag);
  vec2 d = pos - c;
  vec2 st = kind == 1 ? vec2(-d.y, d.x) : d;
  float nf = float(taps); vec4 acc = vec4(0.0);
  if (kind == 2) {
    float reach = min(k, 1.0); float total = 0.0;
    for (int t = 0; t < 512; t++) { if (t >= taps) break;
      float u = (float(t) + 0.5) / nf; float w = (1.0 - u) * (1.0 - u);
      acc += bil(pos - u * reach * d) * w; total += w; }
    o = acc / total; return;
  }
  for (int t = 0; t < 512; t++) { if (t >= taps) break;
    float tt = (float(t) + 0.5) / nf - 0.5; acc += bil(pos + tt * k * st); }
  o = acc / nf;
}`;

// Radial blur. Type is the stored choice: 0 Spin, 1 Zoom, 2 Rays.
export function radialBlur(G: GL, src: Tex, p: { amount: number; cx: number; cy: number; type: number; edge: number; taps?: number }): Tex {
  const kind = p.type === 1 ? 0 : p.type === 2 ? 2 : 1;
  const taps = p.taps ?? Math.min(Math.max(Math.ceil(p.amount), 1), 511);
  return G.pass(RADIAL, src.w, src.h, { src, c: [p.cx, p.cy], amount: p.amount, taps, kind, edge: p.edge });
}

// ---- Colour ----

const LEVELS = `uniform sampler2D src; uniform vec4 r0, r1, r2, r3, r4;
float lv(float x, int c) {
  float n = max((x - r0[c]) * r1[c], 0.0);
  if (r2[c] != 1.0) n = pow(n, r2[c]);
  return r3[c] + r4[c] * n;
}
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0); vec3 u = unpremult(c);
  o = vec4(vec3(lv(lv(u.r, 1), 0), lv(lv(u.g, 2), 0), lv(lv(u.b, 3), 0)) * c.a, c.a);
}`;

// Levels, master only (the channels are all neutral in this project).
export function levels(G: GL, src: Tex, inB: number, inW: number, gamma: number, outB: number, outW: number): Tex {
  return G.pass(LEVELS, src.w, src.h, {
    src,
    r0: [inB, 0, 0, 0],
    r1: [1 / Math.max(inW - inB, 1e-4), 1, 1, 1],
    r2: [1 / Math.max(gamma, 0.01), 1, 1, 1],
    r3: [outB, 0, 0, 0],
    r4: [outW - outB, 1, 1, 1],
  });
}

const SHARPEN = `uniform sampler2D src; uniform float amount; uniform int r;
void main() { ${XY}
  vec4 c0 = texelFetch(src, xy, 0); vec3 c = unpremult(c0);
  vec3 hp = 4.0 * c - unpremult(load(src, xy + ivec2(0, -r))) - unpremult(load(src, xy + ivec2(0, r))) - unpremult(load(src, xy + ivec2(-r, 0))) - unpremult(load(src, xy + ivec2(r, 0)));
  o = vec4(max(c + amount * hp, vec3(0.0)) * c0.a, c0.a);
}`;

export function sharpen(G: GL, src: Tex, amount: number, radius: number): Tex {
  return G.pass(SHARPEN, src.w, src.h, { src, amount, r: Math.max(Math.round(radius), 1) });
}

const INVERT = `uniform sampler2D src;
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); o = vec4((1.0 - unpremult(c)) * c.a, c.a); }`;

export function invert(G: GL, src: Tex): Tex {
  return G.pass(INVERT, src.w, src.h, { src });
}

const SETMATTE = `uniform sampler2D src; uniform sampler2D m;
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); float k = texelFetch(m, xy, 0).a; o = vec4(unpremult(c) * k, k); }`;

// Set matte, Alpha of the matte layer, replacing.
export function setMatteAlpha(G: GL, src: Tex, matte: Tex): Tex {
  return G.pass(SETMATTE, src.w, src.h, { src, m: matte });
}

const TRITONE = `uniform sampler2D src; uniform vec3 sh, mid, hi;
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0); vec3 u = unpremult(c);
  float t = sqrt(max(dot(u, LUMA), 0.0)); float s = min(t, 1.0);
  vec3 lo = sh, up = mid; float x = s * 2.0;
  if (s >= 0.5) { lo = mid; up = hi; x = s * 2.0 - 1.0; }
  o = vec4((lo + (up - lo) * x) * max(t, 1.0) * c.a, c.a);
}`;

export function tritone(G: GL, src: Tex, shadows: number[], midtones: number[], highlights: number[]): Tex {
  return G.pass(TRITONE, src.w, src.h, { src, sh: shadows, mid: midtones, hi: highlights });
}

const HUESAT = `uniform sampler2D src; uniform vec3 b;
vec3 hsv2rgb(float h, float s, float v) {
  float hh = h / 60.0; float sec = floor(hh); float f = hh - sec;
  float p = v * (1.0 - s), q = v * (1.0 - s * f), t = v * (1.0 - s * (1.0 - f));
  int si = ((int(sec) % 6) + 6) % 6;
  if (si == 0) return vec3(v, t, p); if (si == 1) return vec3(q, v, p); if (si == 2) return vec3(p, v, t);
  if (si == 3) return vec3(p, q, v); if (si == 4) return vec3(t, p, v); return vec3(v, p, q);
}
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0); vec3 u = unpremult(c);
  float v = max(u.r, max(u.g, u.b)), mn = min(u.r, min(u.g, u.b)), ch = v - mn;
  float s = v > 0.0 ? clamp(ch / v, 0.0, 1.0) : 0.0;
  float h = 0.0;
  if (ch > 0.0) {
    float six = v == u.r ? (u.g - u.b) / ch : v == u.g ? (u.b - u.r) / ch + 2.0 : (u.r - u.g) / ch + 4.0;
    h = six * 60.0; if (h < 0.0) h += 360.0;
  }
  float tn = h + b.x; float h2 = tn - floor(tn / 360.0) * 360.0;
  float s2 = clamp(s * (1.0 + b.y / 100.0), 0.0, 1.0);
  float v2 = max(v * (1.0 + b.z / 100.0), 0.0);
  o = vec4(hsv2rgb(h2, s2, v2) * c.a, c.a);
}`;

// Hue and saturation, Master only (the ranges are all zero in this project).
export function hueSat(G: GL, src: Tex, hue: number, sat: number, light: number): Tex {
  if (hue === 0 && sat === 0 && light === 0) return src;
  return G.pass(HUESAT, src.w, src.h, { src, b: [hue, sat, light] });
}

const MAT3 = `uniform sampler2D src; uniform mat3 m;
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); o = vec4(m * c.rgb, c.a); }`;

// Hue shift with Preserve luminance on (fx_hue.wgsl's matrix).
export function hueShift(G: GL, src: Tex, angle: number): Tex {
  const r = (angle * Math.PI) / 180, s = Math.sin(r), cs = Math.cos(r);
  const [lr, lg, lb] = [0.2126, 0.7152, 0.0722];
  const m = [
    lr + cs * (1 - lr) - s * lr, lg - cs * lg - s * lg, lb - cs * lb + s * (1 - lb),
    lr - cs * lr + s * 0.143, lg + cs * (1 - lg) + s * 0.14, lb - cs * lb - s * 0.283,
    lr - cs * lr - s * (1 - lr), lg - cs * lg + s * lg, lb + cs * (1 - lb) + s * lb,
  ];
  // Row-major in the engine; GLSL takes columns.
  const t = [m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]];
  return G.pass(MAT3, src.w, src.h, { src, m: t });
}

const POINTWISE = `uniform sampler2D src; uniform int op; uniform vec4 a; uniform vec4 b2;
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0); vec3 u = unpremult(c);
  if (op == 0) { o = vec4(((u - 0.5) * a.x + 0.5) * c.a, c.a); return; }          // contrast
  if (op == 1) { o = vec4(c.rgb * a.x, c.a); return; }                              // exposure
  if (op == 2) { o = vec4(a.rgb * c.a, c.a); return; }                              // fill
  if (op == 3) {                                                                   // vibrancy
    float l = dot(u, LUMA); float mx = max(max(u.r, u.g), u.b), mn = min(min(u.r, u.g), u.b);
    float sat = mx > 0.0 ? clamp((mx - mn) / mx, 0.0, 1.0) : 0.0;
    o = vec4(max(vec3(l) + (u - vec3(l)) * (1.0 + a.x * (1.0 - sat)), vec3(0.0)) * c.a, c.a); return; }
  if (op == 4) { float l = u.r * LUMA.r + u.g * LUMA.g + u.b * LUMA.b; o = vec4((a.rgb + (b2.rgb - a.rgb) * l) * c.a, c.a); return; } // tint
  o = c;
}`;

export const contrast = (G: GL, src: Tex, pct: number) => G.pass(POINTWISE, src.w, src.h, { src, op: 0, a: [pct / 100, 0, 0, 0] });
export const exposure = (G: GL, src: Tex, stops: number) => G.pass(POINTWISE, src.w, src.h, { src, op: 1, a: [Math.pow(2, stops), 0, 0, 0] });
export const fill = (G: GL, src: Tex, rgb: number[]) => G.pass(POINTWISE, src.w, src.h, { src, op: 2, a: [...rgb, 1] });
export const vibrancy = (G: GL, src: Tex, amt: number) => G.pass(POINTWISE, src.w, src.h, { src, op: 3, a: [Math.max(amt / 100, 0), 0, 0, 0] });
export const tint = (G: GL, src: Tex, black: number[], white: number[]) => G.pass(POINTWISE, src.w, src.h, { src, op: 4, a: [...black, 1], b2: [...white, 1] });

// Curves: the engine's clamped cubic (cpu::curve_table), baked to 257 steps.
export function curveTable(pts: number[][]): Float32Array {
  const n = pts.length;
  const x = pts.map((p) => p[0]), y = pts.map((p) => p[1]);
  const h: number[] = [], d: number[] = [];
  for (let i = 0; i < n - 1; i++) {
    h[i] = x[i + 1] - x[i];
    d[i] = h[i] > 0 ? (y[i + 1] - y[i]) / h[i] : 0;
  }
  const m = new Array(n).fill(0);
  m[0] = d[0];
  m[n - 1] = d[n - 2];
  if (n > 2) {
    const rows = n - 2;
    const lo: number[] = [], dg: number[] = [], up: number[] = [], rhs: number[] = [];
    for (let r = 0; r < rows; r++) {
      const i = r + 1;
      lo[r] = h[i];
      dg[r] = 2 * (h[i - 1] + h[i]);
      up[r] = h[i - 1];
      rhs[r] = 3 * (h[i] * d[i - 1] + h[i - 1] * d[i]);
    }
    rhs[0] -= lo[0] * m[0];
    lo[0] = 0;
    rhs[rows - 1] -= up[rows - 1] * m[n - 1];
    up[rows - 1] = 0;
    for (let r = 1; r < rows; r++) {
      const w = dg[r - 1] !== 0 ? lo[r] / dg[r - 1] : 0;
      dg[r] -= w * up[r - 1];
      rhs[r] -= w * rhs[r - 1];
    }
    for (let r = rows - 1; r >= 0; r--) {
      const above = r + 1 < rows ? m[r + 2] : 0;
      m[r + 1] = dg[r] !== 0 ? (rhs[r] - up[r] * above) / dg[r] : 0;
    }
  }
  const t = new Float32Array(257);
  let seg = 0;
  for (let i = 0; i < 257; i++) {
    const xi = i / 256;
    while (seg + 2 < n && xi >= x[seg + 1]) seg++;
    let v: number;
    if (xi <= x[0]) v = y[0] + m[0] * (xi - x[0]);
    else if (xi >= x[n - 1]) v = y[n - 1] + m[n - 1] * (xi - x[n - 1]);
    else {
      const hs = h[seg], tt = hs > 0 ? (xi - x[seg]) / hs : 0, t2 = tt * tt, t3 = t2 * tt;
      v = y[seg] * (2 * t3 - 3 * t2 + 1) + m[seg] * hs * (t3 - 2 * t2 + tt) + y[seg + 1] * (-2 * t3 + 3 * t2) + m[seg + 1] * hs * (t3 - t2);
    }
    t[i] = Math.min(Math.max(v, 0), 1);
  }
  return t;
}

const CURVES = `uniform sampler2D src; uniform float tab[257];
float cv(float x) { float s = x * 256.0; float fi = floor(clamp(s, 0.0, 255.0)); int i = int(fi); float f = s - fi; float a = tab[i]; return a + (tab[i + 1] - a) * f; }
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); vec3 u = unpremult(c); o = vec4(vec3(cv(u.r), cv(u.g), cv(u.b)) * c.a, c.a); }`;

// Curves, master only.
export function curves(G: GL, src: Tex, table: Float32Array): Tex {
  return G.pass(CURVES, src.w, src.h, { src, tab: table });
}

// ---- Light ----

const BRIGHT = `uniform sampler2D src; uniform float th, knee;
float br(float x) { float d = x - th; if (d <= 0.0) return 0.0;
  if (knee > 0.0) { float t = clamp((x - (th - knee)) / (2.0 * knee), 0.0, 1.0); return d * t * t * (3.0 - 2.0 * t); } return d; }
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); o = vec4(br(c.r), br(c.g), br(c.b), br(c.a)); }`;

const SPLIT = `uniform sampler2D src; uniform vec2 off;
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0);
  vec4 s0 = bilinear(src, pos - off), s2 = bilinear(src, pos + off);
  o = vec4(s0.r, c.g, s2.b, c.a);
}`;

const COMBINE = `uniform sampler2D src; uniform sampler2D halo; uniform float k; uniform vec3 tnt;
void main() { ${XY} vec4 c = texelFetch(src, xy, 0); vec4 h = texelFetch(halo, xy, 0);
  o = vec4(c.rgb + k * h.rgb * tnt, min(c.a + k * h.a, 1.0)); }`;

export interface Glow {
  threshold: number;
  knee: number;
  radius: number;
  // Down, when the picture is not square to the comp; across is radius.
  ry?: number;
  chromatic: number;
  intensity: number;
}

// Glow at Falloff 0: bright pass, gaussian halo, the classic red and blue
// fringe along angle 0 when Chromatic is up, added back on.
export function glow(G: GL, src: Tex, g: Glow): Tex {
  if (g.intensity <= 0) return src;
  const bright = G.pass(BRIGHT, src.w, src.h, { src, th: Math.max(g.threshold, 0), knee: Math.min(Math.max(g.knee, 0), 1) });
  let halo = gaussian(G, bright, Math.max(g.radius, 0), 1, Math.max(g.radius, 0), Math.max(g.ry ?? g.radius, 0));
  if (halo !== bright) G.give(bright);
  const fringe = g.radius * Math.min(Math.max(g.chromatic / 100, 0), 1);
  if (fringe > 0) {
    const split = G.pass(SPLIT, halo.w, halo.h, { src: halo, off: [fringe, 0] });
    G.give(halo);
    halo = split;
  }
  const out = G.pass(COMBINE, src.w, src.h, { src, halo, k: g.intensity, tnt: [1, 1, 1] });
  G.give(halo);
  return out;
}

const CHROMA = `uniform sampler2D src; uniform float amount;
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0); vec2 n = vec2(size_of(src));
  float k = amount / (0.5 * sqrt(n.x * n.x + n.y * n.y));
  vec2 off = (pos - n * 0.5) * k;
  o = vec4(bilinear(src, pos - off).r, bilinear(src, pos).g, bilinear(src, pos + off).b, c.a);
}`;

// Chromatic aberration, red out and blue in, Amount at the corners.
export function chromatic(G: GL, src: Tex, amount: number): Tex {
  return G.pass(CHROMA, src.w, src.h, { src, amount });
}

// ---- The siceliot extension effects ----

const LINKEY = `uniform sampler2D src; uniform vec3 key; uniform float tol;
void main() { ${XY}
  vec4 c = texelFetch(src, xy, 0);
  vec3 d = pow(max(unpremult(c), vec3(0.0)), vec3(1.0 / 2.2));
  float dist = length(d - pow(max(key, vec3(0.0)), vec3(1.0 / 2.2))) / 1.7320508;
  o = dist > tol ? c : vec4(0.0);
}`;

// Linear colour key by RGB, Softness 0.
export function linearKey(G: GL, src: Tex, key: number[], tolerance: number): Tex {
  return G.pass(LINKEY, src.w, src.h, { src, key, tol: tolerance * 0.01 });
}

const COLORAMA = `uniform sampler2D src; uniform sampler2D in2; uniform int has2; uniform float shift;
float enc(float v) { float x = clamp(v, 0.0, 1.0); return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
float dec(float v) { return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4); }
vec3 E(vec3 c) { return vec3(enc(c.r), enc(c.g), enc(c.b)); }
vec3 hue6(float x) {
  // The Hue cycle preset: red, yellow, green, cyan, blue, magenta, back to red.
  float s = x * 6.0; int i = int(floor(s)); float f = s - floor(s);
  vec3 c[7] = vec3[7](vec3(1,0,0), vec3(1,1,0), vec3(0,1,0), vec3(0,1,1), vec3(0,0,1), vec3(1,0,1), vec3(1,0,0));
  i = clamp(i, 0, 5);
  return mix(c[i], c[i + 1], clamp(f, 0.0, 1.0));
}
void main() { ${XY}
  vec4 h = texelFetch(src, xy, 0);
  if (h.a <= 0.0) { o = h; return; }
  vec3 c = E(unpremult(h));
  float ph = dot(c, vec3(0.299, 0.587, 0.114));
  if (has2 == 1) { vec4 q = texelFetch(in2, xy, 0); ph += dot(E(unpremult(q)), vec3(0.299, 0.587, 0.114)); }
  float t = ph + shift / 360.0;
  float x = fract(1.0 - fract(t));
  vec3 pal = hue6(x);
  float a = h.a;
  vec4 ch = vec4(vec3(dec(pal.r), dec(pal.g), dec(pal.b)) * a, a);
  o = ch + h * (1.0 - ch.a);
}`;

// Colorama with the Hue cycle palette, phase from intensity, Modify all,
// Composite over layer on. A second picture adds its intensity to the phase.
export function colorama(G: GL, src: Tex, shift: number, in2?: Tex | null): Tex {
  return G.pass(COLORAMA, src.w, src.h, { src, in2: in2 ?? src, has2: in2 ? 1 : 0, shift });
}

const DITHER = `uniform sampler2D src; uniform float px; uniform float scale; uniform int levels; uniform float mixk; uniform int mode;
float bayer(uvec2 c) { uint v = 0u; for (uint b = 0u; b < 3u; b++) { uint x = (c.x >> b) & 1u; uint y = (c.y >> b) & 1u; v = v * 4u + 2u * (x ^ y) + y; } return (float(v) + 0.5) / 64.0; }
void main() { ${XY}
  vec2 n = vec2(size_of(src));
  float size = max(px, 1.0);
  vec2 cell = floor(pos / scale / size);
  vec2 mid = (cell + 0.5) * size * scale;
  vec4 here = bilinear(src, clamp(mid, vec2(0.0), n));
  vec3 st = unpremult(here);
  float th = bayer(uvec2(ivec2(cell) & ivec2(0xffff)) & uvec2(7u));
  float steps = float(max(levels, 2) - 1);
  vec4 base = texelFetch(src, xy, 0);
  float alpha = base.a;
  vec3 rgb = clamp(floor(clamp(st, 0.0, 1.0) * steps + th) / steps, 0.0, 1.0);
  vec4 d = vec4(rgb * alpha, alpha);
  o = d;
}`;

// Dithering, Ordered, Colour, Pixel size 2 px@comp. Returns the dithered
// picture; the caller blends it by the effect's Mix and Blend.
export function dither(G: GL, src: Tex, scale: number, levels: number, pixel = 2): Tex {
  return G.pass(DITHER, src.w, src.h, { src, px: pixel, scale, levels });
}

const SPHERE = `uniform sampler2D src; uniform vec3 rot; uniform float radius; uniform vec2 centre; uniform float scale;
uniform vec3 light; uniform float li, amb, dif, spec, rough;
vec3 turn(vec3 v, int ax, float r) { float c = cos(r), s = sin(r);
  if (ax == 0) return vec3(v.x, v.y * c - v.z * s, v.y * s + v.z * c);
  if (ax == 1) return vec3(v.x * c + v.z * s, v.y, -v.x * s + v.z * c);
  return vec3(v.x * c - v.y * s, v.x * s + v.y * c, v.z); }
vec3 unturn(vec3 n) { vec3 v = turn(n, 2, -rot.z); v = turn(v, 1, -rot.y); return turn(v, 0, -rot.x); }
vec2 wrapuv(vec3 d) { return vec2(atan(d.x, d.z) / 6.2831853 + 0.5, asin(clamp(d.y, -1.0, 1.0)) / 3.14159265 + 0.5); }
vec4 skin(vec3 n) { vec2 uv = wrapuv(unturn(n)); vec2 sz = vec2(size_of(src)); return bilinear(src, uv * sz); }
vec4 lit(vec4 sk, vec3 n) {
  vec3 col = vec3(li * 0.01);
  float facing = max(dot(n, light), 0.0);
  vec3 hw = normalize(light + vec3(0.0, 0.0, 1.0));
  float r = clamp(rough * 0.01, 0.01, 1.0);
  float shine = pow(max(dot(n, hw), 0.0), 2.0 / (r * r));
  vec3 rgb = sk.rgb * (vec3(amb * 0.01) + col * facing * dif * 0.01);
  rgb += col * unpremult(sk) * shine * spec * 0.01 * sk.a;
  return vec4(rgb, sk.a);
}
void main() { ${XY}
  vec2 n = vec2(size_of(src));
  vec2 q = pos / scale - centre;
  float d = length(q);
  float edge = clamp((radius - d) * scale + 0.5, 0.0, 1.0);
  if (edge <= 0.0) { o = vec4(0.0); return; }
  vec2 fl = q / radius; float z = sqrt(max(1.0 - dot(fl, fl), 0.0));
  vec3 nr = vec3(fl, z);
  vec4 outside = lit(skin(nr), nr);
  vec4 inside = lit(skin(vec3(fl, -z)), vec3(-fl, z));
  o = (outside + inside * (1.0 - outside.a)) * edge;
}`;

export interface Sphere {
  rx: number;
  ry: number;
  rz: number;
  radius: number;
  offsetX: number;
  offsetY: number;
  lightIntensity: number;
  lightHeight: number;
  lightDirection: number;
  ambient: number;
  diffuse: number;
  specular: number;
  roughness: number;
}

// Sphere (CC Sphere), Render Full, XYZ order, Metal 100, white light.
// `scale` is raster px per layer px; the layer frame is w/scale by h/scale.
export function sphere(G: GL, src: Tex, s: Sphere, scale: number): Tex {
  const fw = src.w / scale, fh = src.h / scale;
  const lift = Math.min(Math.max(s.lightHeight * 0.01, -1), 1);
  const flat = Math.sqrt(Math.max(1 - lift * lift, 0));
  const a = (s.lightDirection * Math.PI) / 180;
  const D = Math.PI / 180;
  return G.pass(SPHERE, src.w, src.h, {
    src,
    rot: [s.rx * D, s.ry * D, s.rz * D],
    radius: Math.max(s.radius, 1e-3),
    centre: [s.offsetX * 0.01 * fw, s.offsetY * 0.01 * fh],
    scale,
    light: [Math.sin(a) * flat, -Math.cos(a) * flat, lift],
    li: s.lightIntensity,
    amb: s.ambient,
    dif: s.diffuse,
    spec: s.specular,
    rough: s.roughness,
  });
}

const DISPX = `uniform sampler2D src; uniform sampler2D map; uniform int mode; uniform float offset, gamma; uniform vec2 tr; uniform float scale; uniform int n; uniform float spread;
void main() { ${XY}
  // The map is read across the same frame whatever its own size.
  vec4 m = texture(map, pos / vec2(size_of(src)));
  float v = clamp(dot(m.rgb, LUMA), 0.0, 1.0);
  v = pow(v, max(gamma, 0.01));
  float a = (mode == 0 ? v * 2.0 - 1.0 : v) + offset * 0.01;
  vec4 sum = vec4(0.0);
  for (int i = 0; i < 32; i++) { if (i >= n) break;
    float f = n > 1 ? 1.0 - spread * float(i) / float(n - 1) : 1.0;
    vec2 back = pos - tr * scale * a * f;
    sum += bilinear_clear(src, back);
  }
  o = sum / float(n);
}`;

// DisplaceX by a map's luminance, translate only, Edge None. The map is the
// layer itself when `map` is the source, or another layer's picture.
export function displaceX(G: GL, src: Tex, map: Tex, p: { mode: number; offset: number; gamma?: number; tx: number; ty: number; iterations?: number; shutter?: number }, scale: number): Tex {
  return G.pass(DISPX, src.w, src.h, {
    src,
    map,
    mode: p.mode,
    offset: p.offset,
    gamma: p.gamma ?? 1,
    tr: [p.tx, p.ty],
    scale,
    n: Math.min(Math.max(Math.round(p.iterations ?? 1), 1), 32),
    spread: Math.min(Math.max((p.shutter ?? 50) * 0.01, 0), 1),
  });
}

// ---- Mixing ----

const MIXP = `uniform sampler2D a; uniform sampler2D b; uniform float k;
void main() { ${XY} o = mix(texelFetch(a, xy, 0), texelFetch(b, xy, 0), k); }`;

export function mixTex(G: GL, a: Tex, b: Tex, k: number): Tex {
  return G.pass(MIXP, a.w, a.h, { a, b, k });
}

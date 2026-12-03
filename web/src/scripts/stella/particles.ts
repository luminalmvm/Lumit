// Particulate with Simulate off, as the engine draws it: a pure function of
// layer time. The host half follows lumit_core::fx::points and the kernel's
// pt_candidate, pt_launch, pt_integrate and pt_turbulence; the draw follows
// pt_vs and pt_cover. Only what the two Stella layers use is here: Point and
// Rectangle emitters, Disc and Streak drawing, no edge, no camera, Normal blend.

import type { GL, Tex } from "./gl";

export interface Particulate {
  // The values as the project stores them. Distances are px on the 1080 layer.
  seed: number;
  // EmitterShape code. Only 0 Point and 3 Rectangle are drawn; the engine
  // reads any code it does not know as Point.
  shape: number;
  x: number;
  y: number;
  width: number;
  height: number;
  emitRate: number;
  direction: number;
  directionZ: number;
  spread: number;
  spreadZ: number;
  speed: number;
  speedJitter: number; // per cent
  life: number;
  lifeJitter: number; // per cent
  size: number;
  sizeJitter: number; // per cent
  sizeOverLife: [number, number][];
  opacityOverLife: [number, number][];
  colour: [number, number, number, number];
  endColour: [number, number, number, number];
  gravity: number;
  windX: number;
  windY: number;
  drag: number;
  turbulence: number;
  turbulenceScale: number;
  turbulenceSpeed: number;
  // RenderMode code: 0 Disc, 1 Sprite, 2 Streak. Sprite with no Sprite layer
  // draws discs, which is what both layers here do.
  mode: number;
  feather: number; // per cent
  streakLength: number; // seconds
  fps: number;
}

const BASE = {
  seed: 1202834673, x: 540.1150277403916, y: 1376.0647089854058, height: 400,
  direction: -90, directionZ: 0, spread: 360, spreadZ: 186.5454545454545,
  speed: 218.18181818181813, speedJitter: 50, lifeJitter: 100, sizeJitter: 100,
  sizeOverLife: [[0, 1], [1, 1]] as [number, number][],
  opacityOverLife: [[0, 1], [0.75939393, 0.69272727], [1, 0.3048485]] as [number, number][],
  colour: [1, 0, 0, 1] as [number, number, number, number],
  endColour: [1, 0.6684343478511151, 0, 1] as [number, number, number, number],
  windX: 0, turbulence: 108.18181818181812, turbulenceScale: 200,
  turbulenceSpeed: 0.7999999999999998, feather: 100, fps: 30,
};

// "Particelle a Stella": shape 11 is not a shape this engine knows, so Point.
export const STAR: Particulate = {
  ...BASE, shape: 0, width: 218.18181818181841, emitRate: 195.45454545454618, life: 0.85,
  size: 13.636363636363654, gravity: -545.4545454545039, windY: -72.72727272718157,
  drag: 0.25, mode: 1, streakLength: 0,
};

// "Particelle Rettangolari".
export const RECT: Particulate = {
  ...BASE, shape: 3, width: 281.8181818181816, emitRate: 763.6363636363631, life: 0.25,
  size: 5.4545454545454675, gravity: -1581.8181818181401, windY: -16272.727272727265,
  drag: 0.3, mode: 2, streakLength: 0.0581818181818181,
};

const f = Math.fround;

// The per-particle dice (points::attr) and the turbulence lattices.
const A_EMIT_U = 0, A_EMIT_V = 1, A_DIRECTION = 2, A_SPEED = 3, A_LIFE = 4, A_SIZE = 5,
  A_TURB_PHASE = 6, A_DIRECTION_Z = 9, TURB_X = 64, TURB_Y = 65;

// fx_noise_core.wgsl's integer hash, bit for bit.
function splitmix32(x: number): number {
  x = (x + 0x9e3779b9) >>> 0;
  x = (x ^ (x >>> 16)) >>> 0;
  x = Math.imul(x, 0x21f0aaad) >>> 0;
  x = (x ^ (x >>> 15)) >>> 0;
  x = Math.imul(x, 0x735a2d97) >>> 0;
  return (x ^ (x >>> 15)) >>> 0;
}
function hash01(seed: number, ch: number, x: number, y: number, z: number): number {
  let h = splitmix32((seed ^ ch) >>> 0);
  h = splitmix32((h ^ x) >>> 0);
  h = splitmix32((h ^ y) >>> 0);
  h = splitmix32((h ^ z) >>> 0);
  return (h >>> 8) / 16777216;
}
// nc_value3 with no depth loop, as the kernel's turb_cycle is always nought.
const s3 = (t: number) => f(t * t * (3 - 2 * t));
const lerp = (a: number, b: number, t: number) => f(a + (b - a) * t);
function value3(seed: number, ch: number, x: number, y: number, z: number): number {
  const xf = Math.floor(x), yf = Math.floor(y), zf = Math.floor(z);
  const u = s3(x - xf), v = s3(y - yf), w = s3(z - zf);
  // The first two hash rounds depend only on the seed and the lattice x.
  const s0 = splitmix32((seed ^ ch) >>> 0);
  const ax = splitmix32((s0 ^ xf) >>> 0), bx = splitmix32((s0 ^ (xf + 1)) >>> 0);
  const h = (hx: number, yy: number, zz: number) => (splitmix32((splitmix32((hx ^ yy) >>> 0) ^ zz) >>> 0) >>> 8) / 16777216;
  const y0 = lerp(lerp(h(ax, yf, zf), h(bx, yf, zf), u), lerp(h(ax, yf + 1, zf), h(bx, yf + 1, zf), u), v);
  const y1 = lerp(lerp(h(ax, yf, zf + 1), h(bx, yf, zf + 1), u), lerp(h(ax, yf + 1, zf + 1), h(bx, yf + 1, zf + 1), u), v);
  return f(lerp(y0, y1, w) * 2 - 1);
}

// points::draw: one die in 0..1 from the seed, the birth index and the attribute.
const die = (seed: number, b: number, a: number) => hash01(seed, a, b >>> 0, Math.floor(b / 4294967296) >>> 0, 0);
// points::jitter.
const jitter = (base: number, amount: number, u: number) => f(Math.max(base * (1 + amount * (2 * u - 1)), 0));
const rad = (d: number) => f(d * f(Math.PI / 180));

// cpu::curve_table: a clamped cubic spline through the points, baked to 257
// entries in f64 and clamped to 0..1, read back by cpu::curve_at.
function curveTable(pts: [number, number][]): Float32Array {
  const x = pts.map((p) => f(p[0])), y = pts.map((p) => f(p[1])), n = pts.length;
  const h: number[] = [], d: number[] = [], m: number[] = new Array(n).fill(0);
  for (let i = 0; i < n - 1; i++) {
    h[i] = x[i + 1] - x[i];
    d[i] = h[i] > 0 ? (y[i + 1] - y[i]) / h[i] : 0;
  }
  m[0] = d[0];
  m[n - 1] = d[n - 2];
  if (n > 2) {
    const rows = n - 2, lo: number[] = [], di: number[] = [], up: number[] = [], rhs: number[] = [];
    for (let r = 0; r < rows; r++) {
      const i = r + 1;
      lo[r] = h[i];
      di[r] = 2 * (h[i - 1] + h[i]);
      up[r] = h[i - 1];
      rhs[r] = 3 * (h[i] * d[i - 1] + h[i - 1] * d[i]);
    }
    rhs[0] -= lo[0] * m[0];
    lo[0] = 0;
    rhs[rows - 1] -= up[rows - 1] * m[n - 1];
    up[rows - 1] = 0;
    for (let r = 1; r < rows; r++) {
      const w = di[r - 1] !== 0 ? lo[r] / di[r - 1] : 0;
      di[r] -= w * up[r - 1];
      rhs[r] -= w * rhs[r - 1];
    }
    for (let r = rows - 1; r >= 0; r--) {
      const num = rhs[r] - up[r] * (r + 1 < rows ? m[r + 2] : 0);
      m[r + 1] = di[r] !== 0 ? num / di[r] : 0;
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
      const hs = h[seg], s = hs > 0 ? (xi - x[seg]) / hs : 0, s2 = s * s, s3 = s2 * s;
      v = y[seg] * (2 * s3 - 3 * s2 + 1) + m[seg] * hs * (s3 - 2 * s2 + s)
        + y[seg + 1] * (-2 * s3 + 3 * s2) + m[seg + 1] * hs * (s3 - s2);
    }
    t[i] = Math.min(Math.max(v, 0), 1);
  }
  return t;
}
function curveAt(x: number, t: Float32Array): number {
  const s = f(x * 256), fi = Math.floor(Math.min(Math.max(s, 0), 255));
  const i = Math.min(fi, 255);
  return f(t[i] + (t[i + 1] - t[i]) * f(s - fi));
}

// points::drag_terms, the two shapes the closed forms need.
function dragTerms(x: number): [number, number] {
  if (x < 0.1) {
    return [f(1 - x * 0.5 + (x * x) / 6 - (x * x * x) / 24), f(0.5 - x / 6 + (x * x) / 24 - (x * x * x) / 120)];
  }
  const r = f((1 - Math.exp(-x)) / x);
  return [r, f((1 - r) / x)];
}

const tables = new WeakMap<Particulate, [Float32Array, Float32Array]>();

// Every live particle at layer time t, in birth order (the order the engine's
// compaction leaves them in, so the newest is drawn on top), as head, tail,
// colour and radius in raster px.
function particles(P: Particulate, t: number, scale: number): Float32Array {
  let curves = tables.get(P);
  if (!curves) tables.set(P, (curves = [curveTable(P.sizeOverLife), curveTable(P.opacityOverLife)]));
  const [sizeCurve, opacityCurve] = curves;
  // Px rows take the raster factor in f32, as the resolve step's spatial rescale.
  const px = (v: number) => f(f(v) * f(scale));
  const seed = P.seed >>> 0;
  const ex = px(P.x), ey = px(P.y), ew = px(P.width), eh = px(P.height);
  const speed = px(P.speed), size = px(P.size), gravity = px(P.gravity);
  const windX = px(P.windX), windY = px(P.windY), drag = f(Math.max(P.drag, 0));
  const turb = px(P.turbulence), turbScale = f(Math.max(px(P.turbulenceScale), 1e-3)), turbSpeed = f(P.turbulenceSpeed);
  const speedJitter = f(P.speedJitter / 100), life = f(P.life), lifeJitter = f(P.lifeJitter / 100);
  const sizeJitter = f(P.sizeJitter / 100), feather = f(P.feather / 100);
  const tail = P.mode === 2 ? f(P.streakLength) : 0;
  const c0 = P.colour.map(f), c1 = P.endColour.map(f);

  // The birth schedule (build.rs birth_schedule and points::Schedule::scan):
  // the carry walked from the in point in f64, the last `window` frames kept.
  const dt = 1 / P.fps, dtf = f(dt);
  const upto = Math.floor(t / dt);
  const window = Math.ceil((P.life * (1 + Math.min(Math.max(P.lifeJitter / 100, 0), 1))) / dt) + 1;
  const first = Math.max(upto - window + 1, 0);
  const out: number[] = [];
  let carry = 0, birth = 0;
  for (let fr = 0; fr <= upto; fr++) {
    carry += Math.max(P.emitRate, 0) * dt;
    const n = Math.floor(carry);
    carry -= n;
    if (fr >= first && n > 0) {
      // t minus the frame's start in f64, then each birth spread evenly inside
      // the frame (pt_candidate).
      const rel = f(t - fr * dt);
      for (let j = 0; j < n; j++) {
        const b = birth + j;
        const age = f(rel - f(f(f(j + 0.5) * dtf) / n));
        const lf = jitter(life, lifeJitter, die(seed, b, A_LIFE));
        if (!(age >= 0 && lf > 0 && age < lf)) continue;
        // pt_launch and pt_birth_point.
        let x0 = ex, y0 = ey;
        if (P.shape === 3) {
          x0 = f(ex + f((die(seed, b, A_EMIT_U) - 0.5) * ew));
          y0 = f(ey + f((die(seed, b, A_EMIT_V) - 0.5) * eh));
        }
        const dir = f(rad(P.direction) + (die(seed, b, A_DIRECTION) - 0.5) * rad(P.spread));
        const dirZ = f(rad(P.directionZ) + (die(seed, b, A_DIRECTION_Z) - 0.5) * rad(P.spreadZ));
        const sp = jitter(speed, speedJitter, die(seed, b, A_SPEED));
        const cz = f(Math.cos(dirZ));
        const vx = f(sp * f(Math.cos(dir)) * cz), vy = f(sp * f(Math.sin(dir)) * cz);
        const phase = f(die(seed, b, A_TURB_PHASE) * 1000);
        // pt_integrate plus pt_turbulence: where it is `a` seconds after birth.
        const at = (a: number): [number, number] => {
          const [r, s] = dragTerms(f(drag * a));
          let x = f(x0 + windX * a + (vx - windX) * a * r);
          let y = f(y0 + windY * a + (vy - windY) * a * r + gravity * a * a * s);
          if (turb !== 0) {
            const qx = f(x0 / turbScale + phase), qy = f(y0 / turbScale + phase), z = f(a * turbSpeed);
            x = f(x + turb * value3(seed, TURB_X, qx, qy, z));
            y = f(y + turb * value3(seed, TURB_Y, qx, qy, z));
          }
          return [x, y];
        };
        const head = at(age);
        const back = tail > 0 ? at(f(Math.max(age - tail, 0))) : head;
        // pt_write: size, opacity and colour over life, premultiplied.
        const u = Math.min(Math.max(f(age / lf), 0), 1);
        const sz = f(jitter(size, sizeJitter, die(seed, b, A_SIZE)) * curveAt(u, sizeCurve));
        const alpha = f(c0[3] * curveAt(u, opacityCurve));
        const radius = f(sz * 0.5);
        out.push(head[0], head[1], back[0], back[1],
          f(c0[0] + (c1[0] - c0[0]) * u) * alpha, f(c0[1] + (c1[1] - c0[1]) * u) * alpha,
          f(c0[2] + (c1[2] - c0[2]) * u) * alpha, alpha,
          radius, Math.max(f(feather * radius), 0.5));
      }
    }
    birth += n;
  }
  return new Float32Array(out);
}

// pt_vs: one quad per particle round the capsule from tail to head, a pixel
// of slack all round. Row 0 is the top, so y goes into clip space unflipped.
const VS = `#version 300 es
layout(location = 0) in vec4 seg;
layout(location = 1) in vec4 col;
layout(location = 2) in vec2 geo;
uniform vec2 size;
flat out vec4 v_seg;
flat out vec4 v_col;
flat out vec2 v_geo;
void main() {
  int i = gl_VertexID;
  vec2 corner = vec2(-1.0);
  if (i == 1 || i == 4) corner = vec2(1.0, -1.0);
  if (i == 2 || i == 3) corner = vec2(-1.0, 1.0);
  if (i == 5) corner = vec2(1.0);
  vec2 d = seg.xy - seg.zw;
  float len = length(d);
  vec2 ax = len > 1e-6 ? d / len : vec2(1.0, 0.0);
  vec2 ay = vec2(-ax.y, ax.x);
  vec2 half_ = vec2(len * 0.5 + geo.x, geo.x);
  vec2 p = (seg.xy + seg.zw) * 0.5 + ax * (corner.x * (half_.x + 1.0)) + ay * (corner.y * (half_.y + 1.0));
  gl_Position = vec4(p / size * 2.0 - 1.0, 0.0, 1.0);
  v_seg = seg;
  // The engine keeps a particle's colour as half floats.
  v_col = vec4(unpackHalf2x16(packHalf2x16(col.rg)), unpackHalf2x16(packHalf2x16(col.ba)));
  v_geo = geo;
}`;

// pt_cover for a disc or a streak: a soft capsule, and under 2 px wide a
// streak is measured by the share of the pixel its width fills.
const FS = `#version 300 es
precision highp float;
flat in vec4 v_seg;
flat in vec4 v_col;
flat in vec2 v_geo;
out vec4 o;
void main() {
  vec2 q = gl_FragCoord.xy, head = v_seg.xy, tail = v_seg.zw;
  vec2 e = head - tail;
  float len2 = dot(e, e);
  float t = len2 > 0.0 ? clamp(dot(q - tail, e) / len2, 0.0, 1.0) : 0.0;
  float far = length(q - tail - e * t);
  float radius = v_geo.x;
  float cov = clamp((radius - far) / v_geo.y, 0.0, 1.0);
  if (radius < 1.0 && (tail.x != head.x || tail.y != head.y)) {
    float boxed = min(clamp(radius + 0.5 - far, 0.0, 1.0), 2.0 * radius);
    cov = boxed + (cov - boxed) * clamp(2.0 * radius - 1.0, 0.0, 1.0);
  }
  o = v_col * cov;
}`;

const kit = new WeakMap<GL, { prog: WebGLProgram; vao: WebGLVertexArrayObject; buf: WebGLBuffer; size: WebGLUniformLocation | null }>();

function setup(G: GL) {
  let k = kit.get(G);
  if (k) return k;
  const gl = G.gl;
  const p = G.program(FS, VS);
  const vao = gl.createVertexArray()!;
  const buf = gl.createBuffer()!;
  gl.bindVertexArray(vao);
  gl.bindBuffer(gl.ARRAY_BUFFER, buf);
  // Ten floats a particle: head and tail, colour, radius and edge.
  for (const [loc, n, off] of [[0, 4, 0], [1, 4, 16], [2, 2, 32]]) {
    gl.enableVertexAttribArray(loc);
    gl.vertexAttribPointer(loc, n, gl.FLOAT, false, 40, off);
    gl.vertexAttribDivisor(loc, 1);
  }
  gl.bindVertexArray(null);
  k = { prog: p.prog, vao, buf, size: p.loc.get("size") ?? null };
  kit.set(G, k);
  return k;
}

// The effect's picture at layer time t: the particles over a clear frame
// (Composite on original off), premultiplied, round(1080 * scale) square.
export function particulate(G: GL, P: Particulate, t: number, scale: number): Tex {
  const side = Math.round(1080 * scale);
  const out = G.take(side, side);
  // A dry frame only starts the program compiling.
  if (G.dry) {
    G.program(FS, VS);
    return out;
  }
  const data = particles(P, t, scale);
  const count = data.length / 10;
  if (count === 0) return out;
  const gl = G.gl;
  const k = setup(G);
  gl.bindBuffer(gl.ARRAY_BUFFER, k.buf);
  gl.bufferData(gl.ARRAY_BUFFER, data, gl.DYNAMIC_DRAW);
  gl.bindFramebuffer(gl.FRAMEBUFFER, out.fbo);
  gl.viewport(0, 0, side, side);
  gl.useProgram(k.prog);
  gl.uniform2f(k.size, side, side);
  gl.bindVertexArray(k.vao);
  // Premultiplied over, the compositor's Normal.
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  gl.drawArraysInstanced(gl.TRIANGLES, 0, 6, count);
  // GL.run sets its own program and vertex array; blending is the one state
  // it expects off. Reading state back would stall the GPU, so none is.
  gl.disable(gl.BLEND);
  gl.bindVertexArray(null);
  return out;
}

// Meteora, the comet: the colour fan (five noise rings, bent round a ball),
// the particles, the displacement and glows, and the star. 1780 by 1564.

import { GL, Tex } from "./gl";
import * as fx from "./fx";
import { Blend, drawLayer, layerMatrix, place, adjust, Affine } from "./comp";
import { at, Key, loopOut } from "./anim";
import { fillPath, flatten, starPath, drawStar } from "./shapes";
import { particulate, Particulate, STAR, RECT } from "./particles";
import { SRGB_GLSL as SRGB } from "./comp";

export const MW = 1780, MH = 1564;

function swap(G: GL, prev: Tex, next: Tex): Tex {
  if (next !== prev) G.give(prev);
  return next;
}

const B = (s: number, i: number): [number, number] => [s, i];
const T3 = 1 / 3;

// ---- Noise OG Animato: one ring of noise, 1800 square, 91 frames ----

const FADE_POLY = flatten([
  { pos: [498.6581041544241, 232.8559577302385] },
  { pos: [217.68495210144775, 572.3249824179621] },
  { pos: [687.3272073793751, 709.9760220803864] },
  { pos: [1182.714675698532, 515.5930521091813] },
  { pos: [906.0905541538503, 225.7123878758499] },
]);
const FADE_SY: Key[] = [
  { t: 0, v: 0, i: B(0, T3), o: B(31.282185652799093, 0.568776852499356) },
  { t: 7 / 30, v: 36.22332843563976, i: B(165.99247383375817, 0.38510762815226174), o: B(165.99247383375814, 0.06867217870039515) },
  { t: 3.9, v: 97.5776565798016, i: B(1.0535771090811863, 0.7876914395008339), o: B(0, T3) },
];
const FADE_OPACITY: Key[] = [{ t: 2.6, v: 100 }, { t: 91 / 30, v: 0 }];
const FADE_DIR: Key[] = [{ t: 0.4, v: 90 }, { t: 3.7, v: 76.36363636363632 }];
const IN_BLACK: Key[] = [
  { t: 0, v: -0.11818181818181817 },
  { t: 0.8, v: 0 },
  { t: 2.1, v: 0, i: B(0, T3), o: B(0, T3) },
  { t: 3.1, v: -0.0772727272727272, i: B(0, 0.8260795935708406), o: B(0, T3) },
];
const IN_WHITE: Key[] = [
  { t: 0, v: -0.1015361828290084 },
  { t: 29 / 30, v: 0.7277375007499673, i: B(0, T3), o: B(0, T3) },
  { t: 31 / 15, v: 0.7277375007499673, i: B(0, 0.33333333333333326), o: B(0, 1.0445026666567576) },
  { t: 101 / 30, v: 0.2556995509814819, i: B(0, 0.5597508335269319), o: B(0, T3) },
];
const GAMMA: Key[] = [
  { t: 0, v: 0.91613761752395 },
  { t: 0.5, v: 0.561592162978495, i: B(0, T3), o: B(0, T3) },
  { t: 28 / 15, v: 0.5970467084330393, i: B(0.047219054813106016, 0.26308558064370813), o: B(0.047219054813106134, 0.32723783017117763) },
  { t: 2.9, v: 1.0381818181818192, i: B(0, T3), o: B(0, T3) },
];

// Set matte reads the layer's own luma as it stands and its Colour blend
// leaves the grey as it was: the colour clamped, the alpha the same value.
const SELFMATTE = `uniform sampler2D src;
void main() { vec4 c = texelFetch(src, ivec2(gl_FragCoord.xy), 0); float v = clamp(dot(c.rgb, LUMA), 0.0, 1.0); o = vec4(min(c.rgb, vec3(1.0)), v); }`;

function noiseOG(G: GL, st: number, s: number, sa: number): Tex {
  const W = Math.round(1800 * s);
  // The matte: a red solid cut by a polygon, blurred far and waved, rising.
  const syv = at(FADE_SY, st);
  const fop = at(FADE_OPACITY, st) / 100;
  let matte: Tex | null = null;
  if (syv > 0 && fop > 0) {
    const FW = Math.round(1400 * sa);
    let f = fillPath(G, FADE_POLY, FW, FW, sa, [1, 0, 0, 1]);
    f = swap(G, f, fx.gaussian(G, f, 470.4545454545451 * sa, 0));
    f = swap(G, f, fx.waveWarp(G, f, { type: 7, height: 260.4545454545456 * sa, width: 120 * sa, direction: at(FADE_DIR, st), phase: 0, travel: st }));
    const m = layerMatrix({ ax: 696.2342799587565, ay: 5.926251097452109, px: 895.3442006762807, py: -58.12754409769332, sx: 123.63636363636364, sy: syv });
    matte = place(G, f, m, sa, s, W, W, fop);
    G.give(f);
  }
  // The noise: stretched Perlin, turbulently displaced, levelled hard.
  const NW = Math.round(1400 * s);
  let n = fx.fractal(G, NW, NW, {
    contrast: 108, brightness: -2, sx: 219.07272727272775 * s, sy: 1172.2409090909084 * s, ox: 960 * s, oy: st * 1440 * s,
    complexity: 2, subInfluence: 153.18181818181816, subScaling: 55, evolution: st * 230, seed: 2706137160,
  });
  n = swap(G, n, fx.turbulentDisplace(G, n, { amount: 18 * s, size: 608.8363636363634 * s, complexity: 2, ox: 960 * s, oy: 540 * s, evolution: st * 360, pinning: 1, seed: 537248240 }));
  n = swap(G, n, fx.levels(G, n, at(IN_BLACK, st), at(IN_WHITE, st), at(GAMMA, st), 0, 0.545454545454544));
  n = swap(G, n, fx.gaussian(G, n, 5.4545454545454675 * s, 1));
  // A one-pixel high-pass grows with the square of the pixel's size, so
  // on a smaller raster it is turned down to keep the full-size result.
  n = swap(G, n, fx.sharpen(G, n, 22.61363636363617 * Math.min(1, s * s), 1.4 * s));
  n = swap(G, n, fx.invert(G, n));
  n = swap(G, n, fx.levels(G, n, 0, 1.0136363636363637, 0.04545454545454536, 0, 1.2));
  n = swap(G, n, G.pass(SELFMATTE, n.w, n.h, { src: n }));
  let c = G.take(W, W);
  if (matte) {
    c = drawLayer(G, c, n, layerMatrix({ ax: 700, ay: 700, px: 900, py: 900, sx: 132.90909090909088, sy: 132.90909090909088 }), s, s, 1, Blend.Normal, true, matte);
    G.give(matte);
  }
  G.give(n);
  // Coordinate Polari: the whole comp bent into a ring.
  return swap(G, c, fx.polar(G, c));
}

// ---- Shockwave colorati: five rings, turned and tinted, added ----

const RINGS = [
  { off: 43 / 30, inp: 26 / 15, rot: 180, hue: 413.8469094000845 },
  { off: 1, inp: 13 / 10, rot: 245.36363636363632, hue: 190 },
  { off: 17 / 30, inp: 13 / 15, rot: 139.90909090909088, hue: 124.54545454545456 },
  { off: 2 / 15, inp: 13 / 30, rot: 69, hue: 270 },
  { off: -3 / 10, inp: 0, rot: 0, hue: 0 },
];
const TRI_A = [[1, 0, 0.005012420475931162], [0.4715539238590805, 0, 1], [0.025991061870924384, 1, 0]];
const TRI_B = [[0, 0.0308588876267626, 1], [0, 0.1984283914205512, 1], [0.8930065468965686, 1, 0]];

// ---- The rings, kept ----
//
// A ring is the same picture whenever its own time is the same, and every
// ring's time falls on the 30 fps grid between 0.3 and 3 s (each layer's
// offset is a whole number of frames, and loopOut keeps to the grid), so the
// 82 pictures a loop needs are drawn once each and kept, two 8-bit channels a
// pixel: the square root of the grey and the coverage.

const PACK = `uniform sampler2D src;
void main() { vec4 c = texelFetch(src, ivec2(gl_FragCoord.xy), 0); o = vec4(sqrt(clamp(unpremult(c).r, 0.0, 1.0)), clamp(c.a, 0.0, 1.0), 0.0, 1.0); }`;

export class RingCache {
  private map = new Map<number, Tex>();
  constructor(private G: GL, readonly s: number, readonly sa: number) {}

  // The ring at its own time st, drawing it first if it is not kept yet.
  get(st: number): Tex {
    const k = Math.round(st * 30);
    let t = this.map.get(k);
    if (!t) {
      const G = this.G;
      const ring = noiseOG(G, k / 30, this.s, this.sa);
      t = G.keep(ring.w, ring.h);
      G.run(PACK, t, { src: ring });
      G.give(ring);
      if (!G.dry) this.map.set(k, t);
    }
    return t;
  }

  // Draws up to n rings not yet kept, so the first loop does not stall.
  warm(n: number): boolean {
    for (let k = 9; k <= 90 && n > 0; k++) {
      if (!this.map.has(k)) {
        this.get(k / 30);
        n--;
      }
    }
    return this.map.size >= 82;
  }

  dispose() {
    for (const t of this.map.values()) this.G.drop(t);
    this.map.clear();
  }
}

// The five kept rings, each turned, toned (Tritone, then Hue and
// saturation's master hue) and added, in one pass.
const SHOCK = `uniform sampler2D r0, r1, r2, r3, r4; uniform int on[5]; uniform mat2 rot[5]; uniform float hue[5];
uniform vec3 triA[3], triB[3];
vec3 hsv2rgb(float h, float s, float v) {
  float hh = h / 60.0; float sec = floor(hh); float f = hh - sec;
  float p = v * (1.0 - s), q = v * (1.0 - s * f), t = v * (1.0 - s * (1.0 - f));
  int si = ((int(sec) % 6) + 6) % 6;
  if (si == 0) return vec3(v, t, p); if (si == 1) return vec3(q, v, p); if (si == 2) return vec3(p, v, t);
  if (si == 3) return vec3(p, q, v); if (si == 4) return vec3(t, p, v); return vec3(v, p, q);
}
vec3 turnHue(vec3 u, float dh) {
  float v = max(u.r, max(u.g, u.b)), mn = min(u.r, min(u.g, u.b)), ch = v - mn;
  float s = v > 0.0 ? clamp(ch / v, 0.0, 1.0) : 0.0;
  float h = 0.0;
  if (ch > 0.0) { float six = v == u.r ? (u.g - u.b) / ch : v == u.g ? (u.b - u.r) / ch + 2.0 : (u.r - u.g) / ch + 4.0; h = six * 60.0; if (h < 0.0) h += 360.0; }
  float tn = h + dh;
  return hsv2rgb(tn - floor(tn / 360.0) * 360.0, s, v);
}
vec4 ring(sampler2D r, int i) {
  vec2 n = vec2(size_of(r));
  vec2 q = rot[i] * (gl_FragCoord.xy - n * 0.5) + n * 0.5;
  // Bilinear on the stored pair, as the engine resamples the premultiplied
  // picture: rebuild it at the four taps first.
  vec2 f = q - 0.5; vec2 b = floor(f); vec2 t = f - b; ivec2 k = ivec2(b);
  vec4 acc = vec4(0.0);
  for (int j = 0; j < 4; j++) {
    ivec2 d = ivec2(j & 1, j >> 1);
    vec4 e = load_or_clear(r, k + d);
    float g = e.r * e.r;
    vec4 pm = vec4(vec3(g) * e.g, e.g);
    acc += pm * ((d.x == 1 ? t.x : 1.0 - t.x) * (d.y == 1 ? t.y : 1.0 - t.y));
  }
  return acc;
}
vec4 tone(vec4 c, int i) {
  vec3 u = unpremult(c);
  float tv = sqrt(max(dot(u, LUMA), 0.0)); float s = min(tv, 1.0);
  vec3 sh = i == 4 ? triB[0] : triA[0], mid = i == 4 ? triB[1] : triA[1], hi = i == 4 ? triB[2] : triA[2];
  vec3 lo = sh, up = mid; float x = s * 2.0;
  if (s >= 0.5) { lo = mid; up = hi; x = s * 2.0 - 1.0; }
  vec3 v = (lo + (up - lo) * x) * max(tv, 1.0);
  if (hue[i] != 0.0) v = turnHue(v, hue[i]);
  return vec4(v * c.a, c.a);
}
void main() {
  vec4 acc = vec4(0.0);
  for (int i = 4; i >= 0; i--) {
    if (on[i] == 0) continue;
    vec4 c = i == 0 ? ring(r0, 0) : i == 1 ? ring(r1, 1) : i == 2 ? ring(r2, 2) : i == 3 ? ring(r3, 3) : ring(r4, 4);
    c = tone(c, i);
    acc = vec4(acc.rgb + c.rgb, c.a + acc.a * (1.0 - c.a));
  }
  o = acc;
}`;

let cache: RingCache | null = null;

export function ringCache(G: GL, s: number, sa: number): RingCache {
  if (!cache || cache.s !== s || cache.sa !== sa) {
    cache?.dispose();
    cache = new RingCache(G, s, sa);
  }
  return cache;
}

function shockwave(G: GL, t: number, s: number, sa: number): Tex {
  const rc = ringCache(G, s, sa);
  const W = Math.round(1800 * s);
  const on: number[] = [], rot: number[] = [], hue: number[] = [];
  const tex: Record<string, Tex> = {};
  RINGS.forEach((r, i) => {
    const live = t >= r.inp && t < 169 / 15;
    on.push(live ? 1 : 0);
    // The layer turns the ring clockwise; the pass reads back through it.
    const a = (-r.rot * Math.PI) / 180;
    rot.push(Math.cos(a), Math.sin(a), -Math.sin(a), Math.cos(a));
    hue.push(r.hue);
    const st = Math.min(Math.max(loopOut(t - r.off, 0.3, 3.2), 0), 3.0);
    tex["r" + i] = rc.get(live ? st : 0.3);
  });
  return G.pass(SHOCK, W, W, { ...tex, on, rot, hue, triA: TRI_A.flat(), triB: TRI_B.flat() });
}

export const noiseOGDebug = (G: GL, t: number) => noiseOG(G, t, 1, 1);
export const shockDebug = (G: GL, t: number) => shockwave(G, t, 1, 0.25);

// ---- Shockwave colorati Loop finale: the rings round a ball, three times ----

const ROT_Z: Key[] = [
  { t: 0, v: 138.6363636363635, i: B(0, T3), o: B(0, T3) },
  { t: 137 / 30, v: 206.81818181818176, i: B(0, T3), o: B(0, T3) },
  { t: 9, v: 148.6363636363635, i: B(0, T3), o: B(0, T3) },
];
const ROT_Y: Key[] = [{ t: 0, v: 63.636363636363626 }, { t: 9, v: 114.5454545454545 }];
const CORE_MASK = flatten([
  { pos: [654.0364289933832, 1905.8380395556935] },
  { pos: [804.4311356931546, 2005.1610429257103] },
  { pos: [996.1075240921888, 1988.0688809028666] },
  { pos: [1138.6692780936955, 1887.380473118575] },
  { pos: [903.1593664687479, 1770.3370892657376], tin: [118.41656017602918, -0.32731397804104745], tout: [-64.93811364491921, 0.17949476215153481] },
]);
const FAN_MESH = {
  r0c0_x: -21.274886404825565, r0c0_y: -13.990700621711854, r0c0_hx: 31.161174207161896, r0c0_hy: -3.378914196266654, r0c0_vx: 6.775067750677515, r0c0_vy: 33.57530003871467,
  r0c1_x: 116.39117957638554, r0c1_y: -22.160969445069846,
  r1c0_x: 44.91413127278341, r1c0_y: 90.43448262949849, r1c0_hx: 6.64866229918448, r1c0_hy: 13.733521965353745, r1c0_vx: 5.110754393500834, r1c0_vy: 10.191237536382346,
  r1c1_x: 55.96952826594694, r1c1_y: 89.02537691657187, r1c1_hx: 8.894865934464669, r1c1_hy: -19.134247621772246, r1c1_vx: -8.495743501879318, r1c1_vy: 18.46116134412945,
};
const FAN = layerMatrix({ ax: 900, ay: 900, px: 895, py: 595.4102866623618, sx: 74.5454545454545, sy: 74.5454545454545 });

const MASKED = `uniform sampler2D src; uniform sampler2D m;
void main() { ivec2 xy = ivec2(gl_FragCoord.xy); o = texelFetch(src, xy, 0) * texelFetch(m, xy, 0).r; }`;
let coreMask: Tex | null = null;

// Hue and saturation on the master (hue 0) as fx_huesat.wgsl does it.
const HSV = `
vec3 hsv2rgb(float h, float s, float v) {
  float hh = h / 60.0; float sec = floor(hh); float f = hh - sec;
  float p = v * (1.0 - s), q = v * (1.0 - s * f), t = v * (1.0 - s * (1.0 - f));
  int si = ((int(sec) % 6) + 6) % 6;
  if (si == 0) return vec3(v, t, p); if (si == 1) return vec3(q, v, p); if (si == 2) return vec3(p, v, t);
  if (si == 3) return vec3(p, q, v); if (si == 4) return vec3(t, p, v); return vec3(v, p, q);
}
vec3 huesat(vec3 u, float ds, float dl) {
  float v = max(u.r, max(u.g, u.b)), mn = min(u.r, min(u.g, u.b)), ch = v - mn;
  float s = v > 0.0 ? clamp(ch / v, 0.0, 1.0) : 0.0;
  float h = 0.0;
  if (ch > 0.0) { float six = v == u.r ? (u.g - u.b) / ch : v == u.g ? (u.b - u.r) / ch + 2.0 : (u.r - u.g) / ch + 4.0; h = six * 60.0; if (h < 0.0) h += 360.0; }
  return hsv2rgb(h, clamp(s * (1.0 + ds / 100.0), 0.0, 1.0), max(v * (1.0 + dl / 100.0), 0.0));
}`;

// Hue and saturation (+5.45 saturation, +77.27 lightness), then Vibrancy 129.
const PLAIN = `${HSV}
uniform sampler2D src;
void main() {
  vec4 c = texelFetch(src, ivec2(gl_FragCoord.xy), 0);
  vec3 u = huesat(unpremult(c), 5.454545454545496, 77.27272727272731);
  float l = dot(u, LUMA); float mx = max(max(u.r, u.g), u.b), mn = min(min(u.r, u.g), u.b);
  float sat = mx > 0.0 ? clamp((mx - mn) / mx, 0.0, 1.0) : 0.0;
  u = max(vec3(l) + (u - vec3(l)) * (1.0 + 1.29 * (1.0 - sat)), vec3(0.0));
  o = vec4(u * c.a, c.a);
}`;

// Hue and saturation (grey, +70.9 lightness), Contrast 173.6, Exposure
// +2.55 stops, and Fill white in Multiply, which scales by the coverage.
const CORE = `${HSV}
uniform sampler2D src;
void main() {
  vec4 c = texelFetch(src, ivec2(gl_FragCoord.xy), 0);
  vec3 u = huesat(unpremult(c), -100.0, 70.90909090909093);
  u = (u - 0.5) * 1.7363636363636363 + 0.5;
  vec3 p = u * c.a * exp2(2.5454545454545436);
  o = vec4(p * c.a, c.a);
}`;

export function loopFinale(G: GL, t: number, s: number, sa: number, coreOnly = false, sr = s): Tex {
  // The rings and everything done to them are drawn at sr, the comp at s.
  const rings = shockwave(G, t, sr, sa);
  const sph = fx.sphere(G, rings, {
    rx: 75, ry: at(ROT_Y, t), rz: at(ROT_Z, t), radius: 800, offsetX: 50, offsetY: 70,
    lightIntensity: 120, lightHeight: 100, lightDirection: -85, ambient: 10, diffuse: 100, specular: 10, roughness: 1,
  }, sr);
  G.give(rings);
  // The ball's foot pinched to a point and its top spread: the fan.
  const fan = fx.meshWarp(G, sph, 1, 1, 10, FAN_MESH);
  G.give(sph);
  const wave = fx.waveWarp(G, fan, { type: 0, height: 17 * sr, width: 230 * sr, direction: 90, phase: 0, travel: t });
  G.give(fan);
  // The two plain copies (lightened, a little more vivid) and the core
  // (white, hard and bright), each one pass of the effects in their stacks.
  const plain = G.pass(PLAIN, wave.w, wave.h, { src: wave });
  let core = G.pass(CORE, wave.w, wave.h, { src: wave });
  G.give(wave);
  core = swap(G, core, fx.gaussian(G, core, 15 * sr, 0));
  // Kept to the foot by a soft mask, which never changes.
  // A dry frame's mask has nothing in it, so it is not kept.
  let mask = coreMask;
  if (!mask || mask.w !== core.w) {
    const m = fillPath(G, CORE_MASK, core.w, core.h, sr, [1, 1, 1, 1], 434.54545454545456);
    mask = G.keep(core.w, core.h);
    G.run(`uniform sampler2D src; void main() { o = vec4(texelFetch(src, ivec2(gl_FragCoord.xy), 0).a, 0.0, 0.0, 1.0); }`, mask, { src: m });
    G.give(m);
    if (!G.dry) {
      if (coreMask) G.drop(coreMask);
      coreMask = mask;
    }
  }
  core = swap(G, core, G.pass(MASKED, core.w, core.h, { src: core, m: mask }));
  if (coreOnly) {
    G.give(plain);
    core = swap(G, core, fx.exposure(G, core, -4));
    const only = drawLayer(G, G.take(Math.round(MW * s), Math.round(MH * s)), core, FAN, sr, s, 1, Blend.Normal);
    G.give(core);
    return only;
  }
  let c = G.take(Math.round(MW * s), Math.round(MH * s));
  c = drawLayer(G, c, plain, FAN, sr, s, 1, Blend.Normal);
  c = drawLayer(G, c, plain, FAN, sr, s, 1, Blend.Normal);
  G.give(plain);
  c = drawLayer(G, c, core, FAN, sr, s, 1, Blend.Normal);
  G.give(core);
  return c;
}

// The moments Time loop shows at layer time lt (time_loop.rs moments()):
// Crossfade, from Start 1 for Duration 8, fading in over `fade`.
export function loopMoments(lt: number, fade: number, smooth: boolean): { now: number; next?: number; share: number } {
  const d = 8;
  const tau = (((lt - 1) % d) + d) % d;
  if (tau >= fade) return { now: 1 + tau, share: 0 };
  const x = tau / fade;
  const into = smooth ? x * x * (3 - 2 * x) : x;
  return { now: 1 + tau, next: 1 + tau + d, share: 1 - into };
}

// ---- stella precomp: the star ----

const STAR_POLY = starPath();
const STAR_BOX = 113.2273;

export function star(G: GL, lt: number, s: number): { tex: Tex; m: Affine; ss: number } {
  const ss = 1.8363636363636357 * s;
  const N = Math.max(8, Math.round(STAR_BOX * ss));
  // The star layer's Hue and saturation is driven at 270 degrees a second.
  let fill = drawStar(G, STAR_POLY, N, N / STAR_BOX, lt * 270);
  // DisplaceX by its own brightness, half a pixel up or down: it splits
  // the stroke from the fill along the flatter edges.
  fill = swap(G, fill, fx.displaceX(G, fill, fill, { mode: 0, offset: -5.4545454545452685, tx: 0, ty: 0.5 }, N / STAR_BOX));
  const m = layerMatrix({ ax: 57.363636363636374, ay: 57.363636363636374, px: 891.7500000000001, py: 1156.3045180940908, sx: 183.63636363636357, sy: 183.63636363636357, rot: lt * 180 });
  return { tex: fill, m, ss: N / STAR_BOX };
}

// ---- The two particle layers ----


const PART_MESH: Record<string, number> = {"r4c1_x":48.835667571302075,"r4c1_y":100,"r4c2_x":52.36131500460455,"r4c2_y":100.09448756837986,"r4c0_x":42.80786577343245,"r4c0_y":100.23855287013184,"r3c0_x":12.04441491065694,"r3c0_y":76.69633718074886,"r3c0_vx":8.587903324745433,"r3c0_vy":8.810439073596939,"r4c0_vx":11.593950690217888,"r4c0_vy":5.309476519796007,"r3c1_vx":5.967122551278791,"r3c1_vy":8.364412404442021,"r3c2_vx":-5.5915601521774505,"r3c2_vy":8.726225226944052,"r3c2_x":72.12382963102448,"r3c2_y":76.29552319533627,"r3c1_x":28.547212185319175,"r3c1_y":76.27479259826599,"r2c1_x":12.156849696936478,"r2c1_y":49.07314942214017,"r2c1_vx":4.532504532504522,"r2c1_vy":7.617674722937878,"r2c2_x":83.60345406700294,"r2c2_y":50.42238393492872,"r2c3_x":108.8336850697297,"r2c3_y":48.12049253835537,"r2c2_vx":-2.8192611924669677,"r2c2_vy":7.205628856346564,"r1c2_x":96.57003457658566,"r1c2_y":24.24819701534215,"r0c3_x":126.87695670151811,"r0c3_y":-1.3156552231512397,"r0c2_x":109.72860778386323,"r0c2_y":-1.057980813087056,"r1c2_vx":-4.134916415618164,"r1c2_vy":8.333333333333336,"r1c3_x":117.85532088562395,"r1c3_y":23.30844328451984,"r1c3_vx":-3.3831134309603073,"r1c3_vy":8.709234825662257,"r2c3_vx":-2.819261192466911,"r2c3_vy":8.333333333333343,"r1c0_x":-19.170976108775157,"r1c0_y":22.932541792190907,"r2c0_x":-7.705980592742945,"r2c0_y":49.4361477615066,"r2c0_vx":6.578276115756189,"r2c0_vy":7.957431841004414,"r0c0_x":-25.145295845932775,"r0c0_y":-1.125908769220869,"r0c1_x":-4.028162444034188,"r0c1_y":-0.3753029230736194,"r1c1_x":1.1256604411341573,"r1c1_y":24.624697076926374,"r1c1_vx":2.631310446302474,"r1c1_vy":8.333333333333336,"r4c1_vx":7.341633015803673,"r4c1_vy":5.55505943521662,"r4c2_vx":-5.440311417844576,"r4c2_vy":4.934489045663838,"r1c0_vx":3.590263446894289,"r1c0_vy":8.333333333333332,"r0c2_vx":-2.5343036095724187,"r0c2_vy":8.333333333333332,"r4c3_x":58.40205490096958,"r4c3_y":100,"r3c3_x":89.54332052923601,"r3c3_y":77.01158095894938,"r3c3_vx":-5.809266372646647,"r3c3_vy":7.171480058804008,"r4c3_vx":-7.908297955061833,"r4c3_vy":3.3164619809241884,"r4c1_hx":10.53230404900345,"r4c1_hy":0.11576141242153426};

// After the loop: Gradient over the whole frame, dissolved in by the layer's
// own alpha; Colorama (Hue cycle) with the layer as its second input, so the
// phase is twice the intensity; and for the star's sparks a hue shift.
const PART_CHAIN = `${SRGB}
uniform sampler2D src; uniform float s; uniform float shift; uniform int hue; uniform mat3 hm;
vec3 hue6(float x) {
  float q = x * 6.0; int i = clamp(int(floor(q)), 0, 5); float f = q - floor(q);
  vec3 c[7] = vec3[7](vec3(1,0,0), vec3(1,1,0), vec3(0,1,0), vec3(0,1,1), vec3(0,0,1), vec3(1,0,1), vec3(1,0,0));
  return mix(c[i], c[i + 1], clamp(f, 0.0, 1.0));
}
void main() {
  vec4 h = texelFetch(src, ivec2(gl_FragCoord.xy), 0);
  vec2 p = gl_FragCoord.xy / s;
  vec2 a0 = vec2(553.507591324742, -3.1666633793989263), ax = vec2(565.5202240153155, 940.130296399443) - a0;
  float t = clamp(dot(p - a0, ax) / dot(ax, ax), 0.0, 1.0);
  vec3 g = mix(vec3(1.0, 0.7115016607155928, 0.0), vec3(1.0, 0.013906217892292507, 0.0032169844212261225), t);
  float k = clamp(h.a, 0.0, 1.0);
  h = h * (1.0 - k) + vec4(g, 1.0) * k;
  if (h.a > 0.0) {
    // Measured against the engine: the phase reads the colour as it is held,
    // not divided by alpha.
    vec3 c = enc(h.rgb);
    float ph = 2.0 * dot(c, vec3(0.299, 0.587, 0.114));
    float x = fract(1.0 - fract(ph + shift / 360.0));
    vec4 ch = vec4(dec(hue6(x)) * h.a, h.a);
    h = ch + h * (1.0 - ch.a);
  }
  if (hue == 1) h.rgb = hm * h.rgb;
  o = h;
}`;

function hueMatrix(angle: number): number[] {
  const r = (angle * Math.PI) / 180, sn = Math.sin(r), cs = Math.cos(r);
  const [lr, lg, lb] = [0.2126, 0.7152, 0.0722];
  const m = [
    lr + cs * (1 - lr) - sn * lr, lg - cs * lg - sn * lg, lb - cs * lb + sn * (1 - lb),
    lr - cs * lr + sn * 0.143, lg + cs * (1 - lg) + sn * 0.14, lb - cs * lb - sn * 0.283,
    lr - cs * lr - sn * (1 - lr), lg - cs * lg + sn * lg, lb + cs * (1 - lb) + sn * lb,
  ];
  return [m[0], m[3], m[6], m[1], m[4], m[7], m[2], m[5], m[8]];
}
const HUE_M20 = hueMatrix(-20);
const PART_XFORM = layerMatrix({ ax: 540, ay: 540, px: 890.0000000000002, py: 715.8828967642573 });

// One particle layer at layer time lt, on its own 1080 raster.
function particleLayer(G: GL, P: Particulate, lt: number, s: number, star: boolean): Tex {
  const frame = (at: number) => {
    const raw = particulate(G, P, at, s);
    return swap(G, raw, fx.meshWarp(G, raw, 4, 3, 8, PART_MESH));
  };
  const mo = loopMoments(lt, 2, true);
  let pic = frame(mo.now);
  if (mo.next !== undefined && mo.share > 0) {
    const nx = frame(mo.next);
    pic = swap(G, pic, fx.mixTex(G, pic, nx, mo.share));
    G.give(nx);
  }
  const shift = (2160 * Math.min(Math.max(lt, 0), 239 / 30)) / (239 / 30);
  return swap(G, pic, G.pass(PART_CHAIN, pic.w, pic.h, { src: pic, s, shift, hue: star ? 1 : 0, hm: HUE_M20 }));
}

export function particleDebug(G: GL, t: number, star: boolean): Tex {
  const p = particleLayer(G, star ? STAR : RECT, t, 1, star);
  const c = drawLayer(G, G.take(MW, MH), p, PART_XFORM, 1, 1, 1, Blend.Normal, true);
  G.give(p);
  return c;
}

// ---- Meteora ----

export interface MeteoraOpts {
  rings?: number;
  starOnly?: boolean;
  particles?: boolean;
  particleScale?: number;
}

const LAYER_IN_METEORA: Affine = [1, 0, 0, 1, 0, 0];

export function meteora(G: GL, t: number, s: number, sa: number, opts: MeteoraOpts = {}): Tex {
  const W = Math.round(MW * s), H = Math.round(MH * s);
  // The fan, looped: the comp at the loop's moments, crossfaded.
  const mo = loopMoments(t, 1.5, false);
  let fan = loopFinale(G, mo.now, s, sa, false, opts.rings ?? s);
  if (mo.next !== undefined && mo.share > 0) {
    const nx = loopFinale(G, mo.next, s, sa, false, opts.rings ?? s);
    fan = swap(G, fan, fx.mixTex(G, fan, nx, mo.share));
    G.give(nx);
  }
  let c = G.take(W, H);
  if (!opts.starOnly) c = drawLayer(G, c, fan, LAYER_IN_METEORA, s, s, 1, Blend.Normal);
  // The particles keep straight alpha, as a solid's picture does.
  if (opts.particles !== false && !opts.starOnly) {
    const ps = Math.min(s, opts.particleScale ?? 1);
    for (const [P, isStar] of [[RECT, false], [STAR, true]] as const) {
      const p = particleLayer(G, P, t, ps, isStar);
      c = drawLayer(G, c, p, PART_XFORM, ps, s, 1, Blend.Normal, true);
      G.give(p);
    }
  }
  // DisplaceX: the picture pushed up by its own brightness, then two glows.
  let d = fx.displaceX(G, c, c, { mode: 1, offset: 84, tx: 0, ty: -75 }, s);
  d = swap(G, d, fx.glow(G, d, { threshold: 0.1454545454545484, knee: 0.24545454545454556, radius: 92.18181818181819 * s, chromatic: 12.72727272727272, intensity: 0.4545454545454581 }));
  d = swap(G, d, fx.glow(G, d, { threshold: 0.04, knee: 0.5, radius: 65.81818181818181 * s, chromatic: 0, intensity: 0.3636363636363628 }));
  c = opts.starOnly ? swap(G, d, c) : adjust(G, c, d, 1);
  // The star, in its precomp, pushed by the fan below it and glowing.
  const st = star(G, t, s);
  let sp = G.take(W, H);
  sp = drawLayer(G, sp, st.tex, st.m, st.ss, s, 1, Blend.Normal, true);
  G.give(st.tex);
  const map = G.take(W, H);
  const shifted = drawLayer(G, map, fan, layerMatrix({ ax: 890, ay: 782, px: 890, py: 885.6363636363674 }), s, s, 1, Blend.Normal);
  G.give(fan);
  sp = swap(G, sp, fx.displaceX(G, sp, shifted, { mode: 1, offset: 40.36363636363643, tx: 16, ty: -30 }, s));
  G.give(shifted);
  sp = swap(G, sp, fx.glow(G, sp, { threshold: 0.07272727272727586, knee: 0.24545454545454556, radius: 59.45454545454547 * s, chromatic: 12.72727272727272, intensity: 0.08 }));
  c = drawLayer(G, c, sp, layerMatrix({ ax: 890, ay: 782, px: 873.6363636363642, py: 809.2727272727284 }), s, s, 1, Blend.Normal);
  G.give(sp);
  return c;
}

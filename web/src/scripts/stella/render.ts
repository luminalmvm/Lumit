// Stella, the project, drawn live: each composition of stella.lum as a
// function of time and of the raster scale it is drawn at, built from the
// engine's own effects (fx.ts) and compositing rules (comp.ts). Times are in
// seconds; pictures are premultiplied linear light with row 0 at the top.

import { GL, Tex } from "./gl";
import * as fx from "./fx";
import { Blend, drawLayer, layerMatrix, Affine, adjust, fxBlend, rasterInverse, SRGB_GLSL } from "./comp";
import { at, Key, loopOut } from "./anim";
import { shakeAffine, SHAKE_GLSL } from "./shake";
import { meteora, loopFinale, noiseOGDebug, shockDebug, particleDebug, ringCache } from "./meteora";

// The parts of RENDER the harness can ask for, to check one stage at a time.
export type Stage = "tex" | "bg" | "nopost" | "full";

const SOLID_LAYER = true;

// ---- MAIN BG TEXTURE: blue streaks and coloured glints, 1300 square ----

const CURVE_CC = fx.curveTable([[0, 0], [0.044242423, 0.044242423], [0.46848485, 0.74727273], [0.85636365, 1]]);

// Drawn at sx across and sy down: the field is long and the CC blurs it
// across, so it can be drawn narrower than it is tall.
function mainBgTexture(G: GL, t: number, sx: number, sy: number): Tex {
  const W = Math.round(1300 * sx), H = Math.round(1300 * sy);
  const noise = (contrast: number, ox: number, complexity: number) =>
    fx.fractal(G, W, H, {
      contrast,
      brightness: 112.72727272727263,
      sx: 1217.672727272728 * sx,
      sy: 36.827272727272785 * sy,
      ox: ox * sx,
      oy: 540 * sy,
      complexity,
      subInfluence: 79.54545454545452,
      subScaling: 71.40909090909086,
      evolution: t * 900,
      seed: 4054336565,
    });
  // Linee Blu: the noise keyed at mid grey, tinted deep blue, with a glow.
  let blu = noise(483.6363636363636, 1431.2727272727266, 6);
  blu = swap(G, blu, fx.linearKey(G, blu, [0.4910208498478356, 0.4910208498478356, 0.4910208498478356], 22.727272727272705));
  blu = swap(G, blu, fx.tint(G, blu, [0, 0, 0], [0, 0.0054966698753320786, 0.21855629212938868]));
  blu = swap(G, blu, fx.glow(G, blu, { threshold: 0.036363636363636216, knee: 0.5, radius: 23.636363636363626 * sx, ry: 23.636363636363626 * sy, chromatic: 0, intensity: 1 }));
  // Highlights: the same field, far harder, keyed at black and coloured by Colorama.
  let hi = noise(2321.818181818167, t * 1700, 10);
  hi = swap(G, hi, fx.linearKey(G, hi, [0, 0, 0], 22.727272727272705));
  hi = swap(G, hi, fx.colorama(G, hi, t * 400));
  let c = G.take(W, H);
  const I: Affine = [1, 0, 0, 1, 0, 0];
  c = drawLayer(G, c, blu, I, 1, 1, 1, Blend.Normal, SOLID_LAYER);
  G.give(blu);
  c = drawLayer(G, c, hi, I, 1, 1, 1, Blend.Normal, SOLID_LAYER);
  G.give(hi);
  // CC: the curve, then a 200 px streak across.
  c = swap(G, c, fx.curves(G, c, CURVE_CC));
  c = swap(G, c, fx.dirBlur(G, c, 200 * sx, 0, 1));
  return c;
}

// Returns `next`, giving back `prev` when the effect made a new picture.
function swap(G: GL, prev: Tex, next: Tex): Tex {
  if (next !== prev) G.give(prev);
  return next;
}

// ---- RENDER ----

// The rays enlarged, the texture over them in Vivid light at 20 per cent
// (composite.wgsl's Vivid light, on encoded values), then the Vignette.
const BGFINAL = `${SRGB_GLSL}
uniform sampler2D rays; uniform sampler2D bg; uniform mat3 inv; uniform float s;
float burn(float x, float d) { return d >= 1.0 ? 1.0 : x <= 0.0 ? 0.0 : 1.0 - min((1.0 - d) / max(x, 1e-6), 1.0); }
float dodge(float x, float d) { return d <= 0.0 ? 0.0 : x >= 1.0 ? 1.0 : min(d / max(1.0 - x, 1e-6), 1.0); }
float vivid(float a, float d) { return a <= 0.5 ? burn(2.0 * a, d) : dodge(2.0 * a - 1.0, d); }
void main() {
  vec4 d = texture(rays, gl_FragCoord.xy / (s * 1300.0));
  vec4 t = bilinear_clear(bg, (inv * vec3(gl_FragCoord.xy, 1.0)).xy);
  float a = t.a * 0.2;
  vec3 S = enc(t.rgb / max(t.a, 1e-6)), D = enc(clamp(d.rgb, 0.0, 1.0));
  vec3 b = dec(vec3(vivid(S.r, D.r), vivid(S.g, D.g), vivid(S.b, D.b)));
  vec4 c = vec4(mix(d.rgb, b, a), a + d.a * (1.0 - a));
  vec2 p = gl_FragCoord.xy / s;
  float r = 617.4336885060078 - length(p - vec2(657.1616089322139, 643.3688506007708));
  float cov = floor(clamp(0.5 + r / 200.0, 0.0, 1.0) * 255.0 + 0.5) / 255.0;
  o = c * (1.0 - (1.0 - cov) * 0.68);
}`;

const BGTEX = layerMatrix({ ax: 650, ay: 650, px: 650, py: 650, sx: 280, sy: 155, rot: -35 });

// Zoom fix: the Transform effect at 102 per cent about the centre.
const ZOOM = `uniform sampler2D src; uniform float k; uniform vec2 centre;
void main() { o = bilinear_clear(src, centre + (gl_FragCoord.xy - centre) * k); }`;

// ---- BG DISPLACEMENT fix: the map DisplaceX 2 reads ----

const CURVE_DISP = fx.curveTable([[0, 0], [0.03818182, 0.14727272], [0.46848485, 0.74727273], [0.85636365, 1]]);
const DISPTEX = layerMatrix({ ax: 650, ay: 650, px: 650, py: 650, sx: 309.4679694176519, sy: 142.35759177072873, rot: -35 });

function displacementBg(G: GL, t: number, s: number): Tex {
  const W = Math.round(1300 * s);
  const solid = (brightness: number, sy: number, seed: number) => {
    let n = fx.fractal(G, W, W, {
      contrast: 5012.727272727256, brightness, sx: 290.863636363638 * s, sy: sy * s, ox: t * 800 * s, oy: 540 * s,
      complexity: 10, subInfluence: 64.54545454545456, subScaling: 22.27272727272734, evolution: t * 105, seed,
    });
    return swap(G, n, fx.linearKey(G, n, [0, 0, 0], 22.727272727272705));
  };
  const I: Affine = [1, 0, 0, 1, 0, 0];
  let c = G.take(W, W);
  const a = solid(-510.90909090909093, 291.24545454545336, 4054336577);
  c = drawLayer(G, c, a, I, s, s, 1, Blend.Normal, SOLID_LAYER);
  G.give(a);
  const b = solid(-158.18181818181864, 127.6909090909083, 4054336582);
  c = drawLayer(G, c, b, I, s, s, 1, Blend.Normal, SOLID_LAYER);
  G.give(b);
  c = swap(G, c, fx.curves(G, c, CURVE_DISP));
  c = swap(G, c, fx.dirBlur(G, c, 200 * s, 0, 1));
  c = swap(G, c, fx.gaussian(G, c, 12 * s, 1));
  c = swap(G, c, fx.exposure(G, c, 1.9090909090909092));
  let out = G.take(W, W);
  out = drawLayer(G, out, c, DISPTEX, s, s, 1, Blend.Normal);
  G.give(c);
  return out;
}

const METEORA = layerMatrix({ ax: 890, ay: 782, px: 763.7365720279423, py: 590.237775360928, sx: 130.90909090909082, sy: 130.90909090909082, rot: 50 });

// How finely each part is drawn, as a share of the RENDER raster scale (or a
// cap in comp scale): the soft parts need far fewer pixels than the picture.
export interface Quality {
  bgx: number;
  rays: number;
  met: number;
  metMax: number;
  rings: number;
  matte: number;
  disp: number;
}

export const EXACT: Quality = { bgx: 1, rays: 1, met: 1, metMax: 4, rings: 4, matte: 0.25, disp: 1 };
export const FAST: Quality = { bgx: 0.125, rays: 0.25, met: 0.6, metMax: 0.6, rings: 0.4, matte: 0.2, disp: 0.25 };

export class Stella {
  G: GL;
  q: Quality = FAST;
  constructor(gl: WebGL2RenderingContext) {
    this.G = new GL(gl);
  }

  // Meteora's raster scale, the rings' and the rings' matte's, for a RENDER
  // raster at scale s.
  scales(s: number): [number, number, number] {
    const sm = Math.min(s * this.q.met, this.q.metMax);
    return [sm, Math.min(sm, this.q.rings), Math.min(sm, this.q.matte)];
  }

  // Draws up to n of the rings a RENDER of `size` pixels needs; true once
  // every one is kept.
  warm(size: number, n: number): boolean {
    const [, rs, ms] = this.scales(size / 1300);
    const done = ringCache(this.G, rs, ms).warm(n);
    this.G.endFrame();
    return done;
  }

  // RENDER at time t on a square raster of `size` pixels.
  render(t: number, size: number, stage: Stage = "full"): Tex {
    const G = this.G;
    const s = size / 1300;
    let c = G.take(size, size, false);
    G.run(`void main() { o = vec4(0.0, 0.0, 0.0, 1.0); }`, c, {});
    const Q = this.q;
    const bx = s * Q.bgx;
    const bg = mainBgTexture(G, t, bx, s);
    if (stage === "tex") {
      c = drawLayer(G, c, bg, BGTEX, [bx, s], s, 0.4, Blend.Normal);
      G.give(bg);
      return c;
    }
    // The texture at 40 per cent and the two Radial Blurs. The second
    // replaces the picture with its own rays, so all three are drawn on a
    // smaller raster, where the rays cost far less, and only then enlarged.
    const sr = s * Q.rays;
    const R = Math.round(1300 * sr);
    let low = G.take(R, R, false);
    G.run(`void main() { o = vec4(0.0, 0.0, 0.0, 1.0); }`, low, {});
    low = drawLayer(G, low, bg, BGTEX, [bx, s], sr, 0.4, Blend.Normal);
    // Radial Blur 1: rays from the centre, kept where they are lighter.
    let r = fx.radialBlur(G, low, { amount: 331.81818181818187 * sr, cx: 650 * sr, cy: 650 * sr, type: 2, edge: 1, taps: Math.ceil(331.81818181818187 * sr) });
    low = adjust(G, low, fxBlend(G, low, r, 7, 1), 1);
    // Radial Blur 2: shorter rays, replacing the picture (its Lighten blend
    // is a layer blend, which an adjustment layer does not use).
    r = fx.radialBlur(G, low, { amount: 200 * sr, cx: 650 * sr, cy: 650 * sr, type: 2, edge: 1 });
    G.give(low);
    G.give(c);
    // Enlarged, with the texture again in Vivid light at 20 per cent for
    // detail, and the Vignette (black through an inverted feathered circle
    // at 68 per cent), in one pass.
    c = G.pass(BGFINAL, size, size, { rays: r, bg, inv: rasterInverse(BGTEX, [bx, s], s), s });
    G.give(r);
    G.give(bg);
    if (stage === "bg") return c;
    // Meteora, turned 50 degrees and enlarged.
    const [sm, rs, ms] = this.scales(s);
    const met = meteora(G, t, sm, ms, { rings: rs, particleScale: sm });
    c = drawLayer(G, c, met, METEORA, sm, s, 1, Blend.Normal);
    G.give(met);
    if (stage === "nopost") return c;
    // DisplaceX 2: four pixels each way by the hidden displacement texture,
    // which is soft enough to be drawn small and enlarged.
    const sd = s * Q.disp;
    const map = displacementBg(G, t, sd);
    c = swap(G, c, fx.displaceX(G, c, map, { mode: 0, offset: 0, gamma: 1.7199999999999989, tx: 4, ty: 4 }, s));
    G.give(map);
    // Wave warp fake texture, a fine sideways ripple at 25 per cent.
    c = adjust(G, c, fx.waveWarp(G, c, { type: 0, height: 8 * s, width: 4 * s, direction: 0, phase: 0, travel: t }), 0.25);
    c = swap(G, c, fx.chromatic(G, c, 11 * s));
    // Dithering in Screen at 58 per cent.
    c = swap(G, c, fxBlend(G, c, fx.dither(G, c, s, 3), 8, 0.5818181818181819));
    const sh = shakeAffine(t);
    c = swap(G, c, G.pass(SHAKE_GLSL, c.w, c.h, { src: c, m: sh.m, off: sh.off, scale: s }));
    c = swap(G, c, G.pass(ZOOM, c.w, c.h, { src: c, k: 1 / 1.02, centre: [650 * s, 650 * s] }));
    return c;
  }

  // RENDER at time t on a square of `size` pixels, and the part of it at
  // [x, y, w, h] (comp pixels) drawn over the whole canvas.
  // The last frame is kept, so a canvas that changes shape mid-frame is
  // drawn again from it with only the crop redone.
  drawHero(t: number, size: number, crop: number[], cw: number, ch: number) {
    const G = this.G;
    let c: Tex;
    if (G.dry) c = this.render(t, size);
    else {
      if (!this.held || this.heldT !== t || this.held.w !== size) {
        if (this.held) G.release(this.held);
        this.held = this.render(t, size);
        this.heldT = t;
        G.hold(this.held);
      }
      c = this.held;
    }
    const s = size / 1300;
    G.run(HERO, null, { src: c, k: [(crop[2] * s) / cw, (crop[3] * s) / ch], o0: [crop[0] * s, crop[1] * s], ch }, [cw, ch]);
    G.endFrame();
  }
  private held: Tex | null = null;
  private heldT = -1;

  // Every picture kept, when the size drawn at changes.
  flush() {
    if (this.held) this.G.release(this.held);
    this.held = null;
    this.G.flush();
  }

  // The whole of RENDER into the canvas, for the harness, or one of the
  // compositions inside it at full size on a black ground.
  drawFull(t: number, w: number, h: number, stage?: string) {
    const G = this.G;
    // A stage ending in ! is drawn at every part's full size.
    this.q = stage?.endsWith("!") ? EXACT : FAST;
    if (stage?.endsWith("!")) stage = stage.slice(0, -1) || undefined;
    let c: Tex;
    if (stage === "noise") c = noiseOGDebug(G, t);
    else if (stage === "shock") c = shockDebug(G, t);
    else if (stage === "loop") c = loopFinale(G, t, 1, 0.25);
    else if (stage === "staronly") c = meteora(G, t, 1, 0.25, { starOnly: true });
    else if (stage === "core") c = loopFinale(G, t, 1, 0.25, true);
    else if (stage?.startsWith("pstar") || stage?.startsWith("prect")) { c = particleDebug(G, t, stage.startsWith("pstar")); }
    else if (stage === "meteora") c = meteora(G, t, 1, 0.25, {});
    else c = this.render(t, w, (stage as Stage) ?? "full");
    if (c.w !== w || c.h !== h) throw new Error(`canvas ${w}x${h} for ${c.w}x${c.h}`);
    this.G.run(OUT, null, { src: c }, [w, h]);
    this.G.endFrame();
  }
}

// The crop of RENDER the page shows, resampled to the canvas and written
// with the sRGB curve as the export writes it. Canvas rows run upward.
const HERO = `uniform sampler2D src; uniform vec2 k; uniform vec2 o0; uniform float ch;
float enc(float v) { float x = clamp(v, 0.0, 1.0); return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
void main() {
  vec2 p = vec2(gl_FragCoord.x, ch - gl_FragCoord.y);
  vec4 c = texture(src, (o0 + p * k) / vec2(size_of(src)));
  o = vec4(enc(c.r), enc(c.g), enc(c.b), 1.0);
}`;

// Linear to the sRGB curve, as the export writes it, turned the right way up
// for the canvas.
const OUT = `uniform sampler2D src;
float enc(float v) { float x = clamp(v, 0.0, 1.0); return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
void main() {
  ivec2 n = size_of(src);
  vec4 c = texelFetch(src, ivec2(int(gl_FragCoord.x), n.y - 1 - int(gl_FragCoord.y)), 0);
  c.rgb += vec3(0.0) * (1.0 - c.a);
  o = vec4(enc(c.r), enc(c.g), enc(c.b), 1.0);
}`;

export { at, loopOut, shakeAffine, SHAKE_GLSL };
export type { Key };

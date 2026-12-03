// Layers onto a comp, by the engine's rules (composite.wgsl): the layer
// transform as an affine from the comp's raster back to the layer's, sampled
// bilinearly, and the blend modes this project uses. Normal, Add and Lighten
// work in linear light; Screen and Vivid light on sRGB-encoded values.

import { GL, Tex } from "./gl";

export const enum Blend {
  Normal = 0,
  Add = 1,
  Screen = 2,
  Lighten = 3,
  VividLight = 4,
}

export const SRGB_GLSL = `
float enc1(float v) { float x = clamp(v, 0.0, 1.0); return x <= 0.0031308 ? x * 12.92 : 1.055 * pow(x, 1.0 / 2.4) - 0.055; }
float dec1(float v) { return v <= 0.04045 ? v / 12.92 : pow((v + 0.055) / 1.055, 2.4); }
vec3 enc(vec3 c) { return vec3(enc1(c.r), enc1(c.g), enc1(c.b)); }
vec3 dec(vec3 c) { return vec3(dec1(c.r), dec1(c.g), dec1(c.b)); }
`;

const BLEND_GLSL = `${SRGB_GLSL}
float burn(float x, float d) { return d >= 1.0 ? 1.0 : x <= 0.0 ? 0.0 : 1.0 - min((1.0 - d) / max(x, 1e-6), 1.0); }
float dodge(float x, float d) { return d <= 0.0 ? 0.0 : x >= 1.0 ? 1.0 : min(d / max(1.0 - x, 1e-6), 1.0); }
float vivid(float s, float d) { return s <= 0.5 ? burn(2.0 * s, d) : dodge(2.0 * s - 1.0, d); }
// t is the layer's texel, k its opacity times mask times matte; straight says
// the texel is not premultiplied.
vec4 composite(int mode, vec4 dst, vec4 t, float k, bool straight) {
  float a = t.a * k;
  if (mode <= 1) {
    vec3 src = t.rgb * (straight ? a : k);
    if (mode == 1) return vec4(src + dst.rgb, a + dst.a * (1.0 - a));
    return vec4(src + dst.rgb * (1.0 - a), a + dst.a * (1.0 - a));
  }
  vec3 s = straight ? t.rgb : t.rgb / max(t.a, 1e-6);
  vec3 d = dst.rgb;
  vec3 b;
  if (mode == 3) b = max(s, d);
  else if (mode == 2) b = dec(1.0 - (1.0 - enc(s)) * (1.0 - enc(d)));
  else { vec3 S = enc(s), D = enc(clamp(d, 0.0, 1.0)); b = dec(vec3(vivid(S.r, D.r), vivid(S.g, D.g), vivid(S.b, D.b))); }
  return vec4(mix(d, b, a), a + dst.a * (1.0 - a));
}
`;

const LAYER = `${BLEND_GLSL}
uniform sampler2D dst; uniform sampler2D src; uniform mat3 inv; uniform float opacity; uniform int mode; uniform int straight;
uniform sampler2D matte; uniform int has_matte;
void main() {
  ivec2 xy = ivec2(gl_FragCoord.xy);
  vec2 q = (inv * vec3(gl_FragCoord.xy, 1.0)).xy;
  float k = opacity;
  if (has_matte == 1) k *= clamp(texelFetch(matte, xy, 0).a, 0.0, 1.0);
  o = composite(mode, texelFetch(dst, xy, 0), bilinear_clear(src, q), k, straight == 1);
}`;

// A 2D affine as [a, b, c, d, e, f]: x' = a x + c y + e, y' = b x + d y + f.
export type Affine = [number, number, number, number, number, number];

export function mul(m: Affine, n: Affine): Affine {
  return [
    m[0] * n[0] + m[2] * n[1],
    m[1] * n[0] + m[3] * n[1],
    m[0] * n[2] + m[2] * n[3],
    m[1] * n[2] + m[3] * n[3],
    m[0] * n[4] + m[2] * n[5] + m[4],
    m[1] * n[4] + m[3] * n[5] + m[5],
  ];
}

export function invert(m: Affine): Affine {
  const det = m[0] * m[3] - m[1] * m[2];
  const a = m[3] / det, b = -m[1] / det, c = -m[2] / det, d = m[0] / det;
  return [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])];
}

export interface Xform {
  ax: number;
  ay: number;
  px: number;
  py: number;
  sx?: number;
  sy?: number;
  rot?: number;
}

// Layer pixels to comp pixels: T(position) R(rotation) S(scale) T(-anchor),
// positive rotation clockwise on a picture whose y runs down.
export function layerMatrix(x: Xform): Affine {
  const r = ((x.rot ?? 0) * Math.PI) / 180;
  const c = Math.cos(r), s = Math.sin(r);
  const sx = (x.sx ?? 100) / 100, sy = (x.sy ?? 100) / 100;
  const a = c * sx, b = s * sx, cc = -s * sy, d = c * sy;
  return [a, b, cc, d, x.px - (a * x.ax + cc * x.ay), x.py - (b * x.ax + d * x.ay)];
}

// The raster-to-raster map a layer is sampled through: from the comp's raster
// (scale ds px a comp px) back to the layer's (scale ss px a layer px).
export function rasterInverse(m: Affine, ss: number | [number, number], ds: number): number[] {
  const [sx, sy] = typeof ss === "number" ? [ss, ss] : ss;
  const f = mul([sx, 0, 0, sy, 0, 0], mul(invert(m), [1 / ds, 0, 0, 1 / ds, 0, 0]));
  return [f[0], f[1], 0, f[2], f[3], 0, f[4], f[5], 1];
}

// Draws `src` onto `dst` through the layer matrix and returns the new comp
// picture, giving `dst` back. A track matte arrives already drawn in comp space.
export function drawLayer(G: GL, dst: Tex, src: Tex, m: Affine, ss: number | [number, number], ds: number, opacity: number, mode: Blend, straight = false, matte?: Tex | null): Tex {
  const out = G.take(dst.w, dst.h, false);
  G.run(LAYER, out, { dst, src, inv: rasterInverse(m, ss, ds), opacity, mode, straight: straight ? 1 : 0, matte: matte ?? src, has_matte: matte ? 1 : 0 });
  G.give(dst);
  return out;
}

const PLACE = `uniform sampler2D src; uniform mat3 inv; uniform float opacity; uniform int straight;
void main() {
  vec4 t = bilinear_clear(src, (inv * vec3(gl_FragCoord.xy, 1.0)).xy);
  o = straight == 1 ? vec4(t.rgb * t.a, t.a) * opacity : t * opacity;
}`;

// A layer alone in comp space, as a track matte or a map is drawn.
export function place(G: GL, src: Tex, m: Affine, ss: number, ds: number, w: number, h: number, opacity: number, straight = false): Tex {
  return G.pass(PLACE, w, h, { src, inv: rasterInverse(m, ss, ds), opacity, straight: straight ? 1 : 0 });
}

const ADJUST = `uniform sampler2D below; uniform sampler2D done; uniform float k;
void main() { ivec2 xy = ivec2(gl_FragCoord.xy); o = mix(texelFetch(below, xy, 0), texelFetch(done, xy, 0), k); }`;

// An adjustment layer covering the whole comp: below mixed toward the
// processed picture by its opacity, whatever its blend mode says.
export function adjust(G: GL, below: Tex, done: Tex, opacity: number): Tex {
  if (opacity >= 1) {
    G.give(below);
    return done;
  }
  const out = G.pass(ADJUST, below.w, below.h, { below, done, k: opacity });
  G.give(below);
  G.give(done);
  return out;
}

const FXBLEND = `${SRGB_GLSL}
uniform sampler2D d; uniform sampler2D s; uniform int mode; uniform float mixk;
void main() {
  ivec2 xy = ivec2(gl_FragCoord.xy);
  vec4 dv = texelFetch(d, xy, 0), sv = texelFetch(s, xy, 0);
  vec3 b;
  if (mode == 7) b = max(dv.rgb, sv.rgb);
  else if (mode == 2) b = dv.rgb * sv.rgb;
  else { vec3 se = enc(sv.rgb), de = enc(dv.rgb); b = dec(se + de - se * de); }
  o = dv * (1.0 - mixk) + vec4(b, sv.a) * mixk;
}`;

// An effect's own Blend row (BlendMode order: 2 Multiply, 7 Lighten,
// 8 Screen): the effect's picture over its input, then the Mix.
export function fxBlend(G: GL, input: Tex, out: Tex, mode: 2 | 7 | 8, mix: number): Tex {
  const r = G.pass(FXBLEND, input.w, input.h, { d: input, s: out, mode, mixk: mix });
  G.give(out);
  return r;
}

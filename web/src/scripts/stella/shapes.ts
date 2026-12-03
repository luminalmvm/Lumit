// Paths drawn into pictures: masks (mask.rs) and the star (shape/primitive.rs).
// A path is flattened to a polygon here, 24 steps a curved segment as the
// engine flattens it, and the shader fills it even-odd with a feather that is
// a straight ramp across the edge.

import { GL, Tex } from "./gl";

export interface Vertex {
  pos: [number, number];
  tin?: [number, number];
  tout?: [number, number];
}

// The closed path as a polygon in layer pixels.
export function flatten(vs: Vertex[]): number[] {
  const out: number[] = [];
  for (let i = 0; i < vs.length; i++) {
    const a = vs[i], b = vs[(i + 1) % vs.length];
    const p0 = a.pos, p3 = b.pos;
    const p1 = [p0[0] + (a.tout?.[0] ?? 0), p0[1] + (a.tout?.[1] ?? 0)];
    const p2 = [p3[0] + (b.tin?.[0] ?? 0), p3[1] + (b.tin?.[1] ?? 0)];
    const straight = p1[0] === p0[0] && p1[1] === p0[1] && p2[0] === p3[0] && p2[1] === p3[1];
    const steps = straight ? 1 : 24;
    for (let k = 0; k < steps; k++) {
      const u = k / steps, s = 1 - u;
      const w = [s * s * s, 3 * s * s * u, 3 * s * u * u, u * u * u];
      out.push(w[0] * p0[0] + w[1] * p1[0] + w[2] * p2[0] + w[3] * p3[0], w[0] * p0[1] + w[1] * p1[1] + w[2] * p2[1] + w[3] * p3[1]);
    }
  }
  return out;
}

const MAX = 200;

const FILL = `uniform vec2 pts[${MAX}]; uniform int n; uniform float scale; uniform float feather; uniform int invert; uniform vec4 colour;
bool inside(vec2 p) {
  bool c = false;
  for (int i = 0, j = n - 1; i < ${MAX}; j = i++) {
    if (i >= n) break;
    vec2 a = pts[i], b = pts[j];
    if (((a.y > p.y) != (b.y > p.y)) && (p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x)) c = !c;
  }
  return c;
}
float dist(vec2 p) {
  float d = 1e9;
  for (int i = 0, j = n - 1; i < ${MAX}; j = i++) {
    if (i >= n) break;
    vec2 a = pts[j], b = pts[i], e = b - a;
    float h = clamp(dot(p - a, e) / max(dot(e, e), 1e-9), 0.0, 1.0);
    d = min(d, length(p - a - e * h));
  }
  return d;
}
void main() {
  vec2 p = gl_FragCoord.xy / scale;
  float cov;
  if (feather > 0.0) {
    float d = dist(p) * (inside(p) ? 1.0 : -1.0);
    cov = clamp(0.5 + d / max(feather, 1.0 / scale), 0.0, 1.0);
  } else {
    // Two rows a pixel, as the engine's scanline fill takes them, and four
    // columns, for an edge that is smooth enough to resample.
    cov = 0.0;
    for (int y = 0; y < 2; y++) for (int x = 0; x < 4; x++)
      cov += inside((gl_FragCoord.xy - 0.5 + vec2((float(x) + 0.5) / 4.0, (float(y) + 0.5) / 2.0)) / scale) ? 0.125 : 0.0;
  }
  cov = floor(cov * 255.0 + 0.5) / 255.0;
  if (invert == 1) cov = 1.0 - cov;
  o = colour * cov;
}`;

// The path filled with `colour` (premultiplied by its coverage) on a w by h
// raster at `scale` px a layer px.
export function fillPath(G: GL, poly: number[], w: number, h: number, scale: number, colour: number[], feather = 0, invert = false): Tex {
  if (poly.length / 2 > MAX) throw new Error("path too long");
  const pts = new Float32Array(MAX * 2);
  pts.set(poly);
  return G.pass(FILL, w, h, { pts, n: poly.length / 2, scale, feather, invert: invert ? 1 : 0, colour });
}

const STAR = FILL.replace(/void main\(\)[\s\S]*$/, `
void main() {
  float f = 0.0;
  for (int y = 0; y < 2; y++) for (int x = 0; x < 4; x++)
    f += inside((gl_FragCoord.xy - 0.5 + vec2((float(x) + 0.5) / 4.0, (float(y) + 0.5) / 2.0)) / scale) ? 0.125 : 0.0;
  // The stroke: dabs half a raster pixel round, laid along the path.
  float d = dist(gl_FragCoord.xy / scale) * scale;
  float s = clamp((0.5 - d) / 0.5, 0.0, 1.0);
  o = vec4(f, s, 0.0, 1.0);
}`);

// The star from its kept coverage: white under red, straight alpha, then Hue
// and saturation turns the red.
const STAR_HUE = `uniform sampler2D cover; uniform float hue;
vec3 hsv2rgb(float h, float s, float v) {
  float hh = h / 60.0; float sec = floor(hh); float f = hh - sec;
  float p = v * (1.0 - s), q = v * (1.0 - s * f), t = v * (1.0 - s * (1.0 - f));
  int si = ((int(sec) % 6) + 6) % 6;
  if (si == 0) return vec3(v, t, p); if (si == 1) return vec3(q, v, p); if (si == 2) return vec3(p, v, t);
  if (si == 3) return vec3(p, q, v); if (si == 4) return vec3(t, p, v); return vec3(v, p, q);
}
void main() {
  vec2 c = texelFetch(cover, ivec2(gl_FragCoord.xy), 0).rg;
  float f = c.r, s = c.g;
  float a = s + f * (1.0 - s);
  vec3 rgb = a > 0.0 ? (vec3(1.0, 0.0, 0.0) * s + vec3(1.0) * f * (1.0 - s)) / a : vec3(0.0);
  float v = max(rgb.r, max(rgb.g, rgb.b)), mn = min(rgb.r, min(rgb.g, rgb.b));
  float sat = v > 0.0 ? (v - mn) / v : 0.0;
  float h = 0.0;
  if (v - mn > 0.0) { float six = v == rgb.r ? (rgb.g - rgb.b) / (v - mn) : v == rgb.g ? (rgb.b - rgb.r) / (v - mn) + 2.0 : (rgb.r - rgb.g) / (v - mn) + 4.0; h = six * 60.0; if (h < 0.0) h += 360.0; }
  float tn = h + hue;
  o = vec4(hsv2rgb(tn - floor(tn / 360.0) * 360.0, sat, v), a);
}`;

// The star raster, straight alpha, its stroke hue-turned by `hue` degrees.
// Its coverage never changes, so it is drawn once a size and kept.
let starCover: Tex | null = null;
export function drawStar(G: GL, poly: number[], n: number, scale: number, hue: number): Tex {
  // A dry frame's raster has nothing in it, so it is not kept.
  let cover = starCover;
  if (!cover || cover.w !== n) {
    const pts = new Float32Array(MAX * 2);
    pts.set(poly);
    cover = G.keep(n, n);
    G.run(STAR, cover, { pts, n: poly.length / 2, scale });
    if (!G.dry) {
      if (starCover) G.drop(starCover);
      starCover = cover;
    }
  }
  return G.pass(STAR_HUE, n, n, { cover, hue });
}

// The star of the Stella layer (primitive.rs): four points, outer radius
// 56.36, inner 16.36 with inner roundness 169.09 per cent, in the layer's own
// pixels, which start at the art's bounding box (505.8934, 426.5760).
export function starPath(): number[] {
  const c = [562.5070094259543 - 505.8934, 483.1896359169086 - 426.576];
  const vs: Vertex[] = [];
  for (let i = 0; i < 8; i++) {
    const phi = ((-90 + 45 * i) * Math.PI) / 180;
    const tip = i % 2 === 0;
    const r = tip ? 56.36363636363637 : 16.363636363636363;
    const reach = tip ? 0 : r * (4 / 3) * Math.tan(Math.PI / 16) * 1.690909090909091;
    const tin: [number, number] = [reach * Math.sin(phi), -reach * Math.cos(phi)];
    vs.push({ pos: [c[0] + r * Math.cos(phi), c[1] + r * Math.sin(phi)], tin, tout: [-tin[0], -tin[1]] });
  }
  return flatten(vs);
}

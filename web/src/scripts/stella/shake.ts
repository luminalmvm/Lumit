// The Shake on layer "Shake" in RENDER (1300x1300), line for line: the noise
// (lumit-core fx/maths.rs), the resolve step (fx/effects/shake/resolve.rs),
// packed() (fx/effects/shake.rs) and transform_inverse, all at comp pixels.
// Style Normal, no waves, no channel split, no crop, motion blur off, so the
// engine takes the plain single resample through fx_transform.wgsl.

const f32 = Math.fround;
const M64 = (x: bigint) => BigInt.asUintN(64, x);
const K1 = BigInt("0xBF58476D1CE4E5B9");
const K2 = BigInt("0x94D049BB133111EB");
const SEED = BigInt(2722929798);

function splitmix64(x: bigint): bigint {
  x ^= x >> BigInt(30);
  x = M64(x * K1);
  x ^= x >> BigInt(27);
  x = M64(x * K2);
  x ^= x >> BigInt(31);
  return x;
}

// splitmix64(splitmix64(seed) ^ channel) for channels 0..7, the part of the
// lattice hash that does not depend on the coordinate.
const KEY = Array.from({ length: 8 }, (_, ch) => splitmix64(splitmix64(SEED) ^ BigInt(ch)));

function lattice(ch: number, i: number): number {
  const mixed = splitmix64(KEY[ch] ^ M64(BigInt(i)));
  return Number(mixed >> BigInt(11)) * (2 / 9007199254740992) - 1;
}

function valueNoise(ch: number, x: number): number {
  const x0 = Math.floor(x);
  const f = x - x0;
  const t = f * f * (3 - 2 * f);
  const a = lattice(ch, x0);
  const b = lattice(ch, x0 + 1);
  return a + (b - a) * t;
}

const shakeNoise = (ch: number, x: number) =>
  (valueNoise(ch, x) + 0.5 * valueNoise(ch + 4, x * 2)) / 1.5;

const FREQ = 16.3;
const ROT_FREQ = 1.254545454545453;
const TWIST = 5.1 / 30; // Amplitude scales the twist against its default of 30
const AMP = f32(5.1); // px@comp
const ROT = f32(5);
const CENTRE = 650; // 1300 * 0.5
const FLICK = 705600000;

// t is layer time in seconds; start offset is 0, so it is comp time too.
export function shakeAffine(t: number): { m: [number, number, number, number]; off: [number, number] } {
  // layer_time puts t on the flick grid before anything reads it.
  const lt = Math.round(t * FLICK) / FLICK;
  const base = lt * FREQ;
  const nx = f32(shakeNoise(0, base));
  const ny = f32(shakeNoise(1, base));
  const nr = f32(shakeNoise(2, base * ROT_FREQ) * TWIST);
  // packed(): x_amp, y_amp and zoom are exactly 1.
  const ox = f32(AMP * nx);
  const oy = f32(AMP * ny);
  const rot = f32(ROT * nr);
  const px = f32(CENTRE + ox);
  const py = f32(CENTRE + oy);
  const rad = rot * (Math.PI / 180);
  const s = f32(Math.sin(rad));
  const c = f32(Math.cos(rad));
  const m: [number, number, number, number] = [c, s, -s, c];
  const off: [number, number] = [
    f32(CENTRE - f32(f32(m[0] * px) + f32(m[1] * py))),
    f32(CENTRE - f32(f32(m[2] * px) + f32(m[3] * py))),
  ];
  return { m, off };
}

// fx_transform.wgsl with opacity 1 and mix 1, edge Mirror on both axes.
// gl_FragCoord.xy is the engine's pixel centre, row 0 at the top. The
// translation is scaled here, so pass off in comp pixels as shakeAffine gives it.
export const SHAKE_GLSL = `
uniform sampler2D src;
uniform vec4 m;
uniform vec2 off;
uniform float scale;

int mirror_idx(int i, int len) {
  if (i >= 0 && i < len) return i;
  int k = i < 0 ? -i : 2 * (len - 1) - i;
  return clamp(k, 0, len - 1);
}

vec4 tap(int x, int y, ivec2 size) {
  return load(src, ivec2(mirror_idx(x, size.x), mirror_idx(y, size.y)));
}

void main() {
  ivec2 size = textureSize(src, 0);
  vec2 pos = gl_FragCoord.xy;
  vec2 o2 = off * scale;
  float qx = m.x * pos.x + m.y * pos.y + o2.x;
  float qy = m.z * pos.x + m.w * pos.y + o2.y;
  float fx = qx - 0.5;
  float fy = qy - 0.5;
  float x0 = floor(fx);
  float y0 = floor(fy);
  float tx = fx - x0;
  float ty = fy - y0;
  int x0i = int(x0);
  int y0i = int(y0);
  vec4 c00 = tap(x0i, y0i, size);
  vec4 c10 = tap(x0i + 1, y0i, size);
  vec4 c01 = tap(x0i, y0i + 1, size);
  vec4 c11 = tap(x0i + 1, y0i + 1, size);
  vec4 top = c00 * (1.0 - tx) + c10 * tx;
  vec4 bottom = c01 * (1.0 - tx) + c11 * tx;
  o = top * (1.0 - ty) + bottom * ty;
}
`;

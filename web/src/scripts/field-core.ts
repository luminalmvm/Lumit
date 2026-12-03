// The drawing behind every Field (scripts/field.ts), kept apart from the page
// so the build draws the same first picture the browser does (Field.astro).
// It is the start-up splash's gradient (flutter_ui/lib/shell/splash_field.dart),
// ported line for line.

export type Ramp = [number, number, number][];

const hex = (h: string): [number, number, number] => [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16)];

// Darkest to lightest. The first two are close to the page's own ground, so a
// field set behind words never gets bright enough to fight them.
export const RAMPS: Record<string, Ramp> = {
  // The two keys of the mark and the violet between them.
  pro: ["#0b1a1f", "#0f4b52", "#2fae88", "#6fdca8", "#a9ecff"].map(hex),
  // The same, held right down for a ground under body copy.
  quiet: ["#0b0c0e", "#0b2227", "#104339", "#1a5a6b", "#2f3d7c"].map(hex),
  // The Stella film's own colours.
  star: ["#0a0820", "#2b1d78", "#c23fb0", "#59c9e6", "#ffe58a"].map(hex),
};

const smooth = (s: number) => s * s * (3 - 2 * s);

function pale(d: number) {
  return 0.2 + 0.4 * Math.pow(Math.max(Math.min(d * 0.95, 1), 0), 1.05);
}

export function draw(img: { width: number; height: number; data: Uint8ClampedArray }, phase: number, ramp: Ramp, deepBelow: boolean) {
  const { width, height, data } = img;
  const turn = phase * 2 * Math.PI;
  const aspect = width / height;
  const top = ramp.length - 1;

  const fold = new Float64Array(width), swellX = new Float64Array(width), swellX2 = new Float64Array(width);
  const crisp = new Float64Array(width), blend = new Float64Array(width), swellY = new Float64Array(height);
  const tilt = 0.3 + 0.07 * Math.sin(turn + 0.9);
  const lift = 0.6 + 0.045 * Math.sin(turn + 2.4);
  const turnAt = 0.62 + 0.1 * Math.sin(turn + 0.3);
  const edge = 2;
  for (let i = 0; i < width; i++) {
    const x = (i + 0.5) / width;
    fold[i] = lift - tilt * x + 0.085 * Math.sin(4.2 * x - turn + 0.4) + 0.032 * Math.sin(7.9 * x + 2 * turn + 1.1);
    swellX[i] = 2.2 * x * aspect - turn;
    swellX2[i] = 1.3 * x * aspect + turn + 1.7;
    const m = Math.min(1, Math.max(0, (x - (turnAt - 0.55)) / 0.65));
    crisp[i] = smooth(m);
    blend[i] = 0.3 * (1 - crisp[i]) * (1 - crisp[i]) + edge / height;
  }
  for (let j = 0; j < height; j++) swellY[j] = (2.6 * (j + 0.5)) / height;

  const bloomX = 0.5 + 0.32 * Math.sin(turn + 1);
  const bloomY = 0.38 + 0.22 * Math.sin(2 * turn + 0.2);
  const breath = 0.04 * Math.sin(turn + 3);
  let at = 0;
  for (let j = 0; j < height; j++) {
    const y = (j + 0.5) / height;
    const dy = y - bloomY;
    for (let i = 0; i < width; i++) {
      const x = (i + 0.5) / width;
      const d = deepBelow ? 1 - y - fold[i] : y - (1 - fold[i]);
      const soft = blend[i];
      let t: number;
      if (d > soft) {
        t = pale(d);
      } else {
        const away = Math.min(-Math.min(d, 0) * 1.4, 1);
        const deep = 0.16 + 0.84 * Math.pow(away, 1.15) - 0.34 * crisp[i] * Math.exp(-away * 9);
        if (d < -soft) t = deep;
        else {
          const s = smooth((d + soft) / (2 * soft));
          t = deep * (1 - s) + pale(d) * s;
        }
      }
      const dx = (x - bloomX) * aspect;
      t += 0.09 * Math.sin(swellX[i]! + swellY[j]!) + 0.05 * Math.sin(swellX2[i]! - 1.8 * swellY[j]!) + 0.1 * (x - 0.45) + breath - 0.15 * Math.exp(-(dx * dx + dy * dy) / 0.07);
      t = t < 0 ? 0 : t > 1 ? 1 : t;
      const p = (1 - t) * top;
      const k = p >= top ? top - 1 : Math.floor(p);
      const s = smooth(p - k);
      const a = ramp[k]!, b = ramp[k + 1]!;
      data[at++] = a[0] + (b[0] - a[0]) * s;
      data[at++] = a[1] + (b[1] - a[1]) * s;
      data[at++] = a[2] + (b[2] - a[2]) * s;
      data[at++] = 255;
    }
  }
}

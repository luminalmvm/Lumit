// Keyframes as the project stores them, evaluated the way the engine does
// (lumit-core anim.rs): held before the first key and after the last, linear
// where both sides of a span are linear, and otherwise a cubic Bezier in
// (time, value) built from each side's speed and influence, solved for time.

// A side's ease as [speed, influence]; absent means linear.
export interface Key {
  t: number;
  v: number;
  i?: [number, number];
  o?: [number, number];
}

const ease = (s: number, b: number) => [s, Math.min(Math.max(b, 1e-3), 10)];

function bez(a: number, b: number, c: number, d: number, u: number) {
  const s = 1 - u;
  return s * s * s * a + 3 * s * s * u * b + 3 * s * u * u * c + u * u * u * d;
}

function dbez(a: number, b: number, c: number, d: number, u: number) {
  const s = 1 - u;
  return 3 * s * s * (b - a) + 6 * s * u * (c - b) + 3 * u * u * (d - c);
}

export function at(keys: Key[], t: number): number {
  if (t <= keys[0].t) return keys[0].v;
  const last = keys[keys.length - 1];
  if (t >= last.t) return last.v;
  let i = 0;
  while (t >= keys[i + 1].t) i++;
  const a = keys[i], b = keys[i + 1];
  const dt = b.t - a.t;
  if (!a.o && !b.i) return a.v + ((b.v - a.v) * (t - a.t)) / dt;
  const chord = (b.v - a.v) / dt;
  let [s1, b1] = a.o ? ease(...a.o) : [chord, 1 / 3];
  let [s2, b2] = b.i ? ease(...b.i) : [chord, 1 / 3];
  if (b1 > 1 || b2 > 1) {
    const f = b1 + b2 - Math.sqrt(b1 * b2);
    if (f > 1) {
      b1 /= f;
      b2 /= f;
    }
  }
  const X = [a.t, a.t + b1 * dt, b.t - b2 * dt, b.t];
  const Y = [a.v, a.v + s1 * b1 * dt, b.v - s2 * b2 * dt, b.v];
  let u = Math.min(Math.max((t - a.t) / dt, 0), 1);
  let lo = 0, hi = 1;
  for (let k = 0; k < 16; k++) {
    const x = bez(X[0], X[1], X[2], X[3], u) - t;
    if (Math.abs(x) < 1e-12) break;
    if (x > 0) hi = u;
    else lo = u;
    const d = dbez(X[0], X[1], X[2], X[3], u);
    const n = d > 1e-12 ? u - x / d : NaN;
    u = n > lo && n < hi ? n : (lo + hi) / 2;
  }
  return bez(Y[0], Y[1], Y[2], Y[3], u);
}

// loopOut() in cycle mode over keys from t0 to t1, on the identity ramp the
// Noise layers' retime holds.
export function loopOut(lt: number, t0: number, t1: number) {
  if (lt <= t0) return t0;
  if (lt <= t1) return lt;
  const p = t1 - t0;
  const x = lt - t1;
  return t0 + (x - Math.floor(x / p) * p);
}

use std::f32::consts::{FRAC_PI_3, PI, TAU};

pub const SIDE: usize = 64;
pub const LEVELS: usize = 5;
pub const PER_SHAPE: usize = 5456;
pub const SHAPES: usize = 16;
pub const FAMILIES: u32 = 6;

const EDGE: f32 = 0.046875;
const MIP_START: [usize; LEVELS] = [0, 4096, 5120, 5376, 5440];

pub type Texel = [f32; 2];

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
        (self.0 >> 8) as f32 * 5.960_464_5e-8
    }
}

fn get(v: &[f32], i: usize) -> f32 {
    v.get(i).copied().unwrap_or(0.0)
}

fn unit(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn smooth(f: f32) -> f32 {
    (3.0 - (f + f)) * (f * f)
}

fn cell(x: f32) -> (usize, f32) {
    let g = (x * 0.5 + 0.5) * 3.0;
    let i = (g as i32).min(2);
    (i.max(0) as usize, smooth(g - i as f32))
}

#[must_use]
pub fn family(which: u32) -> Vec<Texel> {
    let mut out = vec![[0.0, 1.0]; SHAPES * PER_SHAPE];
    match which {
        0 => ash(&mut out),
        1 => paper(&mut out),
        2 => petals(&mut out),
        3 => leaves(&mut out),
        4 => snow(&mut out),
        _ => bubbles(&mut out),
    }
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        mips(shape);
    }
    out
}

fn mips(shape: &mut [Texel]) {
    for level in 1..LEVELS {
        let n = SIDE >> level;
        let (src, dst) = (MIP_START[level - 1], MIP_START[level]);
        for y in 0..n {
            for x in 0..n {
                let at = |dx: usize, dy: usize| {
                    shape
                        .get(src + (2 * y + dy) * 2 * n + 2 * x + dx)
                        .copied()
                        .unwrap_or([0.0, 1.0])
                };
                let q = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                let sum = q[0][0] + 0.0 + q[1][0] + q[2][0] + q[3][0];
                let shade = if sum <= 1e-6 {
                    1.0
                } else {
                    (q[0][0] * q[0][1]
                        + 0.0
                        + q[1][0] * q[1][1]
                        + q[2][0] * q[2][1]
                        + q[3][0] * q[3][1])
                        / sum
                };
                if let Some(t) = shape.get_mut(dst + y * n + x) {
                    *t = [sum * 0.25, shade];
                }
            }
        }
    }
}

struct Rim {
    amp: [f32; 12],
    phase: [f32; 12],
    noise: [f32; 48],
}

impl Rim {
    fn at(&self, a: f32) -> f32 {
        let x = (a / TAU + 0.5) * 48.0;
        let fl = x.floor();
        let i = (fl as i32 % 48).rem_euclid(48) as usize;
        let f = x - fl;
        let mut r = (a + a + self.phase[2]).cos() * self.amp[2] + 1.0;
        for k in 3..12 {
            r += (a * k as f32 + self.phase[k]).cos() * self.amp[k];
        }
        r += (1.0 - f) * get(&self.noise, i);
        r += f * get(&self.noise, (i + 1) % 48);
        r.max(0.15)
    }
}

fn ash(out: &mut [Texel]) {
    let mut rng = Lcg(0x5eed_f1a7);
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        let mut rim = Rim {
            amp: [0.0; 12],
            phase: [0.0; 12],
            noise: [0.0; 48],
        };
        for k in 0..12 {
            if k >= 2 {
                rim.amp[k] = (rng.next() + 0.3) * (0.3 / k as f32);
            }
            rim.phase[k] = rng.next() * TAU;
        }
        for n in &mut rim.noise {
            let twice = if rng.next() >= 0.25 { 1.0 } else { 2.0 };
            *n = (rng.next() - 0.5) * 0.2 * twice;
        }
        let stretch = rng.next() * 1.1 + 1.0;
        let turn = rng.next() * TAU;
        let bend = if rng.next() < 0.5 {
            (rng.next() - 0.5) * 1.6
        } else {
            0.0
        };
        let holes = if rng.next() < 0.55 {
            1 + (rng.next() * 2.99) as usize
        } else {
            0
        };
        let mut hole = [[0.0f32; 3]; 3];
        for h in &mut hole {
            h[0] = (rng.next() - 0.5) * 0.8;
            h[1] = (rng.next() - 0.5) * 0.5;
            h[2] = rng.next() * 0.1 + 0.04;
        }
        let mut grid = [0.0f32; 16];
        for g in &mut grid {
            *g = rng.next();
        }
        let mut most = 0.0f32;
        for i in 0..512 {
            let a = (i as f32 * 0.001_953_125 - 0.5) * TAU;
            most = most.max(rim.at(a));
        }
        let k = 0.62 / most;
        let (c, s) = turn.sin_cos();
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            let (ry, sy) = cell(v);
            for ix in 0..SIDE {
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let y = u * s + v * c;
                let x = ((v * s - u * c) + y * bend * y) * stretch;
                let rr = (x * x + y * y).sqrt();
                let edge = rim.at(x.atan2(y)) * k;
                let mut alpha = unit((edge - rr) / EDGE + 0.5);
                for h in hole.iter().take(holes) {
                    let d = ((x - h[1]) * (x - h[1]) + (y - h[0]) * (y - h[0])).sqrt();
                    alpha *= unit((d - h[2]) / EDGE + 0.5);
                }
                let (rx, sx) = cell(u);
                let g = |dx: usize, dy: usize| get(&grid, rx + dx + (ry + dy) * 4);
                let bil = ((1.0 - sx) * g(0, 0) + sx * g(1, 0)) * (1.0 - sy)
                    + ((1.0 - sx) * g(0, 1) + sx * g(1, 1)) * sy;
                let q = rr / edge.max(0.001);
                let shade = (bil * 0.35 + 0.7 - q * 0.3 * q * q).clamp(0.25, 1.0);
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [alpha, shade];
                }
            }
        }
    }
}

fn paper(out: &mut [Texel]) {
    let mut rng = Lcg(0x009a_9e71);
    for (i, shape) in out.chunks_exact_mut(PER_SHAPE).enumerate() {
        let kind = i & 3;
        let u = rng.next();
        let (hx, hy, corner, round) = if kind == 3 {
            let a = rng.next() * 0.5 * u + 1.0;
            let hy = 0.6014 / a;
            (0.6014, hy, 0.0, hy.min(0.6014))
        } else {
            let a = match kind {
                0 => u * 0.8 + 1.4,
                1 => u * 1.2 + 2.4,
                _ => u * 0.12 + 1.0,
            };
            let l = (a * a + 1.0).sqrt();
            let (hx, hy) = ((a * 0.6014) / l, 0.6014 / l);
            (hx, hy, rng.next() * 0.06 * hx.min(hy), 0.0)
        };
        let turn = rng.next() * TAU;
        let curl = if rng.next() < 0.4 {
            (rng.next() - 0.5) * 0.5
        } else {
            0.0
        };
        let (s, c) = turn.sin_cos();
        let wide = (hx * hx).max(0.001);
        let fold = curl.abs() * 0.25;
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            for ix in 0..SIDE {
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let x = u * c + v * s;
                let y = (v * c - u * s) + ((x * x) / wide - 0.5) * curl * hy;
                let d = if kind == 3 {
                    (((y * y) / (hy * hy) + (x * x) / (hx * hx)).sqrt() - 1.0) * round
                } else {
                    let qx = x.abs() - (hx - corner);
                    let qy = y.abs() - (hy - corner);
                    let out = qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0);
                    (out.sqrt() + qx.max(qy).min(0.0)) - corner
                };
                let alpha = unit(0.5 - d / 0.0375);
                let shade = 0.95 - (x.abs() * fold) / hx.max(0.001);
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [alpha, shade];
                }
            }
        }
    }
}

struct Leaf {
    turn: f32,
    bend: f32,
    tip: f32,
    half: f32,
    teeth: f32,
    serration: f32,
    vein: f32,
    veins: f32,
}

impl Leaf {
    fn width(&self, x: f32) -> f32 {
        let t = (x + 0.7) / 1.55;
        if !(t > 0.0 && t < 1.0) {
            return 0.0;
        }
        let g = (t.powf(self.tip + self.tip) * PI).sin().powf(0.8) * self.half;
        g * (1.0 - ((x * self.serration * TAU).sin() * 0.5 + 0.5) * self.teeth)
    }

    fn at(&self, u: f32, v: f32, s: f32, c: f32) -> (f32, f32) {
        let x = s * v + c * u;
        let y = (c * v - s * u) - (x * x - 0.3) * self.bend;
        (x, y)
    }
}

fn leaves(out: &mut [Texel]) {
    let mut rng = Lcg(0x1eaf_2b71);
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        let turn = rng.next() * TAU;
        let half = rng.next() * 0.18 + 0.32;
        let tip = rng.next() * 0.25 + 0.35;
        let serration = rng.next() * 18.0 + 18.0;
        let teeth = rng.next() * 0.03 + 0.02;
        let bend = (rng.next() - 0.5) * 0.35;
        let vein = rng.next() * 0.35 + 0.75;
        let veins = rng.next() * 3.0 + 5.0;
        let leaf = Leaf {
            turn,
            bend,
            tip,
            half,
            teeth,
            serration,
            vein,
            veins,
        };
        let (s, c) = leaf.turn.sin_cos();
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            for ix in 0..SIDE {
                let mut hits = 0;
                for j in 0..4 {
                    let sv = ((j as f32 + 0.5) * 0.25 + iy as f32) * 0.031_25 - 1.0;
                    for i in 0..4 {
                        let su = ((i as f32 + 0.5) * 0.25 + ix as f32) * 0.031_25 - 1.0;
                        let (x, y) = leaf.at(su, sv, s, c);
                        let w = if -0.7 > x && x > -0.88 {
                            0.018
                        } else {
                            leaf.width(x)
                        };
                        hits += i32::from(w > y.abs());
                    }
                }
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let (x, y) = leaf.at(u, v, s, c);
                let q = y.abs() / leaf.width(x).max(0.001);
                let side = (((x - y.abs() / leaf.vein.tan()) * leaf.veins * PI).sin()).abs() / 0.12;
                let rib = y / 0.02;
                let shade = (0.88 - (-rib * rib).exp() * 0.22)
                    - (-side * side).exp() * (1.0 - q) * 0.12
                    - q * 0.18 * q * q;
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [hits as f32 * 0.0625, shade.clamp(0.02, 1.0)];
                }
            }
        }
    }
}

struct Petal {
    round: f32,
    waist: f32,
    lean: f32,
    amp: [f32; 6],
    phase: [f32; 6],
    notch: f32,
    notch_width: f32,
}

impl Petal {
    fn at(&self, a: f32) -> f32 {
        let c = a.cos();
        let g = self.round * 0.72;
        let mut r =
            a.sin() * self.lean + (((1.0 - g) * c + g) - (1.0 - self.waist) * 0.35 * (1.0 - c));
        for k in 0..6 {
            r += ((k + 3) as f32 * a + self.phase[k]).cos() * self.amp[k];
        }
        let n = a / self.notch_width;
        (r - (-n * n).exp() * self.notch).max(0.12)
    }
}

fn petals(out: &mut [Texel]) {
    let mut rng = Lcg(0x9e7a_15c3);
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        let turn = rng.next() * TAU;
        let notch = rng.next() * 0.12 + 0.1;
        let notch_width = rng.next() * 0.08 + 0.1;
        let lean = (rng.next() - 0.5) * 0.12;
        let waist = rng.next() * 0.15 + 0.5;
        let round = rng.next() * 0.25 + 0.85;
        let cup = (rng.next() - 0.5) * 1.2;
        let mut petal = Petal {
            round,
            waist,
            lean,
            amp: [0.0; 6],
            phase: [0.0; 6],
            notch,
            notch_width,
        };
        for k in 0..6 {
            petal.amp[k] = match k {
                0 | 1 => rng.next() * 0.025,
                2 | 3 => rng.next() * 0.025 * 0.5,
                _ => (rng.next() * 0.025) / 3.0,
            };
            petal.phase[k] = rng.next() * TAU;
        }
        let mut most = 0.0f32;
        for i in 0..512 {
            let a = (i as f32 * 0.001_953_125 - 0.5) * TAU;
            let r = petal.at(a);
            most = most.max((a.sin() * r).abs().max((a.cos() * r + 0.25).abs()));
        }
        let k = 0.92 / most;
        let (s, c) = turn.sin_cos();
        let local = |u: f32, v: f32| ((c * u + s * v) / k - 0.25, (c * v - s * u) / k);
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            for ix in 0..SIDE {
                let mut hits = 0;
                for j in 0..4 {
                    let sv = ((j as f32 + 0.5) * 0.25 + iy as f32) * 0.031_25 - 1.0;
                    for i in 0..4 {
                        let su = ((i as f32 + 0.5) * 0.25 + ix as f32) * 0.031_25 - 1.0;
                        let (p, q) = local(su, sv);
                        hits += i32::from(petal.at(q.atan2(p)) > (q * q + p * p).sqrt());
                    }
                }
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let (p, q) = local(u, v);
                let rr = (q * q + p * p).sqrt() / petal.at(q.atan2(p));
                let lines = (q.atan2(0.001f32.max(p + 0.6)) * 22.0).cos();
                let shade = (q * cup * 0.25 + ((p + 0.6) * 0.14 / 1.6 + 0.82))
                    - (lines * 0.5 + 0.5) * 0.05 * rr
                    - rr * 0.06 * rr * rr;
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [hits as f32 * 0.0625, shade.clamp(0.02, 1.0)];
                }
            }
        }
    }
}

const SIXTH: f32 = FRAC_PI_3;
const ARM: f32 = 0.86;
const SIN_60: f32 = 0.866;

struct Crystal {
    turn: f32,
    hub: f32,
    width: f32,
    branches: Vec<[f32; 3]>,
}

impl Crystal {
    fn folded(&self, x: f32, y: f32) -> f32 {
        let a = y.atan2(x) - self.turn;
        a - (a / SIXTH + 0.5).floor() * SIXTH
    }

    fn inside(&self, x: f32, y: f32) -> bool {
        let a = self.folded(x, y);
        let rr = (x * x + y * y).sqrt();
        let ax = a.cos() * rr;
        let ay = (a.sin() * rr).abs();
        if self.hub * SIN_60 > ay * 0.5 + ax * SIN_60 && self.hub > ax {
            return true;
        }
        if ax > 0.0 && ARM > ax && (1.0 - ax * 0.5 / ARM) * self.width > ay {
            return true;
        }
        self.branches.iter().any(|&[at, len, width]| {
            let (dx, dy) = ((len * 0.5 + at) - at, len * SIN_60);
            let (px, py) = (ax - at, ay);
            let t = ((px * dx + py * dy) / 1e-9f32.max(dx * dx + dy * dy)).clamp(0.0, 1.0);
            let (ex, ey) = (px - dx * t, py - dy * t);
            width * width > ey * ey + ex * ex
        })
    }
}

fn snow(out: &mut [Texel]) {
    let mut rng = Lcg(0x005a_0e11);
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        let turn = rng.next() * SIXTH;
        let hub = rng.next() * 0.18 * rng.next() + 0.08;
        let full = rng.next() >= 0.3;
        let u = rng.next();
        let (width, n) = if full {
            (u * 0.018 + 0.022, 3 + (rng.next() * 3.99) as usize)
        } else {
            (u * 0.05 + 0.06, 2)
        };
        let branches = (0..n)
            .map(|i| {
                let at = ((((rng.next() * 0.4 + i as f32) + 0.3) * 0.8) / n as f32 + 0.15)
                    * (ARM - hub)
                    + hub;
                let len = (1.0 - ((at - hub) * 0.6) / (ARM - hub)) * (rng.next() * 0.3 + 0.12);
                let len = if full { len } else { len * 0.6 };
                [at, len, (rng.next() * 0.3 + 0.6) * width]
            })
            .collect();
        let flake = Crystal {
            turn,
            hub,
            width,
            branches,
        };
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            for ix in 0..SIDE {
                let mut hits = 0;
                for j in 0..4 {
                    let sv = ((j as f32 + 0.5) * 0.25 + iy as f32) * 0.031_25 - 1.0;
                    for i in 0..4 {
                        let su = ((i as f32 + 0.5) * 0.25 + ix as f32) * 0.031_25 - 1.0;
                        hits += i32::from(flake.inside(su, sv));
                    }
                }
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let a = flake.folded(u, v);
                let ridge = (a.sin() * (u * u + v * v).sqrt()).abs() / 0.01;
                let ridge = (-ridge * ridge).exp();
                let inner = flake.inside(u + 0.03, v)
                    && flake.inside(u - 0.03, v)
                    && flake.inside(u, v + 0.03)
                    && flake.inside(u, v - 0.03);
                let edge = if inner { 0.0 } else { 1.0 };
                let shade = (edge * 0.3 + 0.62) + ridge * 0.18;
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [hits as f32 * 0.0625, shade.clamp(0.02, 1.0)];
                }
            }
        }
    }
}

fn bubbles(out: &mut [Texel]) {
    let mut rng = Lcg(0x0b0b_b1e5);
    for shape in out.chunks_exact_mut(PER_SHAPE) {
        let k = rng.next() * 0.25 * rng.next() + 1.0;
        let hx = -0.35 - rng.next() * 0.15;
        let hy = -0.4 - rng.next() * 0.15;
        for iy in 0..SIDE {
            let v = (iy as f32 + 0.5) * 0.031_25 - 1.0;
            for ix in 0..SIDE {
                let mut hits = 0;
                for j in 0..4 {
                    let sv = ((j as f32 + 0.5) * 0.25 + iy as f32) * 0.031_25 - 1.0;
                    let t = (sv * sv) / k;
                    for i in 0..4 {
                        let su = (ix as f32 + (i as f32 * 0.25 + 0.125)) * 0.031_25 - 1.0;
                        hits += i32::from(1.0 > (t + su * su * k).sqrt() / 0.9);
                    }
                }
                let u = (ix as f32 + 0.5) * 0.031_25 - 1.0;
                let rim = ((u * u * k + (v * v) / k).sqrt() / 0.9).min(1.0).powf(6.0);
                let spot = -((v - hy) * (v - hy) + (u - hx) * (u - hx)) / 0.012;
                let glint = -((u + 0.4) * (u + 0.4) + (v - 0.5) * (v - 0.5)) / 0.02;
                let shade = (rim * 0.55 + 0.03) + spot.exp() + glint.exp() * 0.3;
                if let Some(t) = shape.get_mut(iy * SIDE + ix) {
                    *t = [hits as f32 * 0.0625, shade.clamp(0.02, 1.0)];
                }
            }
        }
    }
}

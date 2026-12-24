use crate::fx::cpu;

pub const INVERSE_STEPS: usize = 10;
const COVER_STEPS: usize = 24;
const COVER_PROBES: usize = 8;
const FAR_FOCUS_M: f32 = 1e9;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coefficients {
    pub k1: f32,
    pub k1_vertical: f32,
    pub k2: f32,
    pub k3: f32,
    pub p1: f32,
    pub p2: f32,
    pub squeeze: f32,
}

impl Coefficients {
    fn factors(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let xs = x / self.squeeze;
        let r2 = xs * xs + y * y;
        let common = self.k2 * r2 * r2 + self.k3 * r2 * r2 * r2;
        [
            1.0 + self.k1 * r2 + common,
            1.0 + self.k1_vertical * r2 + common,
        ]
    }

    fn tangential(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let r2 = x * x + y * y;
        [
            2.0 * self.p1 * x * y + self.p2 * (r2 + 2.0 * x * x),
            self.p1 * (r2 + 2.0 * y * y) + 2.0 * self.p2 * x * y,
        ]
    }

    pub fn forward(&self, n: [f32; 2]) -> [f32; 2] {
        let f = self.factors(n);
        let t = self.tangential(n);
        [n[0] * f[0] + t[0], n[1] * f[1] + t[1]]
    }

    pub fn inverse(&self, d: [f32; 2]) -> [f32; 2] {
        let mut n = d;
        for _ in 0..INVERSE_STEPS {
            let f = self.factors(n);
            let t = self.tangential(n);
            n = [(d[0] - t[0]) / f[0], (d[1] - t[1]) / f[1]];
        }
        n
    }
}

pub fn breathing(
    focus_m: f32,
    reference_m: f32,
    focal_mm: f32,
    amount: f32,
    aspect: f32,
    stabilise: bool,
) -> [f32; 2] {
    if focus_m <= 0.0 || reference_m <= 0.0 {
        return [1.0, 1.0];
    }
    let f = focal_mm / 1000.0;
    let df = (focus_m - f).max(1e-4);
    let dr = (reference_m - f).max(1e-4);
    let ratio = (focus_m * dr) / (reference_m * df);
    let dev = amount * (ratio - 1.0);
    let s = [(1.0 + dev).max(1e-3), (1.0 + dev * aspect).max(1e-3)];
    if stabilise {
        [1.0 / s[0], 1.0 / s[1]]
    } else {
        s
    }
}

pub fn breathing_at_far(
    reference_m: f32,
    focal_mm: f32,
    amount: f32,
    aspect: f32,
    stabilise: bool,
) -> [f32; 2] {
    breathing(
        FAR_FOCUS_M,
        reference_m,
        focal_mm,
        amount,
        aspect,
        stabilise,
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WarpParams {
    pub lens: Coefficients,
    pub centre: [f32; 2],
    pub norm: f32,
    pub zoom: f32,
    pub breathe: [f32; 2],
    pub reverse: bool,
    pub edge: u32,
    pub mix: f32,
}

impl WarpParams {
    pub fn sample(&self, px: f32, py: f32) -> [f32; 2] {
        let [cx, cy] = self.centre;
        let d = [
            (px - cx) / self.norm * self.zoom,
            (py - cy) / self.norm * self.zoom,
        ];
        let s = if self.reverse {
            self.lens.forward(d)
        } else {
            self.lens.inverse(d)
        };
        [
            cx + s[0] / self.breathe[0] * self.norm,
            cy + s[1] / self.breathe[1] * self.norm,
        ]
    }

    fn stretch(&self, px: f32, py: f32) -> ([f32; 2], [f32; 2]) {
        let d = [
            (px - self.centre[0]) / self.norm * self.zoom,
            (py - self.centre[1]) / self.norm * self.zoom,
        ];
        let flat = if self.reverse {
            d
        } else {
            self.lens.inverse(d)
        };
        let h = self.zoom / self.norm;
        let here = self.lens.forward(flat);
        let right = self.lens.forward([flat[0] + h, flat[1]]);
        let below = self.lens.forward([flat[0], flat[1] + h]);
        let bx = [(right[0] - here[0]) / h, (right[1] - here[1]) / h];
        let by = [(below[0] - here[0]) / h, (below[1] - here[1]) / h];
        let (jx, jy) = if self.reverse {
            (bx, by)
        } else {
            let det = bx[0] * by[1] - bx[1] * by[0];
            let inv = if det.abs() < 1e-6 { 0.0 } else { 1.0 / det };
            ([by[1] * inv, -bx[1] * inv], [-by[0] * inv, bx[0] * inv])
        };
        let out = |j: [f32; 2]| {
            [
                j[0] * self.zoom / self.breathe[0],
                j[1] * self.zoom / self.breathe[1],
            ]
        };
        (out(jx), out(jy))
    }

    pub fn lands(&self, x: f32, y: f32) -> [f32; 2] {
        let [cx, cy] = self.centre;
        let u = [
            (x - cx) / self.norm * self.breathe[0],
            (y - cy) / self.norm * self.breathe[1],
        ];
        let d = if self.reverse {
            self.lens.inverse(u)
        } else {
            self.lens.forward(u)
        };
        let zoom = self.zoom.max(1e-3);
        [cx + d[0] / zoom * self.norm, cy + d[1] / zoom * self.norm]
    }

    pub fn cover(&self, fw: f32, fh: f32) -> f32 {
        let (x1, y1) = (fw - 0.5, fh - 0.5);
        let inside = |zoom: f32| {
            let q = WarpParams { zoom, ..*self };
            (0..=COVER_PROBES).all(|i| {
                let t = i as f32 / COVER_PROBES as f32;
                let (x, y) = (0.5 + (x1 - 0.5) * t, 0.5 + (y1 - 0.5) * t);
                [(x, 0.5), (x, y1), (0.5, y), (x1, y)]
                    .iter()
                    .all(|&(px, py)| {
                        let [sx, sy] = q.sample(px, py);
                        (0.5..=x1).contains(&sx) && (0.5..=y1).contains(&sy)
                    })
            })
        };
        if inside(1.0) {
            return 1.0;
        }
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..COVER_STEPS {
            let mid = 0.5 * (lo + hi);
            if inside(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
}

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, p: &WarpParams, matte: &[f32]) {
    let original = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let [sx, sy] = p.sample(px, py);
            let k = cpu::matte_strength(matte, i);
            let (jx, jy) = p.stretch(px, py);
            let (jx, jy) = cpu::matte_stretch(jx, jy, k);
            let v = cpu::spread_tap(
                [cpu::matte_toward(sx, px, k), cpu::matte_toward(sy, py, k)],
                jx,
                jy,
                16.0,
                |x, y| cpu::bilinear_edge(&original, w, h, x, y, p.edge),
            );
            for c in 0..4 {
                rgba[i + c] = original[i + c] * (1.0 - p.mix) + v[c] * p.mix;
            }
        }
    }
}

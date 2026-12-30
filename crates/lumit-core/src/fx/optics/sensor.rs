use crate::fx::{maths, noise};

pub const REC709_TO_AP1: [[f32; 3]; 3] = [
    [0.613_097_4, 0.339_523_15, 0.047_379_45],
    [0.070_193_72, 0.916_353_9, 0.013_452_4],
    [0.020_615_593, 0.109_569_77, 0.869_814_6],
];

pub const AP1_TO_REC709: [[f32; 3]; 3] = [
    [1.705_051, -0.621_792_1, -0.083_258_87],
    [-0.130_256_42, 1.140_804_7, -0.010_548_319],
    [-0.024_003_357, -0.128_968_98, 1.152_972_3],
];

pub const GREY: f32 = 0.18;
pub const REFERENCE_ISO: f32 = 800.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Body {
    pub headroom: f32,
    pub shot: f32,
    pub read: f32,
    pub low_pass: f32,
    pub model: u32,
}

pub const BODIES: [Body; 8] = [
    Body {
        headroom: 7.6,
        shot: 3e-5,
        read: 1e-6,
        low_pass: 0.5,
        model: 0,
    },
    Body {
        headroom: 9.3,
        shot: 2e-5,
        read: 5e-7,
        low_pass: 0.45,
        model: 0,
    },
    Body {
        headroom: 6.5,
        shot: 6e-5,
        read: 3e-6,
        low_pass: 0.4,
        model: 0,
    },
    Body {
        headroom: 6.0,
        shot: 5e-5,
        read: 2e-6,
        low_pass: 0.3,
        model: 0,
    },
    Body {
        headroom: 3.5,
        shot: 4e-4,
        read: 3e-5,
        low_pass: 0.15,
        model: 0,
    },
    Body {
        headroom: 4.0,
        shot: 2.5e-4,
        read: 2e-5,
        low_pass: 0.15,
        model: 1,
    },
    Body {
        headroom: 2.5,
        shot: 2e-4,
        read: 1e-5,
        low_pass: 0.6,
        model: 1,
    },
    Body {
        headroom: 2.5,
        shot: 8e-4,
        read: 8e-5,
        low_pass: 0.1,
        model: 2,
    },
];

pub fn body(i: u32) -> Body {
    BODIES.get(i as usize).copied().unwrap_or(BODIES[0])
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sensor {
    pub gains: [f32; 3],
    pub clip: f32,
    pub hue_path: f32,
    pub purity: f32,
    pub shot: f32,
    pub read: f32,
    pub chroma: f32,
    pub inv_size: f32,
    pub inv_chroma_size: f32,
    pub seed: u32,
    pub tick: i32,
    pub low_pass: f32,
    pub dust: [[f32; 4]; DUST],
    pub dust_depth: [f32; DUST],
    pub origin: [i32; 2],
    pub debayer: f32,
    pub model: u32,
    pub mix: f32,
}

pub const DUST: usize = 16;

pub type Kernel = [[[f32; 25]; 3]; 4];

pub fn kernel(model: u32) -> Kernel {
    let tap = |dx: i32, dy: i32| ((dy + 2) * 5 + dx + 2) as usize;
    let put = |taps: &[(i32, i32, f32)]| {
        let mut k = [0.0f32; 25];
        for &(dx, dy, w) in taps {
            k[tap(dx, dy)] += w;
        }
        k
    };
    let own = put(&[(0, 0, 1.0)]);
    let [green, row, col, opposite] = if model == 1 {
        [
            put(&[(1, 0, 0.25), (-1, 0, 0.25), (0, 1, 0.25), (0, -1, 0.25)]),
            put(&[(1, 0, 0.5), (-1, 0, 0.5)]),
            put(&[(0, 1, 0.5), (0, -1, 0.5)]),
            put(&[(1, 1, 0.25), (-1, 1, 0.25), (1, -1, 0.25), (-1, -1, 0.25)]),
        ]
    } else {
        let diag = |w: f32| [(1, 1, w), (-1, 1, w), (1, -1, w), (-1, -1, w)];
        let mut g = vec![(0, 0, 0.5)];
        let mut r = vec![
            (0, 0, 0.625),
            (1, 0, 0.5),
            (-1, 0, 0.5),
            (2, 0, -0.125),
            (-2, 0, -0.125),
        ];
        let mut o = vec![(0, 0, 0.75), (2, 0, -0.1875), (-2, 0, -0.1875)];
        g.extend([(1, 0, 0.25), (-1, 0, 0.25), (0, 1, 0.25), (0, -1, 0.25)]);
        g.extend([
            (2, 0, -0.125),
            (-2, 0, -0.125),
            (0, 2, -0.125),
            (0, -2, -0.125),
        ]);
        r.extend(diag(-0.125));
        r.extend([(0, 2, 0.0625), (0, -2, 0.0625)]);
        o.extend(diag(0.25));
        o.extend([(0, 2, -0.1875), (0, -2, -0.1875)]);
        let c: Vec<_> = r.iter().map(|&(dx, dy, w)| (dy, dx, w)).collect();
        [put(&g), put(&r), put(&c), put(&o)]
    };
    let mut k = [[[0.0; 25]; 3]; 4];
    for (site, ch) in k.iter_mut().enumerate() {
        let (sx, sy) = ((site & 1) as i32, (site >> 1) as i32);
        *ch = if model == 2 {
            [
                put(&[(-sx, -sy, 1.0)]),
                put(&[(1 - sx, -sy, 1.0)]),
                put(&[(1 - sx, 1 - sy, 1.0)]),
            ]
        } else {
            [
                [own, row, col, opposite][site],
                [green, own, own, green][site],
                [opposite, col, row, own][site],
            ]
        };
    }
    k
}

pub fn dust(seed: u32, amount: f32, fstop: f32, w: u32, h: u32) -> ([[f32; 4]; DUST], [f32; DUST]) {
    let (fw, fh) = (w as f32, h as f32);
    let pen = fw * 0.04 / fstop.max(0.5);
    let mut spots = [[0.0; 4]; DUST];
    let mut depth = [0.0; DUST];
    for (i, (spot, d)) in spots.iter_mut().zip(depth.iter_mut()).enumerate() {
        let r = |k: u32| noise::hash01(seed, 64 + k, i as i32, 0, 0);
        let s = fw * (0.002 + 0.004 * r(2));
        *spot = [r(0) * fw, r(1) * fh, s + pen, 0.5 / pen];
        *d = amount * (0.3 + 0.7 * r(3)) * (s / (s + pen)).powi(2);
    }
    (spots, depth)
}

pub(crate) fn mul(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

pub fn gauss(h: u32, lane: u32) -> f32 {
    let (a, b) = (
        maths::splitmix32(h ^ (lane * 2)),
        maths::splitmix32(h ^ (lane * 2 + 1)),
    );
    let u = |v: u32| (v & 65_535) as f32 / 65_536.0 + (v >> 16) as f32 / 65_536.0;
    ((u(a) + u(b)) * 2.0 - 4.0) * 0.866_025_4
}

impl Sensor {
    pub fn clip(&self, c: [f32; 3]) -> [f32; 3] {
        let l = self.clip;
        let m = c[0].max(c[1]).max(c[2]);
        let k = if m > l { l / m } else { 1.0 };
        let c = c.map(|v| {
            let per = v.min(l);
            per + (v * k - per) * self.hue_path
        });
        let m = c[0].max(c[1]).max(c[2]);
        let t = ((m / l - 0.5) * 2.0).clamp(0.0, 1.0);
        let t = t * t * (3.0 - 2.0 * t) * self.purity;
        c.map(|v| v + (m - v) * t)
    }

    pub fn pixel(&self, rgba: [f32; 4], x: u32, y: u32) -> [f32; 4] {
        let a = rgba[3];
        let u = if a > 0.0 {
            [rgba[0] / a, rgba[1] / a, rgba[2] / a]
        } else {
            [0.0; 3]
        };
        let mut c = self.clip(mul(&REC709_TO_AP1, [0, 1, 2].map(|i| u[i] * self.gains[i])));
        if self.shot > 0.0 || self.read > 0.0 {
            let [left, top] = self.origin;
            let (px, py) = (
                (x as i32 - left) as f32 + 0.5,
                (y as i32 - top) as f32 + 0.5,
            );
            let (lx, ly) = (
                (px * self.inv_size).floor() as i32,
                (py * self.inv_size).floor() as i32,
            );
            let (cx, cy) = (
                (px * self.inv_chroma_size).floor() as i32,
                (py * self.inv_chroma_size).floor() as i32,
            );
            let hl = maths::lattice_hash(self.seed, 0, lx, ly, self.tick);
            let hc = maths::lattice_hash(self.seed, 1, cx, cy, self.tick);
            let luma = gauss(hl, 0) * (1.0 - self.chroma).sqrt();
            for (i, v) in c.iter_mut().enumerate() {
                let n = luma + gauss(hc, i as u32) * self.chroma.sqrt();
                *v += (self.shot * v.max(0.0) + self.read).sqrt() * n;
            }
        }
        let out = mul(&AP1_TO_REC709, c);
        [out[0] * a, out[1] * a, out[2] * a, a]
    }
}

pub fn dust_at(dust: &[[f32; 4]; DUST], depth: &[f32; DUST], x: u32, y: u32) -> f32 {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let mut f = 1.0;
    for (s, &d) in dust.iter().zip(depth) {
        if d > 0.0 {
            let r = ((px - s[0]).powi(2) + (py - s[1]).powi(2)).sqrt();
            let t = ((s[2] - r) * s[3]).clamp(0.0, 1.0);
            f *= 1.0 - d * t * t * (3.0 - 2.0 * t);
        }
    }
    f
}

fn reflect(i: i32, n: u32) -> usize {
    let n = n as i32;
    let i = if i < 0 {
        -i
    } else if i >= n {
        2 * (n - 1) - i
    } else {
        i
    };
    i.clamp(0, n - 1) as usize
}

pub fn apply_cpu(rgba: &mut [f32], w: u32, h: u32, s: &Sensor) {
    if s.mix == 0.0 || w == 0 || h == 0 {
        return;
    }
    let src = rgba.to_vec();
    let at = |img: &[f32], x: i32, y: i32| -> [f32; 4] {
        let i = (y.clamp(0, h as i32 - 1) as usize * w as usize
            + x.clamp(0, w as i32 - 1) as usize)
            * 4;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    };
    let f = s.low_pass;
    let taps = [(-1, f * 0.5), (0, 1.0 - f), (1, f * 0.5)];
    let mut sensed = vec![0.0f32; src.len()];
    for y in 0..h {
        for x in 0..w {
            let mut px = at(&src, x as i32, y as i32);
            if f > 0.0 {
                px = [0.0; 4];
                for (dy, wy) in taps {
                    for (dx, wx) in taps {
                        let q = at(&src, x as i32 + dx, y as i32 + dy);
                        for k in 0..4 {
                            px[k] += q[k] * wx * wy;
                        }
                    }
                }
            }
            let d = dust_at(&s.dust, &s.dust_depth, x, y);
            let i = ((y * w + x) * 4) as usize;
            let held = if px[3] > 0.0 { src[i + 3] / px[3] } else { 0.0 };
            let seen = s.pixel([px[0] * d, px[1] * d, px[2] * d, px[3]], x, y);
            sensed[i..i + 4].copy_from_slice(&seen.map(|v| v * held));
        }
    }
    let k = kernel(s.model);
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let mut out = [sensed[i], sensed[i + 1], sensed[i + 2]];
            if s.debayer > 0.0 {
                let [left, top] = s.origin;
                let site = |x: i32, y: i32| (((y - top) & 1) * 2 + ((x - left) & 1)) as usize;
                let mut m = [0.0f32; 25];
                for (t, v) in m.iter_mut().enumerate() {
                    let (mx, my) = (x as i32 + t as i32 % 5 - 2, y as i32 + t as i32 / 5 - 2);
                    let (rx, ry) = (reflect(mx, w), reflect(my, h));
                    let ch = [0, 1, 1, 2][site(rx as i32, ry as i32)];
                    *v = sensed[(ry * w as usize + rx) * 4 + ch];
                }
                for (c, o) in out.iter_mut().enumerate() {
                    let r: f32 = k[site(x as i32, y as i32)][c]
                        .iter()
                        .zip(m)
                        .map(|(a, b)| a * b)
                        .sum();
                    *o += (r - *o) * s.debayer;
                }
                if src[i + 3] < 1e-6 {
                    out = [0.0; 3];
                }
            }
            for c in 0..3 {
                rgba[i + c] = src[i + c] + (out[c] - src[i + c]) * s.mix;
            }
        }
    }
}

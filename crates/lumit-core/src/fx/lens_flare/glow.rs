use super::barrel::barrel_at;
use super::params::{STARBURST_FIELDS, STARBURST_RES};
use super::shape::{LightShape, ShapedLight, SHAPE_SIDE};
use super::trace::starburst_field;

pub const GLARE_CORE_RAD: f32 = 0.02;
pub const RING_ZERO: f32 = 3.831_706;
pub const RING_REACH: f32 = 10.0;
pub const RING_LAMBDA: [f32; 3] = [1.109, 1.0, 0.845];
pub const BLOOM_BAND: f32 = 0.1;

pub const STAR_LEVELS: usize = 6;
pub const GLOW_LEVELS: usize = 6;

pub fn glow_step(w: u32, h: u32) -> u32 {
    ((w.min(h) + 135) / 270).max(2)
}

pub fn glow_cells(half_px: [f32; 2], step: u32) -> [u32; 2] {
    let long = 2.0 * half_px[0].max(half_px[1]);
    let short = 2.0 * half_px[0].min(half_px[1]);
    let across = if short < 0.25 * long { 16.0 } else { 8.0 };
    let cell = (long / across).max((2 * step) as f32);
    half_px.map(|r| {
        let mut n = 1;
        while n < SHAPE_SIDE as u32 && 2.0 * r > 1.5 * n as f32 * cell {
            n *= 2;
        }
        n
    })
}

pub fn glow_level(cell: f32, step: u32) -> usize {
    let mut level = 0;
    let mut at = (4 * step) as f32;
    while level + 1 < GLOW_LEVELS && cell >= at {
        level += 1;
        at *= 2.0;
    }
    level
}

pub fn star_spread(level: usize) -> f32 {
    ((2u32 << (2 * level)) - 1) as f32 * 0.25
}

pub fn airy(x: f32) -> f32 {
    let a = x.abs();
    let j = if a <= 3.0 {
        let y = (a / 3.0) * (a / 3.0);
        2.0 * (0.5
            + y * (-0.562_499_8
                + y * (0.210_935_73
                    + y * (-0.039_542_89
                        + y * (0.004_433_19 + y * (-0.000_317_61 + y * 0.000_011_09))))))
    } else {
        let y = 3.0 / a;
        let f = 0.797_884_6
            + y * (0.000_001_56
                + y * (0.016_596_67
                    + y * (0.000_171_05
                        + y * (-0.002_495_11 + y * (0.001_136_53 - y * 0.000_200_33)))));
        let t = a - 2.356_194_5
            + y * (0.124_996_12
                + y * (0.000_056_5
                    + y * (-0.006_378_79
                        + y * (0.000_743_48 + y * (0.000_798_24 - y * 0.000_291_66)))));
        2.0 * f * t.cos() / (a * a.sqrt())
    };
    j * j
}

fn airy_soft(x: f32, soft: f32) -> f32 {
    let keep = (-2.0 * soft * soft).exp();
    if keep == 1.0 {
        return airy(x);
    }
    let mean = |s2: f32| {
        let (tail, core) = (2.13 * s2 + 1.75, s2 + 1.71);
        let r2 = x * x + tail;
        1.273 / (r2 * r2.sqrt()) + (2.0 - 1.273 / tail.sqrt()) / core * (-0.5 * x * x / core).exp()
    };
    mean(soft * soft) + keep * (airy(x) - mean(0.0))
}

fn glare_soft(x: f32, soft: f32) -> f32 {
    let q = 1.225 * soft;
    let g = 1.0 / (1.0 + (x * x + q * q).sqrt());
    if q <= 0.0 {
        return g * g;
    }
    let out = soft * (1.3 * soft + 3.16);
    g * g + (q.ln_1p() - q / (1.0 + q)) / out * (-0.5 * x * x / out).exp()
}

pub(crate) struct Veil {
    pub(crate) glare: f32,
    pub(crate) rings: f32,
    pub(crate) ring_rad: f32,
    pub(crate) bloom: f32,
    pub(crate) barrel: [f32; 3],
    pub(crate) edges: u32,
    pub(crate) focal_px: f32,
    pub(crate) squeeze: f32,
    pub(crate) fscale: f32,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

impl Veil {
    pub(crate) fn at(&self, px: f32, py: f32, pos: [f32; 2], soft: f32) -> [f32; 3] {
        let (lx, ly) = (pos[0] * self.w, pos[1] * self.h);
        let rx = (px - lx) / self.squeeze;
        let ry = py - ly;
        let per = 1.0 / self.fscale / self.focal_px;
        let theta = (rx * rx + ry * ry).sqrt() * per;
        let blur = soft * per;
        let mut base = 0.0;
        if self.glare > 0.0 {
            base = self.glare * glare_soft(theta / GLARE_CORE_RAD, blur / GLARE_CORE_RAD);
        }
        if self.bloom > 0.0 {
            let s = BLOOM_BAND * self.w.min(self.h);
            let more = 2.0 * soft * soft / (s * s);
            let (wide, long) = (1.0 + more, 1.0 + 0.25 * more);
            let mut b = 0.0;
            for e in 0..4u32 {
                if self.edges & (1 << e) == 0 {
                    continue;
                }
                let (out, inward, along) = match e {
                    0 => (-lx, px, py - ly),
                    1 => (lx - self.w, self.w - px, py - ly),
                    2 => (-ly, py, px - lx),
                    _ => (ly - self.h, self.h - py, px - lx),
                };
                let (o, t) = (out / s, along / (2.0 * s));
                b += (-o * o / wide - t * t / long - inward.max(0.0) / (0.5 * s)).exp()
                    / (wide * long).sqrt();
            }
            base += self.bloom * b;
        }
        let mut v = [base; 3];
        if self.barrel.iter().any(|&b| b > 0.0) {
            let b = barrel_at(px, py, lx, ly, self.w, self.h, self.squeeze, soft);
            for ((o, k), b) in v.iter_mut().zip(self.barrel).zip(b) {
                *o += k * b;
            }
        }
        if self.rings > 0.0 && theta < RING_REACH * self.ring_rad + 3.0 * blur {
            for (c, out) in v.iter_mut().enumerate() {
                let per = RING_ZERO / (self.ring_rad * RING_LAMBDA[c]);
                let (k, s) = (theta * per, blur * per);
                let a = airy_soft(k * 0.9, s) + airy_soft(k, s) + airy_soft(k * 1.1, s);
                *out += self.rings * a / 3.0;
            }
        }
        v
    }

    fn drawn(&self) -> bool {
        self.focal_px > 0.0
            && (self.glare > 0.0
                || self.rings > 0.0
                || self.bloom > 0.0
                || self.barrel.iter().any(|&b| b > 0.0))
    }
}

pub(crate) struct Star {
    levels: Vec<Vec<f32>>,
    pub(crate) intensity: f32,
    pub(crate) half: f32,
    pub(crate) squeeze: f32,
    pub(crate) aspect: f32,
}

impl Star {
    pub(crate) fn new(atlas: &[f32], intensity: f32, half: f32, squeeze: f32, aspect: f32) -> Self {
        let res = STARBURST_RES as usize;
        let ready = atlas.len() >= STARBURST_FIELDS * res * res * 3;
        let on = ready && intensity > 0.0 && half > 0.0;
        let mut levels = Vec::new();
        if on {
            levels.push(atlas[..STARBURST_FIELDS * res * res * 3].to_vec());
            while levels.len() < STAR_LEVELS {
                let from = &levels[levels.len() - 1];
                levels.push(halved(from, res >> (levels.len() - 1)));
            }
        }
        Self {
            levels,
            intensity,
            half,
            squeeze,
            aspect,
        }
    }

    fn drawn(&self) -> bool {
        !self.levels.is_empty()
    }

    pub(crate) fn at(&self, rel: [f32; 2], pos: [f32; 2], soft: f32) -> [f32; 3] {
        let (field, az) = starburst_field(pos, self.aspect);
        let (sa, ca) = az.sin_cos();
        let x = rel[0] / self.squeeze;
        let uv = [x * ca + rel[1] * sa, -x * sa + rel[1] * ca].map(|v| v / self.half * 0.5 + 0.5);
        let last = (STARBURST_RES - 1) as f32;
        let texel = 2.0 * self.half / last;
        let spread = (soft / texel / self.squeeze.min(1.0)).powi(2);
        let at = field * (STARBURST_FIELDS - 1) as f32;
        let s0 = (at.floor() as usize).min(STARBURST_FIELDS - 1);
        let s1 = (s0 + 1).min(STARBURST_FIELDS - 1);
        let ts = at - s0 as f32;
        let mut level = 0;
        while level + 1 < STAR_LEVELS && spread >= star_spread(level) {
            level += 1;
        }
        let from = if level == 0 {
            0.0
        } else {
            star_spread(level - 1)
        };
        let mix = ((spread - from) / (star_spread(level) - from)).clamp(0.0, 1.0);
        let mut out = [0.0; 3];
        for (slice, share) in [(s0, 1.0 - ts), (s1, ts)] {
            if share <= 0.0 {
                continue;
            }
            let fine = if level == 0 {
                self.sharp(uv, slice)
            } else {
                self.smooth(uv, slice, level - 1)
            };
            let wide = if mix > 0.0 {
                self.smooth(uv, slice, level)
            } else {
                [0.0; 3]
            };
            for c in 0..3 {
                out[c] += share * (fine[c] + (wide[c] - fine[c]) * mix) * self.intensity;
            }
        }
        out
    }

    fn sharp(&self, uv: [f32; 2], slice: usize) -> [f32; 3] {
        if !uv.iter().all(|v| (0.0..=1.0).contains(v)) {
            return [0.0; 3];
        }
        let res = STARBURST_RES as usize;
        let [fx, fy] = uv.map(|v| v * (res - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(res - 1), (y0 + 1).min(res - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let base = slice * res * res;
        let tap = |x: usize, y: usize, c: usize| self.levels[0][(base + y * res + x) * 3 + c];
        [0, 1, 2].map(|c| {
            let a = tap(x0, y0, c) * (1.0 - tx) + tap(x1, y0, c) * tx;
            let b = tap(x0, y1, c) * (1.0 - tx) + tap(x1, y1, c) * tx;
            a * (1.0 - ty) + b * ty
        })
    }

    fn smooth(&self, uv: [f32; 2], slice: usize, level: usize) -> [f32; 3] {
        let res = (STARBURST_RES as usize) >> level;
        let t = uv.map(|v| (v * (STARBURST_RES - 1) as f32 + 0.5) / (1 << level) as f32);
        let (xs, ys) = (taps(t[0]), taps(t[1]));
        let base = slice * res * res;
        let mut out = [0.0; 3];
        for (y, wy) in ys {
            for (x, wx) in xs {
                if x < 0 || y < 0 || x >= res as i32 || y >= res as i32 {
                    continue;
                }
                let at = (base + y as usize * res + x as usize) * 3;
                for (o, v) in out.iter_mut().zip(&self.levels[level][at..]) {
                    *o += v * wx * wy;
                }
            }
        }
        out
    }
}

fn taps(t: f32) -> [(i32, f32); 3] {
    let i = t.floor();
    let d = t - i - 0.5;
    let i = i as i32;
    [
        (i - 1, 0.5 * (0.5 - d) * (0.5 - d)),
        (i, 0.75 - d * d),
        (i + 1, 0.5 * (0.5 + d) * (0.5 + d)),
    ]
}

fn halved(from: &[f32], res: usize) -> Vec<f32> {
    use rayon::prelude::*;
    let half = res / 2;
    let mut out = vec![0.0; from.len() / 4];
    out.par_chunks_mut(half * 3)
        .enumerate()
        .for_each(|(row, line)| {
            let (slice, y) = (row / half, row % half);
            for x in 0..half {
                for (j, wy) in [0.125, 0.375, 0.375, 0.125].into_iter().enumerate() {
                    for (i, wx) in [0.125, 0.375, 0.375, 0.125].into_iter().enumerate() {
                        let (sx, sy) = (2 * x + i, 2 * y + j);
                        if sx < 1 || sy < 1 || sx > res || sy > res {
                            continue;
                        }
                        let at = ((slice * res + sy - 1) * res + sx - 1) * 3;
                        for c in 0..3 {
                            line[x * 3 + c] += from[at + c] * wx * wy;
                        }
                    }
                }
            }
        });
    out
}

struct Spot {
    pos: [f32; 2],
    rgb: [f32; 3],
    soft: f32,
}

fn lit_by(star: &Star, veil: &Veil, spot: &Spot, px: f32, py: f32) -> [f32; 3] {
    let mut out = [0.0; 3];
    if star.drawn() {
        let rel = [px - spot.pos[0] * veil.w, py - spot.pos[1] * veil.h];
        out = star.at(rel, spot.pos, spot.soft);
    }
    if veil.drawn() {
        let v = veil.at(px, py, spot.pos, spot.soft);
        out = [0, 1, 2].map(|c| out[c] + v[c]);
    }
    [0, 1, 2].map(|c| out[c] * spot.rgb[c])
}

pub(crate) struct Glow<'a> {
    star: &'a Star,
    veil: &'a Veil,
    points: Vec<Spot>,
    step: f32,
    size: [usize; 2],
    soft: Vec<[f32; 3]>,
}

fn soft_of(shape: &LightShape, blur: [f32; 3], raster: [f32; 2]) -> f32 {
    let across = blur[0].hypot(blur[1]) * shape.half[0] * raster[0];
    let down = blur[1].hypot(blur[2]) * shape.half[1] * raster[1];
    across.max(down)
}

impl<'a> Glow<'a> {
    pub(crate) fn new(
        star: &'a Star,
        veil: &'a Veil,
        lights: &[ShapedLight],
        w: u32,
        h: u32,
    ) -> Self {
        use rayon::prelude::*;
        let raster = [w as f32, h as f32];
        let step = glow_step(w, h);
        let mut points = Vec::new();
        let mut spots: Vec<Vec<Spot>> = (0..GLOW_LEVELS).map(|_| Vec::new()).collect();
        for ShapedLight { light, shape } in lights {
            if light.rgb.iter().all(|&c| c <= 0.0) {
                continue;
            }
            let half = [0, 1].map(|k| shape.half[k] * raster[k]);
            let n = glow_cells(half, step);
            let whole = n == [1; 2];
            let cell = [0, 1]
                .map(|k| 2.0 * half[k] / n[k] as f32)
                .into_iter()
                .fold(0.0, f32::max);
            let level = glow_level(cell, step);
            for y in 0..n[1] as usize {
                for x in 0..n[0] as usize {
                    let c = shape.cell(n.map(|n| n as usize), x, y);
                    if !c.lit() {
                        continue;
                    }
                    let least = if whole {
                        0.0
                    } else {
                        0.75 * (step << level) as f32
                    };
                    let spot = Spot {
                        pos: shape.pos(c.at),
                        rgb: [0, 1, 2].map(|k| light.rgb[k] * c.rgb[k]),
                        soft: soft_of(shape, c.blur, raster).max(least),
                    };
                    if whole {
                        points.push(spot);
                    } else {
                        spots[level].push(spot);
                    }
                }
            }
        }
        let mut coarse: Option<([usize; 2], Vec<[f32; 3]>)> = None;
        for level in (0..GLOW_LEVELS).rev() {
            let d = step << level;
            let size = [w, h].map(|n| n.div_ceil(d) as usize + 2);
            let mut out = vec![[0.0_f32; 3]; size[0] * size[1]];
            out.par_iter_mut().enumerate().for_each(|(k, out)| {
                let at = [k % size[0], k / size[0]].map(|i| i as f32 - 0.5);
                if let Some((size, from)) = &coarse {
                    *out = tap_glow(from, *size, at.map(|v| v * 0.5));
                }
                for spot in &spots[level] {
                    let v = lit_by(star, veil, spot, at[0] * d as f32, at[1] * d as f32);
                    *out = [0, 1, 2].map(|c| out[c] + v[c]);
                }
            });
            coarse = Some((size, out));
        }
        let (size, soft) = coarse.unwrap_or(([0; 2], Vec::new()));
        Self {
            star,
            veil,
            points,
            step: step as f32,
            size,
            soft,
        }
    }

    pub(crate) fn at(&self, px: f32, py: f32) -> [f32; 3] {
        let mut out = tap_glow(&self.soft, self.size, [px / self.step, py / self.step]);
        for spot in &self.points {
            let v = lit_by(self.star, self.veil, spot, px, py);
            out = [0, 1, 2].map(|c| out[c] + v[c]);
        }
        out
    }
}

fn tap_glow(from: &[[f32; 3]], size: [usize; 2], at: [f32; 2]) -> [f32; 3] {
    let (xs, ys) = (taps(at[0] + 1.0), taps(at[1] + 1.0));
    let hold = |i: i32, n: usize| i.clamp(0, n as i32 - 1) as usize;
    let mut out = [0.0; 3];
    for (y, wy) in ys {
        for (x, wx) in xs {
            let v = from[hold(y, size[1]) * size[0] + hold(x, size[0])];
            out = [0, 1, 2].map(|c| out[c] + v[c] * wx * wy);
        }
    }
    out
}

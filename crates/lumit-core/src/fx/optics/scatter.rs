use std::f64::consts::{LN_2, SQRT_2};

use crate::fx::cpu::LUMA;

pub const FIRST_SIGMA: f64 = 1.25;
pub const TINT_OCTAVES: f64 = 6.0;
pub const MAX_LEVELS: usize = 12;
pub const MAX_RADIUS: f32 = 64.0;
const QUADRATURE: usize = 32;
const FAINT: f32 = 1e-5;
const CORE_FOLD: f64 = 0.01;
const STREAK_PASSES: u32 = 6;
const ACROSS_TAPS: i32 = 12;
pub const STREAK_FADE: f32 = 10.0;
pub const RAINBOW: f32 = 0.3;

pub fn level_sigmas(level: usize) -> (f64, f64) {
    let first = FIRST_SIGMA * f64::powi(2.0, level as i32);
    (first, first * SQRT_2)
}

pub fn up_variance(level: usize) -> f64 {
    (f64::powi(4.0, level as i32) - 1.0) / 4.0
}

pub fn blur_plan(levels: usize, stretch: f64) -> Vec<[f64; 3]> {
    let mut plan = Vec::with_capacity(levels);
    let (mut feed, mut scale) = (0.0, 1.0);
    for level in 0..levels {
        let (s1, s2) = level_sigmas(level);
        let (s1, s2) = (s1 * stretch, s2 * stretch);
        let up = up_variance(level);
        let total1 = (s1 * s1 - up) / scale;
        let total2 = (s2 * s2 - up) / scale;
        plan.push([
            (total1 - feed).max(0.0).sqrt(),
            (total2 - total1).max(0.0).sqrt(),
            feed,
        ]);
        feed = (total2 + 0.25) / 4.0;
        scale *= 4.0;
    }
    plan
}

pub fn level_res(level: usize) -> u32 {
    if level == 0 {
        1
    } else {
        level.max(2) as u32
    }
}

pub fn half_plan(first: usize, levels: usize, stretch: f64) -> Vec<[f64; 3]> {
    let mut plan = Vec::with_capacity(levels);
    let mut feed = 0.0625;
    let mut at = 1;
    for level in first..levels {
        let res = level_res(level);
        if res > at {
            feed = (feed + 0.25) / 4.0;
            at = res;
        }
        let (s1, s2) = level_sigmas(level);
        let (s1, s2) = (s1 * stretch, s2 * stretch);
        let up = up_variance(res as usize);
        let scale = f64::powi(4.0, res as i32);
        let total1 = (s1 * s1 - up) / scale;
        let total2 = (s2 * s2 - up) / scale;
        let b1 = (total1 - feed).max(0.0).sqrt();
        let had = feed + b1 * b1;
        let b2 = (total2 - had).max(0.0).sqrt();
        plan.push([b1, b2, feed]);
        feed = had + b2 * b2;
    }
    plan
}

fn density(sigma: f64, core: f64, power: f64) -> f64 {
    let u = core * core / (2.0 * sigma * sigma);
    if u > 0.0 {
        ((0.5 * power - 1.0) * u.ln() - u).exp()
    } else {
        0.0
    }
}

pub fn reach_window(sigma: f64, reach_sigma: f64) -> f64 {
    let t = (sigma / reach_sigma).ln() / LN_2;
    if t <= 0.0 {
        1.0
    } else if t >= 1.0 {
        0.0
    } else {
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

pub fn weights(core: f64, power: f64, reach_sigma: f64, levels: usize) -> Vec<f64> {
    let grid: Vec<f64> = (0..levels.max(1))
        .flat_map(|l| {
            let (a, b) = level_sigmas(l);
            [a, b]
        })
        .collect();
    let step = SQRT_2.ln();
    let q = QUADRATURE as f64;
    let mut out: Vec<f64> = grid
        .iter()
        .map(|&sigma| {
            let total: f64 = (0..QUADRATURE)
                .map(|k| {
                    let x = sigma.ln() + step * ((k as f64 + 0.5) / q - 0.5);
                    density(x.exp(), core, power)
                })
                .sum();
            total * step / q * reach_window(sigma, reach_sigma)
        })
        .collect();
    let x = FIRST_SIGMA.ln() - 0.5 * step;
    let below: f64 = (0..QUADRATURE * 4)
        .map(|k| density((x - step * k as f64 / q).exp(), core, power) * step / q)
        .sum();
    if let Some(first) = out.first_mut() {
        *first += below;
    }
    let total: f64 = out.iter().sum();
    if total.is_nan() || total <= 0.0 {
        out.iter_mut().for_each(|w| *w = 0.0);
        if let Some(first) = out.first_mut() {
            *first = 1.0;
        }
        return out;
    }
    out.iter_mut().for_each(|w| *w /= total);
    out
}

pub fn tint_mix(sigma: f64, core: f64) -> f64 {
    let t = (sigma.max(1e-6) / core.max(1e-6)).ln() / (TINT_OCTAVES * LN_2);
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light {
    pub stops: f32,
    pub threshold: f32,
    pub knee: f32,
    pub response: f32,
    pub weakest: bool,
}

impl Light {
    pub fn lift(&self, c: [f32; 4]) -> ([f32; 4], [f32; 4]) {
        let m = if self.weakest {
            c[0].min(c[1]).min(c[2])
        } else {
            c[0].max(c[1]).max(c[2])
        };
        let s = if self.knee > 0.0 {
            let t = ((m - self.threshold + self.knee) / self.knee).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        } else if m >= self.threshold {
            1.0
        } else {
            0.0
        };
        let gain = (self.stops * s).exp2();
        let lifted = [c[0] * gain, c[1] * gain, c[2] * gain, c[3]];
        let mut light = [lifted[0] * s, lifted[1] * s, lifted[2] * s, c[3] * s];
        let peak = light[0].max(light[1]).max(light[2]);
        if peak > 1.0 {
            let f = peak.powf(self.response - 1.0);
            for v in &mut light[..3] {
                *v *= f;
            }
        }
        (light, lifted)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub core: f32,
    pub falloff: f32,
    pub core_tint: [f32; 3],
    pub wing_tint: [f32; 3],
    pub spread: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    pub res: u32,
    pub blur_x: [f32; 2],
    pub blur_y: [f32; 2],
    pub glow: [[f32; 4]; 2],
    pub filter: [f32; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scatter {
    pub light: Light,
    pub glow: f32,
    pub filter: f32,
    pub filter_tint: [f32; 3],
    pub fireflies: bool,
    pub scatter_only: bool,
    pub mix: f32,
    pub levels: Vec<Level>,
    pub streaks: Option<Streaks>,
    pub map: Option<super::psf::Map>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakPass {
    pub step: f32,
    pub weights: [f32; 5],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Streaks {
    pub lines: Vec<[f32; 2]>,
    pub mode: u32,
    pub squeeze: f32,
    pub passes: Vec<StreakPass>,
    pub across: i32,
    pub across_step: f32,
    pub across_sigma: f32,
    pub rainbow: f32,
    pub norm: f32,
    pub tint: [f32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakShape {
    pub amount: f32,
    pub length: f32,
    pub falloff: f32,
    pub thickness: f32,
    pub count: u32,
    pub mode: u32,
    pub angle: f32,
    pub tint: [f32; 3],
    pub rainbow: f32,
    pub squeeze: f32,
}

pub fn streaks(shape: &StreakShape) -> Option<Streaks> {
    if shape.amount.is_nan() || shape.amount <= 0.0 {
        return None;
    }
    let half = (0.5 * shape.length).max(1.0);
    let passes = (half.ln() / 4f32.ln())
        .ceil()
        .clamp(1.0, STREAK_PASSES as f32) as i32;
    let reach = 4f32.powi(passes) - 1.0;
    let ln_a = -STREAK_FADE * shape.falloff.max(0.5) * std::f32::consts::LN_2 / reach;
    let a = ln_a.exp();
    let total = (1.0 + a) * (1.0 - (ln_a * (reach + 1.0)).exp()) / (1.0 - a).max(1e-12);
    let count = shape.count.clamp(1, 6);
    let turn = std::f32::consts::PI / count as f32;
    let start = if shape.mode == 0 {
        shape.angle.to_radians()
    } else {
        0.0
    };
    let sigma = shape.thickness.max(0.0) * 0.25;
    let across = (2.0 * sigma).ceil().min(ACROSS_TAPS as f32) as i32;
    Some(Streaks {
        lines: (0..count)
            .map(|i| {
                let t = start + turn * i as f32;
                [t.cos(), t.sin()]
            })
            .collect(),
        mode: shape.mode.min(2),
        squeeze: shape.squeeze.max(1.0),
        passes: (0..passes)
            .map(|k| {
                let span = 4f32.powi(k);
                StreakPass {
                    step: half / reach * span,
                    weights: [0.0f32, 1.0, 2.0, 3.0, 4.0].map(|t| (ln_a * t * span).exp()),
                }
            })
            .collect(),
        across,
        across_step: if across > 0 {
            2.0 * sigma / across as f32
        } else {
            0.0
        },
        across_sigma: sigma.max(1e-3),
        rainbow: RAINBOW * shape.rainbow.clamp(0.0, 1.0),
        norm: shape.amount / (count as f32 * total),
        tint: shape.tint,
    })
}

fn streak_dir(s: &Streaks, line: [f32; 2], x: f32, y: f32, w: usize, h: usize) -> [f32; 2] {
    let mut b = [1.0f32, 0.0];
    if s.mode != 0 {
        let v = [x - (w as f32 - 1.0) * 0.5, y - (h as f32 - 1.0) * 0.5];
        let len = (v[0] * v[0] + v[1] * v[1]).sqrt();
        if len > 1e-3 {
            b = [v[0] / len, v[1] / len];
        }
        if s.mode == 2 {
            b = [-b[1], b[0]];
        }
    }
    let [c, sn] = line;
    [b[0] * c + b[1] * sn, -b[0] * sn + b[1] * c]
}

fn streak_tap(src: &Img, s: &Streaks, pos: [f32; 2], off: [f32; 2]) -> [f32; 4] {
    let at = |f: f32| src.bilerp(pos[0] - off[0] * f, pos[1] - off[1] * f);
    if s.rainbow == 0.0 {
        return at(1.0);
    }
    let (r, g, b) = (at(1.0 + s.rainbow), at(1.0), at(1.0 - s.rainbow));
    [r[0], g[1], b[2], g[3]]
}

fn streak_across(
    src: &Img,
    s: &Streaks,
    first: bool,
    pos: [f32; 2],
    off: [f32; 2],
    perp: [f32; 2],
) -> [f32; 4] {
    if !first || s.across == 0 {
        return streak_tap(src, s, pos, off);
    }
    let mut acc = [0.0f32; 4];
    let mut total = 0.0f32;
    for i in -s.across..=s.across {
        let d = i as f32 * s.across_step;
        let g = (-(d * d) / (2.0 * s.across_sigma * s.across_sigma)).exp();
        let v = streak_tap(src, s, [pos[0] + d * perp[0], pos[1] + d * perp[1]], off);
        total += g;
        for (a, c) in acc.iter_mut().zip(v) {
            *a += g * c;
        }
    }
    acc.map(|a| a / total)
}

#[allow(clippy::too_many_arguments)]
fn streak_gather(
    src: &Img,
    s: &Streaks,
    pass: &StreakPass,
    first: bool,
    side: usize,
    pos: [f32; 2],
    dir: [f32; 2],
    perp: [f32; 2],
) -> [f32; 4] {
    let start = usize::from(first && side == 1);
    let mut acc = [0.0f32; 4];
    for (t, wt) in pass.weights.iter().enumerate().skip(start).take(4) {
        let k = t as f32 * pass.step;
        let v = streak_across(src, s, first, pos, [k * dir[0], k * dir[1]], perp);
        for (a, c) in acc.iter_mut().zip(v) {
            *a += wt * c;
        }
    }
    acc
}

fn streak_light(seed: &Img, s: &Streaks) -> Img {
    let (w, h) = (seed.w, seed.h);
    let mut acc = seed.map(w, h, |_, _| [0.0; 4]);
    let last = s.passes.len().saturating_sub(1);
    let flat = Streaks {
        rainbow: 0.0,
        ..s.clone()
    };
    let thin = Streaks {
        across: 0,
        ..s.clone()
    };
    for &line in &s.lines {
        let geo = |x: isize, y: isize| {
            let pos = [x as f32, y as f32];
            let d = streak_dir(s, line, pos[0], pos[1], w, h);
            (pos, [d[0] * s.squeeze, d[1]], [-d[1], d[0]])
        };
        let thick = (s.mode == 0 && s.across >= 2).then(|| {
            seed.map(w, h, |x, y| {
                let (pos, _, perp) = geo(x, y);
                streak_across(seed, &flat, true, pos, [0.0; 2], perp)
            })
        });
        let (seed, s) = thick.as_ref().map_or((seed, s), |t| (t, &thin));
        let mut sides: Option<[Img; 2]> = None;
        for (k, pass) in s.passes.iter().enumerate() {
            let first = k == 0;
            let src = |side: usize| sides.as_ref().and_then(|sd| sd.get(side)).unwrap_or(seed);
            if k == last {
                acc = acc.map(w, h, |x, y| {
                    let (pos, dir, perp) = geo(x, y);
                    let a = acc.at(x, y);
                    let p = streak_gather(src(0), s, pass, first, 0, pos, dir, perp);
                    let n = streak_gather(src(1), s, pass, first, 1, pos, [-dir[0], -dir[1]], perp);
                    [0, 1, 2, 3].map(|c| a[c] + s.norm * (p[c] + n[c]))
                });
            } else {
                let next = [0, 1].map(|side| {
                    seed.map(w, h, |x, y| {
                        let (pos, dir, perp) = geo(x, y);
                        let dir = if side == 1 { [-dir[0], -dir[1]] } else { dir };
                        streak_gather(src(side), s, pass, first, side, pos, dir, perp)
                    })
                });
                sides = Some(next);
            }
        }
    }
    acc
}

pub fn level_count(reach_sigma: f64, w: u32, h: u32) -> usize {
    let need = (2.0 * reach_sigma / FIRST_SIGMA).max(1.0).log2().ceil() as usize + 1;
    let fit = (32 - w.min(h).max(1).leading_zeros()) as usize;
    need.clamp(1, fit.min(MAX_LEVELS))
}

pub fn levels(
    glow: &Shape,
    filter: &Shape,
    reach_sigma: f64,
    squeeze: f64,
    w: u32,
    h: u32,
) -> Vec<Level> {
    let n = level_count(reach_sigma, w, h);
    let core = f64::from(glow.core.max(0.0));
    let power = f64::from(glow.falloff);
    let spread = f64::from(glow.spread);
    let mut lists = [1.0, 0.0, -1.0]
        .map(|k: f64| weights(core * (spread * k).exp2(), power, reach_sigma, n))
        .to_vec();
    lists.push(weights(
        f64::from(filter.core.max(0.0)),
        f64::from(filter.falloff),
        reach_sigma,
        n,
    ));
    let at = |list: &[f64], i: usize| list.get(i).copied().unwrap_or(0.0);
    let first = usize::from(
        n > 1
            && lists
                .iter()
                .all(|list| at(list, 0) + at(list, 1) < CORE_FOLD),
    );
    if first == 1 {
        for list in &mut lists {
            let moved = at(list, 0) + at(list, 1);
            if let Some(w) = list.get_mut(2) {
                *w += moved;
            }
        }
    }
    let bx = half_plan(first, n, squeeze.max(1.0));
    let by = half_plan(first, n, 1.0);
    let mut out: Vec<Level> = (first..n)
        .map(|l| {
            let (s1, s2) = level_sigmas(l);
            let w =
                |c: usize, j: usize| lists.get(c).map_or(0.0, |list| at(list, 2 * l + j)) as f32;
            let glow_at = |j: usize, sigma: f64| {
                let t = tint_mix(sigma, core) as f32;
                let tint =
                    |c: usize| glow.core_tint[c] + (glow.wing_tint[c] - glow.core_tint[c]) * t;
                [
                    w(0, j) * tint(0),
                    w(1, j) * tint(1),
                    w(2, j) * tint(2),
                    w(1, j),
                ]
            };
            let plan = |p: &[[f64; 3]]| {
                p.get(l - first)
                    .map_or([0.0; 2], |b| [b[0] as f32, b[0].hypot(b[1]) as f32])
            };
            Level {
                res: level_res(l),
                blur_x: plan(&bx),
                blur_y: plan(&by),
                glow: [glow_at(0, s1), glow_at(1, s2)],
                filter: [w(3, 0), w(3, 1)],
            }
        })
        .collect();
    let faint = |l: &Level| {
        l.glow
            .iter()
            .flatten()
            .chain(&l.filter)
            .all(|w| w.abs() < FAINT)
    };
    while out.len() > 1 && out.last().is_some_and(faint) {
        out.pop();
    }
    out
}

pub fn taps(sigma: f32) -> i32 {
    (3.0 * sigma).ceil().clamp(0.0, MAX_RADIUS) as i32
}

struct Img {
    w: usize,
    h: usize,
    px: Vec<[f32; 4]>,
}

impl Img {
    fn at(&self, x: isize, y: isize) -> [f32; 4] {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px.get(y * self.w + x).copied().unwrap_or([0.0; 4])
    }

    fn map(&self, w: usize, h: usize, f: impl Fn(isize, isize) -> [f32; 4]) -> Img {
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                px.push(f(x as isize, y as isize));
            }
        }
        Img { w, h, px }
    }

    fn blur(&self, sigma: f32, axis: usize) -> Img {
        let r = taps(sigma);
        if r == 0 {
            return self.map(self.w, self.h, |x, y| self.at(x, y));
        }
        let k: Vec<f32> = (-r..=r)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let sum: f32 = k.iter().sum();
        self.map(self.w, self.h, |x, y| {
            let mut acc = [0.0f32; 4];
            for (i, wt) in (-r..=r).zip(&k) {
                let (dx, dy) = if axis == 0 {
                    (i as isize, 0)
                } else {
                    (0, i as isize)
                };
                let c = self.at(x + dx, y + dy);
                for (a, v) in acc.iter_mut().zip(c) {
                    *a += wt * v;
                }
            }
            acc.map(|a| a / sum)
        })
    }

    fn down(&self, karis: bool) -> Img {
        self.map(self.w.div_ceil(2), self.h.div_ceil(2), |x, y| {
            let mut acc = [0.0f32; 4];
            let mut total = 0.0f32;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let c = self.at(2 * x + dx, 2 * y + dy);
                let wt = if karis {
                    1.0 / (1.0 + c[0].max(c[1]).max(c[2]).max(0.0))
                } else {
                    1.0
                };
                total += wt;
                for (a, v) in acc.iter_mut().zip(c) {
                    *a += wt * v;
                }
            }
            acc.map(|a| a / total)
        })
    }

    fn weigh(g1: &Img, g2: &Img, [w1, w2]: [[f32; 4]; 2]) -> Img {
        g1.map(g1.w, g1.h, |x, y| {
            let (p, q) = (g1.at(x, y), g2.at(x, y));
            [0, 1, 2, 3].map(|i| w1[i] * p[i] + w2[i] * q[i])
        })
    }

    fn sample(&self, x: isize, y: isize) -> [f32; 4] {
        self.bilerp((x as f32 + 0.5) * 0.5 - 0.5, (y as f32 + 0.5) * 0.5 - 0.5)
    }

    fn bilerp(&self, sx: f32, sy: f32) -> [f32; 4] {
        let (x0, y0) = (sx.floor(), sy.floor());
        let (fx, fy) = (sx - x0, sy - y0);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let (a, b) = (self.at(x0, y0), self.at(x0 + 1, y0));
        let (d, e) = (self.at(x0, y0 + 1), self.at(x0 + 1, y0 + 1));
        [0, 1, 2, 3].map(|i| {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = d[i] + (e[i] - d[i]) * fx;
            top + (bottom - top) * fy
        })
    }

    fn up_add(&self, near: &Img) -> Img {
        near.map(near.w, near.h, |x, y| {
            let (c, n) = (self.sample(x, y), near.at(x, y));
            [0, 1, 2, 3].map(|i| c[i] + n[i])
        })
    }
}

fn pyramid(
    seed: Img,
    levels: &[Level],
    karis: bool,
    weight: impl Fn(&Level) -> [[f32; 4]; 2],
) -> Img {
    let mut base = seed.down(karis);
    let (w1, h1) = (base.w, base.h);
    let mut res = 1;
    let mut kept: Vec<(u32, Img)> = Vec::with_capacity(levels.len());
    for lv in levels {
        if lv.res > res {
            base = base.down(false);
            res = lv.res;
        }
        let g1 = base.blur(lv.blur_x[0], 0).blur(lv.blur_y[0], 1);
        let g2 = base.blur(lv.blur_x[1], 0).blur(lv.blur_y[1], 1);
        let mut near = Img::weigh(&g1, &g2, weight(lv));
        if let Some((_, prior)) = kept.pop_if(|(r, _)| *r == lv.res) {
            for (n, p) in near.px.iter_mut().zip(&prior.px) {
                for (a, b) in n.iter_mut().zip(p) {
                    *a += b;
                }
            }
        }
        kept.push((lv.res, near));
        base = g2;
    }
    let finest = kept.first().map_or(1, |k| k.0);
    let mut acc: Option<Img> = None;
    for (_, near) in kept.into_iter().rev() {
        acc = Some(match acc {
            Some(coarse) => coarse.up_add(&near),
            None => near,
        });
    }
    let acc = acc.unwrap_or(base);
    if finest > 1 {
        acc.map(w1, h1, |x, y| acc.sample(x, y))
    } else {
        acc
    }
}

type Seed = ([f32; 4], [f32; 4], f32);

pub fn apply(rgba: &mut [f32], w: u32, h: u32, s: &Scatter, matte: &[f32]) {
    let (w, h) = (w as usize, h as usize);
    if w == 0 || h == 0 || rgba.len() != w * h * 4 || s.mix <= 0.0 {
        return;
    }
    let src: Vec<[f32; 4]> = rgba
        .chunks_exact(4)
        .map(|c| [c[0], c[1], c[2], c[3]])
        .collect();
    let gate = |i: usize| match matte.get(i * 4..i * 4 + 3) {
        Some(m) => (m[0] * LUMA[0] + m[1] * LUMA[1] + m[2] * LUMA[2]).clamp(0.0, 1.0),
        None => 1.0,
    };
    let seeds: Vec<Seed> = src
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let k = gate(i);
            let (light, lifted) = s.light.lift(c.map(|v| v * k));
            (light, lifted, k)
        })
        .collect();
    let plane = |f: &dyn Fn(&Seed) -> [f32; 4]| Img {
        w,
        h,
        px: seeds.iter().map(f).collect(),
    };
    let glow =
        (s.glow != 0.0).then(|| pyramid(plane(&|p| p.0), &s.levels, s.fireflies, |l| l.glow));
    let streak = s.streaks.as_ref().map(|st| {
        (
            streak_light(&plane(&|p| p.0).down(s.fireflies), st),
            st.tint,
        )
    });
    let map = s.map.as_ref().and_then(|m| {
        let super::psf::Source::Builtin(i) = m.source else {
            return None;
        };
        let psf = super::psf::builtin(i)?;
        let light: Vec<[f32; 4]> = seeds.iter().map(|p| p.0).collect();
        let at = &m.at;
        let px = super::psf::spread(&light, w as u32, h as u32, at, &psf.rgba);
        let grid = Img {
            w: at.iw as usize,
            h: at.ih as usize,
            px,
        };
        Some((grid, at.q as f32, m.amount))
    });
    let filter = (s.filter != 0.0).then(|| {
        pyramid(plane(&|p| p.1), &s.levels, s.fireflies, |l| {
            [[l.filter[0]; 4], [l.filter[1]; 4]]
        })
    });
    for (i, (o, out)) in src.iter().zip(rgba.chunks_exact_mut(4)).enumerate() {
        let mut add = [0.0f32; 4];
        if let Some(g) = &glow {
            let v = g.sample((i % w) as isize, (i / w) as isize);
            for c in 0..4 {
                add[c] += s.glow * v[c];
            }
        }
        if let Some((g, tint)) = &streak {
            let v = g.sample((i % w) as isize, (i / w) as isize);
            for c in 0..3 {
                add[c] += tint[c] * v[c];
            }
            add[3] += v[3];
        }
        if let Some((g, q, amount)) = &map {
            let fx = ((i % w) as f32 + 0.5) / q - 0.5;
            let fy = ((i / w) as f32 + 0.5) / q - 0.5;
            let v = g.bilerp(fx, fy);
            for c in 0..4 {
                add[c] += amount * v[c].max(0.0);
            }
        }
        if let Some(f) = &filter {
            let v = f.sample((i % w) as isize, (i / w) as isize);
            let k = seeds.get(i).map_or(1.0, |p| p.2);
            for c in 0..4 {
                let tint = s.filter_tint.get(c).copied().unwrap_or(1.0);
                add[c] += s.filter * (tint * v[c] - k * o[c]);
            }
        }
        let result = if s.scatter_only {
            [add[0], add[1], add[2], add[3].clamp(0.0, 1.0)]
        } else {
            [
                o[0] + add[0],
                o[1] + add[1],
                o[2] + add[2],
                (o[3] + add[3]).clamp(0.0, 1.0),
            ]
        };
        for c in 0..4 {
            out[c] = o[c] + (result[c] - o[c]) * s.mix;
        }
    }
}

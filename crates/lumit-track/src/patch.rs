use crate::geom::{self, project, Mat3};
use crate::pyramid::{Plane, Pyramid};
use crate::FramePlane;

const SIDE: usize = 31;
const LIKE: f64 = 0.8;
const LIKE_AGAIN: f64 = 0.94;
const CERTAIN: f64 = 0.95;
const FLAT: f64 = 1e-3;
const STARTS: usize = 3;

pub struct Frame(Pyramid);

impl Frame {
    #[must_use]
    pub fn new(plane: FramePlane<'_>) -> Self {
        let mut pyramid = Pyramid::new();
        let levels = Pyramid::usable_levels(plane.w, plane.h, 8, 12);
        pyramid.fill(plane.luma, plane.w, plane.h, levels);
        Frame(pyramid)
    }

    fn top(&self) -> usize {
        self.0.levels.len().saturating_sub(1)
    }

    fn level(&self, level: usize) -> &Plane {
        &self.0.levels[level.min(self.top())]
    }

    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        (self.level(0).w, self.level(0).h)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Step {
    pub warp: Mat3,
    pub score: f64,
    pub hidden: bool,
}

#[must_use]
pub fn upright(at: [f64; 2], half: f64) -> Mat3 {
    [[half, 0.0, at[0]], [0.0, half, at[1]], [0.0, 0.0, 1.0]]
}

#[derive(Debug, Clone)]
struct Look {
    levels: [usize; 3],
    seen: [Vec<f64>; 3],
}

impl Look {
    fn new(frame: &Frame, warp: &Mat3) -> Self {
        let fine = finest(side(warp) / 2.0).min(frame.top());
        let levels = [fine, fine + 1, fine + 2].map(|l| l.min(frame.top()));
        let sides = [SIDE, SIDE, SIDE.div_ceil(2)];
        let mut seen = [Vec::new(), Vec::new(), Vec::new()];
        for ((out, level), side) in seen.iter_mut().zip(levels).zip(sides) {
            *out = read(frame, level, warp, side);
        }
        Look { levels, seen }
    }

    fn find(&self, frame: &Frame, from: &Mat3, reach: f64) -> (Mat3, f64) {
        let [fine, middle, _] = self.levels;
        let mut best = *from;
        let (mut score, mut rank) = (0.0, f64::MIN);
        for start in self.seek(frame, from, reach) {
            let h = refine(frame, middle, &self.seen[1], &start, Model::Turn, 10);
            let h = refine(frame, fine, &self.seen[0], &h, Model::Turn, 10);
            let far = (h[0][2] - from[0][2]).hypot(h[1][2] - from[1][2]);
            let like = self.likeness(frame, &h);
            if like - 0.02 * far / reach > rank {
                (best, score, rank) = (h, like, like - 0.02 * far / reach);
            }
        }
        (best, score)
    }

    fn likeness(&self, frame: &Frame, warp: &Mat3) -> f64 {
        correlation(&read(frame, self.levels[0], warp, SIDE), &self.seen[0])
    }

    fn seek(&self, frame: &Frame, from: &Mat3, reach: f64) -> Vec<Mat3> {
        let level = self.levels[2];
        let step = (1u64 << level) as f64;
        let n = (reach / step).ceil().clamp(1.0, 64.0) as i32;
        let side = SIDE.div_ceil(2);
        let mut tried = Vec::new();
        for j in -n..=n {
            for i in -n..=n {
                let at = shifted(from, f64::from(i) * step, f64::from(j) * step);
                let like = correlation(&read(frame, level, &at, side), &self.seen[2]);
                tried.push((like, i, j, at));
            }
        }
        tried.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut kept: Vec<(i32, i32, Mat3)> = vec![(0, 0, *from)];
        for (_, i, j, at) in tried {
            if kept.len() > STARTS {
                break;
            }
            let apart = |k: &(i32, i32, Mat3)| (k.0 - i).abs().max((k.1 - j).abs()) > 1;
            if kept.iter().skip(1).all(apart) && (i, j) != (0, 0) {
                kept.push((i, j, at));
            }
        }
        kept.into_iter().map(|k| k.2).collect()
    }
}

pub struct Follower {
    look: Look,
    reach: f64,
    steps: Vec<Step>,
    carried: Vec<Option<Mat3>>,
    gone: u32,
    speed: [f64; 2],
}

impl Follower {
    #[must_use]
    pub fn new(frame: &Frame, placed: &Mat3, reach: f64, from: Step) -> Self {
        Follower {
            look: Look::new(frame, placed),
            reach: reach.max(1.0),
            gone: u32::from(from.hidden),
            steps: vec![from],
            carried: vec![None],
            speed: [0.0; 2],
        }
    }

    #[must_use]
    pub fn last(&self) -> Option<Step> {
        self.steps.last().copied()
    }

    pub fn step(&mut self, before: &Frame, now: &Frame) -> Step {
        let was = self.steps.last().map_or(geom::IDENTITY, |s| s.warp);
        if self.gone == 0 {
            let guess = shifted(&was, self.speed[0], self.speed[1]);
            if let Some(step) = self.looked(now, &guess, &was, self.reach, LIKE) {
                let moved = [step.warp[0][2] - was[0][2], step.warp[1][2] - was[1][2]];
                self.speed = [0, 1].map(|i| 0.5 * moved[i] + 0.5 * self.speed[i]);
                return self.took(step, None);
            }
        }
        let carry = drift(before, now);
        let carried = unit(&geom::mul3(&carry, &was));
        let reach = self.reach * (1.0 + (f64::from(self.gone) / 8.0).min(1.0));
        let enough = if self.gone == 0 { LIKE } else { LIKE_AGAIN };
        if let Some(step) = self.looked(now, &carried, &carried, reach, enough) {
            self.gone = 0;
            self.speed = [0.0; 2];
            return self.took(step, Some(carry));
        }
        self.gone += 1;
        self.speed = [0.0; 2];
        let score = self.look.likeness(now, &carried);
        let step = Step {
            warp: carried,
            score,
            hidden: true,
        };
        self.took(step, Some(carry))
    }

    pub fn skip(&mut self) {
        let warp = self.steps.last().map_or(geom::IDENTITY, |s| s.warp);
        let step = Step {
            warp,
            score: 0.0,
            hidden: true,
        };
        self.took(step, Some(geom::IDENTITY));
    }

    fn looked(
        &self,
        now: &Frame,
        from: &Mat3,
        was: &Mat3,
        reach: f64,
        enough: f64,
    ) -> Option<Step> {
        let (warp, score) = self.look.find(now, from, reach);
        let grew = side(&warp) / side(was);
        let jump = (warp[0][2] - from[0][2]).hypot(warp[1][2] - from[1][2]);
        let found = score > enough
            && grew > 0.7
            && grew < 1.4
            && (score > CERTAIN || self.gone > 0 || jump < 0.25 * self.reach);
        found.then_some(Step {
            warp,
            score,
            hidden: false,
        })
    }

    fn took(&mut self, step: Step, carry: Option<Mat3>) -> Step {
        self.steps.push(step);
        self.carried.push(carry);
        step
    }

    #[must_use]
    pub fn finish(mut self) -> Vec<Step> {
        let mut i = 1;
        while i < self.steps.len() {
            if !self.steps[i].hidden {
                i += 1;
                continue;
            }
            let Some(found) = (i..self.steps.len()).find(|&j| !self.steps[j].hidden) else {
                break;
            };
            let mut back = self.steps[found].warp;
            let length = (found - i + 1) as f64;
            for k in (i..found).rev() {
                let carry = self.carried[k + 1].unwrap_or(geom::IDENTITY);
                let Some(undone) = geom::invert3(&carry) else {
                    break;
                };
                back = unit(&geom::mul3(&undone, &back));
                let share = (k - i + 1) as f64 / length;
                self.steps[k].warp = blended(&self.steps[k].warp, &back, share);
            }
            i = found + 1;
        }
        self.steps
    }
}

#[must_use]
pub fn joined(from_start: &[Step], from_end: &[Step]) -> Vec<Step> {
    let last = from_start.len().saturating_sub(1).max(1) as f64;
    let both = from_start.iter().zip(from_end).enumerate();
    both.map(|(i, (a, b))| Step {
        warp: blended(&a.warp, &b.warp, i as f64 / last),
        score: a.score.max(b.score),
        hidden: a.hidden && b.hidden,
    })
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    Move,
    Turn,
}

impl Model {
    fn knobs(self) -> usize {
        match self {
            Model::Move => 2,
            Model::Turn => 4,
        }
    }
}

fn grid(side: usize) -> impl Iterator<Item = (f64, f64)> {
    let at = move |i: usize| 2.0 * i as f64 / (side - 1) as f64 - 1.0;
    (0..side * side).map(move |k| (at(k % side), at(k / side)))
}

fn finest(half: f64) -> usize {
    let apart = 2.0 * half / (SIDE - 1) as f64;
    apart.max(1.0).log2().floor() as usize
}

fn read(frame: &Frame, level: usize, warp: &Mat3, side: usize) -> Vec<f64> {
    let plane = frame.level(level);
    let scale = (1u64 << level) as f64;
    grid(side)
        .map(|(u, v)| match project(warp, [u, v]) {
            Some([x, y]) => plane.sample(x / scale - 0.5, y / scale - 0.5),
            None => 0.0,
        })
        .collect()
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len().max(1) as f64
}

fn correlation(a: &[f64], b: &[f64]) -> f64 {
    let (ma, mb) = (mean(a), mean(b));
    let (mut ab, mut aa, mut bb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (x, y) = (x - ma, y - mb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    let least = FLAT * FLAT * a.len() as f64;
    if aa < least || bb < least {
        return 0.0;
    }
    ab / (aa * bb).sqrt()
}

fn unit(h: &Mat3) -> Mat3 {
    let w = h[2][2];
    if w == 0.0 || !w.is_finite() {
        return *h;
    }
    h.map(|row| row.map(|v| v / w))
}

fn blended(a: &Mat3, b: &Mat3, share: f64) -> Mat3 {
    let mut out = *a;
    for (row, other) in out.iter_mut().zip(b) {
        for (v, o) in row.iter_mut().zip(other) {
            *v = *v * (1.0 - share) + o * share;
        }
    }
    out
}

fn shifted(h: &Mat3, x: f64, y: f64) -> Mat3 {
    let mut out = *h;
    for i in 0..3 {
        out[0][i] += x * h[2][i];
        out[1][i] += y * h[2][i];
    }
    out
}

fn side(h: &Mat3) -> f64 {
    h[0][0].hypot(h[1][0]) + h[0][1].hypot(h[1][1])
}

struct Sums {
    a: [[f64; 4]; 4],
    b: [f64; 4],
    error: f64,
}

fn refine(
    frame: &Frame,
    level: usize,
    seen: &[f64],
    start: &Mat3,
    model: Model,
    passes: usize,
) -> Mat3 {
    let n = model.knobs();
    let mut damping = 5e-4;
    let mut held = (*start, sums(frame, level, seen, start, model));
    for _ in 0..passes {
        let Some(change) = solved(&held.1, damping, n) else {
            break;
        };
        let next = nudged(&held.0, &change, model);
        if !next.iter().flatten().all(|v| v.is_finite()) {
            break;
        }
        let found = sums(frame, level, seen, &next, model);
        if found.error > held.1.error {
            damping *= 8.0;
            if damping > 50.0 {
                break;
            }
            continue;
        }
        let moved = (next[0][2] - held.0[0][2]).hypot(next[1][2] - held.0[1][2]);
        held = (next, found);
        damping = (damping / 4.0).max(5e-4);
        if moved < 0.01 {
            break;
        }
    }
    held.0
}

fn sums(frame: &Frame, level: usize, seen: &[f64], h: &Mat3, model: Model) -> Sums {
    let n = model.knobs();
    let plane = frame.level(level);
    let scale = (1u64 << level) as f64;
    let here = read(frame, level, h, SIDE);
    let (mh, ms) = (mean(&here), mean(seen));
    let (mut own, mut both) = (0.0, 0.0);
    for (x, y) in here.iter().zip(seen) {
        own += (x - mh) * (x - mh);
        both += (x - mh) * (y - ms);
    }
    let gain = if own > FLAT * FLAT {
        (both / own).clamp(0.4, 2.5)
    } else {
        1.0
    };
    let off: Vec<f64> = (here.iter().zip(seen))
        .map(|(x, y)| gain * (x - mh) - (y - ms))
        .collect();
    let error = off.iter().map(|r| r.abs()).sum::<f64>() / off.len().max(1) as f64;
    let cut = (3.0 * error).max(4.0 / 255.0);
    let mut out = Sums {
        a: [[0.0; 4]; 4],
        b: [0.0; 4],
        error,
    };
    for ((u, v), r) in grid(SIDE).zip(&off) {
        let w = 1.0 / (1.0 + (r / cut) * (r / cut));
        let w = w * w;
        let Some([x, y]) = project(h, [u, v]) else {
            continue;
        };
        let (px, py) = (x / scale - 0.5, y / scale - 0.5);
        let gx = gain * (plane.sample(px + 0.5, py) - plane.sample(px - 0.5, py)) / scale;
        let gy = gain * (plane.sample(px, py + 0.5) - plane.sample(px, py - 0.5)) / scale;
        let pull = match model {
            Model::Move => [gx, gy, 0.0, 0.0],
            Model::Turn => {
                let (dx, dy) = (x - h[0][2], y - h[1][2]);
                let (grow, turn) = (gx * dx + gy * dy, gy * dx - gx * dy);
                [gx, gy, grow, turn]
            }
        };
        for (i, pi) in pull.iter().take(n).enumerate() {
            out.b[i] -= w * pi * r;
            for (k, pk) in pull.iter().take(n).enumerate() {
                out.a[i][k] += w * pi * pk;
            }
        }
    }
    out
}

fn nudged(h: &Mat3, d: &[f64; 4], model: Model) -> Mat3 {
    let mut out = *h;
    match model {
        Model::Move => {}
        Model::Turn => {
            let (grow, turn) = (1.0 + d[2], d[3]);
            for i in 0..2 {
                out[0][i] = grow * h[0][i] - turn * h[1][i];
                out[1][i] = turn * h[0][i] + grow * h[1][i];
            }
        }
    }
    out[0][2] += d[0];
    out[1][2] += d[1];
    out
}

fn solved(sums: &Sums, damping: f64, n: usize) -> Option<[f64; 4]> {
    let (mut a, mut b) = (sums.a, sums.b);
    for (i, row) in a.iter_mut().enumerate().take(n) {
        row[i] *= 1.0 + damping;
    }
    for c in 0..n {
        let pivot = (c..n).max_by(|&i, &k| a[i][c].abs().total_cmp(&a[k][c].abs()))?;
        if a[pivot][c].abs() < 1e-12 {
            return None;
        }
        a.swap(c, pivot);
        b.swap(c, pivot);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            let above = a[c];
            for (to, from) in a[r].iter_mut().zip(above).take(n).skip(c) {
                *to -= f * from;
            }
            b[r] -= f * b[c];
        }
    }
    let mut out = [0.0; 4];
    for r in (0..n).rev() {
        let rest: f64 = (r + 1..n).map(|k| a[r][k] * out[k]).sum();
        out[r] = (b[r] - rest) / a[r][r];
    }
    out.iter().all(|v| v.is_finite()).then_some(out)
}

type Pair = ([f64; 2], [f64; 2]);

#[must_use]
pub fn drift(before: &Frame, now: &Frame) -> Mat3 {
    const ACROSS: usize = 8;
    const DOWN: usize = 5;
    let (w, h) = before.size();
    let (w, h) = (w as f64, h as f64);
    let half = (w / 35.0).max(6.0);
    let fine = finest(half).min(before.top());
    let mut pairs = Vec::with_capacity(ACROSS * DOWN);
    for k in 0..ACROSS * DOWN {
        let at = [
            w * ((k % ACROSS) as f64 + 0.5) / ACROSS as f64,
            h * ((k / ACROSS) as f64 + 0.5) / DOWN as f64,
        ];
        let start = upright(at, half);
        let mut moved = start;
        for level in (fine..=(fine + 3).min(before.top())).rev() {
            let seen = read(before, level, &start, SIDE);
            moved = refine(now, level, &seen, &moved, Model::Move, 8);
        }
        let like = correlation(
            &read(now, fine, &moved, SIDE),
            &read(before, fine, &start, SIDE),
        );
        if like > 0.9 {
            pairs.push((at, [moved[0][2], moved[1][2]]));
        }
    }
    most_agree(&pairs).unwrap_or(geom::IDENTITY)
}

fn most_agree(pairs: &[Pair]) -> Option<Mat3> {
    if pairs.len() < 4 {
        return None;
    }
    let mut kept = pairs.to_vec();
    let mut fit = similarity(&kept)?;
    for _ in 0..4 {
        let off = |p: &Pair| {
            project(&fit, p.0).map_or(f64::MAX, |q| (q[0] - p.1[0]).hypot(q[1] - p.1[1]))
        };
        let mut all: Vec<f64> = pairs.iter().map(off).collect();
        let limit = (geom::median(&mut all)? * 1.8).max(0.7);
        kept = pairs.iter().filter(|p| off(p) <= limit).copied().collect();
        if kept.len() < 4 {
            break;
        }
        fit = similarity(&kept)?;
    }
    Some(fit)
}

#[must_use]
pub fn similarity(pairs: &[Pair]) -> Option<Mat3> {
    let n = pairs.len() as f64;
    if pairs.is_empty() {
        return None;
    }
    let middle = |pick: fn(&Pair) -> [f64; 2]| {
        let sum = pairs.iter().map(pick);
        let sum = sum.fold([0.0; 2], |s, p| [s[0] + p[0], s[1] + p[1]]);
        [sum[0] / n, sum[1] / n]
    };
    let (a, b) = (middle(|p| p.0), middle(|p| p.1));
    let (mut c, mut s, mut all) = (0.0, 0.0, 0.0);
    for (p, q) in pairs {
        let (x, y) = (p[0] - a[0], p[1] - a[1]);
        let (u, v) = (q[0] - b[0], q[1] - b[1]);
        c += x * u + y * v;
        s += x * v - y * u;
        all += x * x + y * y;
    }
    let (c, s) = if all > 1e-9 {
        (c / all, s / all)
    } else {
        (1.0, 0.0)
    };
    Some([
        [c, -s, b[0] - c * a[0] + s * a[1]],
        [s, c, b[1] - s * a[0] - c * a[1]],
        [0.0, 0.0, 1.0],
    ])
}

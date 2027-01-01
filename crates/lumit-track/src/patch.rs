use crate::geom::{self, project, Mat3};
use crate::pyramid::{Plane, Pyramid};
use crate::FramePlane;

const SIDE: usize = 31;
const LIKE: f64 = 0.8;
const LIKE_AGAIN: f64 = 0.94;
const PARTLY: f64 = 0.68;
const CERTAIN: f64 = 0.95;
const FLAT: f64 = 1e-3;
const STARTS: usize = 3;
const ROUND_A_SURFACE: f64 = 1.15;
const SHARP: usize = 61;
const TILES: usize = 8;
const LENIENT: f64 = 0.15;
const NEAR: f64 = 0.008;
const STRAY: f64 = 4.0 / 255.0;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Point,
    Surface,
}

#[must_use]
pub fn upright(at: [f64; 2], half: f64) -> Mat3 {
    [[half, 0.0, at[0]], [0.0, half, at[1]], [0.0, 0.0, 1.0]]
}

#[derive(Debug, Clone)]
struct Look {
    shape: Shape,
    levels: [usize; 3],
    seen: [Vec<f64>; 3],
    open: Vec<f64>,
    sharp: Option<(usize, Vec<f64>, Vec<f64>)>,
}

impl Look {
    fn new(frame: &Frame, warp: &Mat3, shape: Shape) -> Self {
        let warp = &grown(warp, shape.margin());
        let fine = finest(side(warp) / 2.0, SIDE).min(frame.top());
        let levels = [fine, fine + 1, fine + 2].map(|l| l.min(frame.top()));
        let sides = [SIDE, SIDE, SIDE.div_ceil(2)];
        let mut seen = [Vec::new(), Vec::new(), Vec::new()];
        for ((out, level), side) in seen.iter_mut().zip(levels).zip(sides) {
            *out = read(frame, level, warp, side);
        }
        let sharp = (shape == Shape::Surface).then(|| {
            let level = finest(side(warp) / 2.0, SHARP).min(frame.top());
            let seen = read(frame, level, warp, SHARP);
            (level, seen, open(frame, warp, SHARP))
        });
        Look {
            shape,
            levels,
            seen,
            open: open(frame, warp, SIDE),
            sharp,
        }
    }

    fn find(&self, frame: &Frame, from: &Mat3, reach: f64, sure: bool) -> (Mat3, f64) {
        let [fine, middle, _] = self.levels;
        let from = &grown(from, self.shape.margin());
        let mut best = *from;
        let (mut score, mut rank) = (0.0, f64::MIN);
        let looks = |i: usize| (self.seen[i].as_slice(), self.ground());
        for start in self.seek(frame, from, reach) {
            let h = refine(frame, middle, looks(1), &start, None, Model::Turn, 10);
            let h = refine(frame, fine, looks(0), &h, None, Model::Turn, 10);
            let far = (h[0][2] - from[0][2]).hypot(h[1][2] - from[1][2]);
            let like = self.likeness(frame, &h);
            let like_near = like - self.shape.nearness() * far / reach;
            if like_near > rank {
                (best, score, rank) = (h, like, like_near);
            }
        }
        if let Some((level, seen, open)) = &self.sharp {
            let near = sure.then_some(from);
            rank = f64::MIN;
            for start in [*from, best] {
                let h = refine(frame, middle, looks(1), &start, near, Model::Flat, 12);
                let h = refine(frame, fine, looks(0), &h, near, Model::Flat, 12);
                let h = refine(frame, *level, (seen, Some(open)), &h, near, Model::Flat, 8);
                let Some(far) = furthest_apart(&h, from) else {
                    continue;
                };
                let like = self.likeness(frame, &h);
                let like_near = like - self.shape.nearness() * far / reach;
                if like_near > rank {
                    (best, score, rank) = (h, like, like_near);
                }
            }
        }
        (grown(&best, 1.0 / self.shape.margin()), score)
    }

    fn ground(&self) -> Option<&[f64]> {
        (self.shape == Shape::Surface).then_some(self.open.as_slice())
    }

    fn likeness(&self, frame: &Frame, warp: &Mat3) -> f64 {
        if let Some((level, seen, always)) = &self.sharp {
            let usable = both(always, &open(frame, warp, SHARP));
            return agreement(&tiles(&read(frame, *level, warp, SHARP), seen, &usable));
        }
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
    usual: f64,
}

impl Follower {
    #[must_use]
    pub fn new(frame: &Frame, placed: &Mat3, shape: Shape, reach: f64, from: Step) -> Self {
        Follower {
            look: Look::new(frame, placed, shape),
            reach: reach.max(1.0),
            gone: u32::from(from.hidden),
            steps: vec![from],
            carried: vec![None],
            speed: [0.0; 2],
            usual: 1.0,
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
            if let Some(step) = self.looked(now, &guess, &was, self.reach, self.enough()) {
                let moved = [step.warp[0][2] - was[0][2], step.warp[1][2] - was[1][2]];
                self.speed = [0, 1].map(|i| 0.5 * moved[i] + 0.5 * self.speed[i]);
                return self.took(step, None);
            }
        }
        let carry = drift(before, now);
        let carried = unit(&geom::mul3(&carry, &was));
        let reach = self.reach * (1.0 + (f64::from(self.gone) / 8.0).min(1.0));
        let enough = self.enough();
        if let Some(step) = self.looked(now, &carried, &carried, reach, enough) {
            self.gone = 0;
            self.speed = [0.0; 2];
            return self.took(step, Some(carry));
        }
        self.gone += 1;
        self.speed = [0.0; 2];
        let around = grown(&carried, self.look.shape.margin());
        let score = self.look.likeness(now, &around);
        let step = Step {
            warp: carried,
            score,
            hidden: true,
        };
        self.took(step, Some(carry))
    }

    fn enough(&self) -> f64 {
        match (self.look.shape, self.gone) {
            (Shape::Point, 0) => LIKE,
            (Shape::Surface, 0) => PARTLY,
            (Shape::Point, _) => LIKE_AGAIN,
            (Shape::Surface, gone) => {
                (0.97 * self.usual - 0.002 * f64::from(gone)).clamp(LIKE, LIKE_AGAIN)
            }
        }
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
        let (warp, score) = self.look.find(now, from, reach, self.gone == 0);
        let grew = side(&warp) / side(was);
        let jump = match self.look.shape {
            Shape::Point => (warp[0][2] - from[0][2]).hypot(warp[1][2] - from[1][2]),
            Shape::Surface => furthest_apart(&warp, from)?,
        };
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
        if !step.hidden {
            let rate = if step.score < self.usual { 0.03 } else { 0.2 };
            self.usual += rate * (step.score - self.usual);
        }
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
    Flat,
}

impl Shape {
    fn margin(self) -> f64 {
        match self {
            Shape::Point => 1.0,
            Shape::Surface => ROUND_A_SURFACE,
        }
    }
}

impl Shape {
    fn nearness(self) -> f64 {
        match self {
            Shape::Point => 0.02,
            Shape::Surface => 0.25,
        }
    }
}

impl Model {
    fn knobs(self) -> usize {
        match self {
            Model::Move => 2,
            Model::Turn => 4,
            Model::Flat => 8,
        }
    }
}

fn grid(side: usize) -> impl Iterator<Item = (f64, f64)> {
    let at = move |i: usize| 2.0 * i as f64 / (side - 1) as f64 - 1.0;
    (0..side * side).map(move |k| (at(k % side), at(k / side)))
}

fn finest(half: f64, side: usize) -> usize {
    let apart = 2.0 * half / (side - 1) as f64;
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

fn open(frame: &Frame, warp: &Mat3, side: usize) -> Vec<f64> {
    let (w, h) = frame.size();
    let within = |[x, y]: [f64; 2]| x >= 0.0 && y >= 0.0 && x <= w as f64 && y <= h as f64;
    grid(side)
        .map(|(u, v)| f64::from(u8::from(project(warp, [u, v]).is_some_and(within))))
        .collect()
}

fn both(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(a, b)| a * b).collect()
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

fn lit(here: &[f64], seen: &[f64]) -> (f64, f64, f64) {
    let (mh, ms) = (mean(here), mean(seen));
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
    (mh, ms, gain)
}

#[derive(Debug, Clone, Copy, Default)]
struct Tile {
    here: f64,
    seen: f64,
    gain: f64,
    like: f64,
    spread: f64,
}

impl Tile {
    fn unlike(self) -> f64 {
        1.0 - self.like * self.like
    }

    fn cost(self) -> f64 {
        self.spread * self.unlike() * (1.0 + LENIENT) / (self.unlike() + LENIENT)
    }

    fn vote(self) -> f64 {
        ((self.like - 0.6) / 0.3).clamp(0.0, 1.0)
    }

    fn trust(self) -> f64 {
        (LENIENT / (self.unlike() + LENIENT)).powi(2)
    }
}

fn tile_of(k: usize, side: usize) -> usize {
    let across = (side / 5).clamp(3, TILES);
    (k / side) * across / side * TILES + (k % side) * across / side
}

fn tiles(here: &[f64], seen: &[f64], open: &[f64]) -> Vec<Tile> {
    let side = seen.len().isqrt();
    let mut sums = [[0.0f64; 7]; TILES * TILES];
    for (k, ((x, y), w)) in here.iter().zip(seen).zip(open).enumerate() {
        let each = [*w, w * x, w * y, w * x * x, w * y * y, w * x * y, 1.0];
        for (sum, v) in sums[tile_of(k, side)].iter_mut().zip(each) {
            *sum += v;
        }
    }
    let tile = |[n, x, y, xx, yy, xy, all]: &[f64; 7]| {
        if *n < 0.6 * all.max(1.0) {
            return Tile::default();
        }
        let (here, seen) = (x / n, y / n);
        let least = FLAT * FLAT;
        let own = (xx / n - here * here).max(least);
        let spread = (yy / n - seen * seen).max(least);
        let both = (xy / n - here * seen).max(0.0);
        Tile {
            here,
            seen,
            gain: both / own,
            like: (both / (own * spread).sqrt()).min(1.0),
            spread,
        }
    };
    sums.iter().map(tile).collect()
}

fn covered(tiles: &[Tile]) -> f64 {
    let all: f64 = tiles.iter().map(|t| t.spread).sum();
    let agreed: f64 = tiles.iter().map(|t| t.spread * t.vote()).sum();
    1.0 - agreed / all.max(1e-9)
}

fn agreement(tiles: &[Tile]) -> f64 {
    let strength = |t: &Tile| (t.spread.sqrt() - 1.5 / 255.0).max(0.0);
    let all: f64 = tiles.iter().map(strength).sum();
    let votes = |t: &Tile| strength(t) * t.vote();
    let agreed: f64 = tiles.iter().map(votes).sum();
    if all <= 0.0 || agreed <= 0.0 {
        return 0.0;
    }
    let like = tiles.iter().map(|t| votes(t) * t.like).sum::<f64>() / agreed;
    let share = agreed / all;
    if share < 0.3 {
        return share;
    }
    like * (0.8 + 0.2 * share)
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
    if h[2][0] == 0.0 && h[2][1] == 0.0 {
        return h[0][0].hypot(h[1][0]) + h[0][1].hypot(h[1][1]);
    }
    let corners = CORNERS.map(|c| project(h, c).unwrap_or([h[0][2], h[1][2]]));
    let edge = |i: usize| {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        (a[0] - b[0]).hypot(a[1] - b[1])
    };
    (0..4).map(edge).sum::<f64>() / 4.0
}

pub const CORNERS: [[f64; 2]; 4] = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];

fn grown(h: &Mat3, by: f64) -> Mat3 {
    h.map(|[a, b, c]| [a * by, b * by, c])
}

fn furthest_apart(a: &Mat3, b: &Mat3) -> Option<f64> {
    let mut far = 0.0f64;
    for corner in CORNERS {
        let (p, q) = (project(a, corner)?, project(b, corner)?);
        far = far.max((p[0] - q[0]).hypot(p[1] - q[1]));
    }
    far.is_finite().then_some(far)
}

struct Sums {
    a: [[f64; 8]; 8],
    b: [f64; 8],
    error: f64,
}

fn refine(
    frame: &Frame,
    level: usize,
    look: (&[f64], Option<&[f64]>),
    start: &Mat3,
    near: Option<&Mat3>,
    model: Model,
    passes: usize,
) -> Mat3 {
    let n = model.knobs();
    let mut damping = 5e-4;
    let near = near.zip(look.1).map(|(near, always)| {
        let usable = both(always, &open(frame, start, look.0.len().isqrt()));
        let here = read(frame, level, start, look.0.len().isqrt());
        (near, NEAR * covered(&tiles(&here, look.0, &usable)))
    });
    let sums = |h: &Mat3| sums(frame, level, look, h, near, model);
    let mut held = (*start, sums(start));
    for _ in 0..passes {
        let Some(change) = solved(&held.1, damping, n) else {
            break;
        };
        let next = nudged(&held.0, &change, model);
        if !next.iter().flatten().all(|v| v.is_finite()) {
            break;
        }
        let found = sums(&next);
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

fn sums(
    frame: &Frame,
    level: usize,
    (seen, always): (&[f64], Option<&[f64]>),
    h: &Mat3,
    near: Option<(&Mat3, f64)>,
    model: Model,
) -> Sums {
    let n = model.knobs();
    let plane = frame.level(level);
    let scale = (1u64 << level) as f64;
    let side = seen.len().isqrt();
    let here = read(frame, level, h, side);
    let mut pull_back = 0.0;
    let (pulls, error): (Vec<[f64; 4]>, f64) = match always {
        Some(always) => {
            let usable = both(always, &open(frame, h, side));
            let tiles = tiles(&here, seen, &usable);
            let all = tiles.iter().map(|t| t.spread).sum::<f64>().max(1e-9);
            let error = tiles.iter().map(|t| t.cost()).sum::<f64>() / all;
            pull_back =
                all * usable.len() as f64 / (TILES * TILES) as f64 * LENIENT / (1.0 + LENIENT);
            let pull = |(k, ((x, y), w)): (usize, ((&f64, &f64), &f64))| {
                let t = tiles[tile_of(k, side)];
                let lit = x - t.here;
                let off = t.gain * lit - (y - t.seen);
                let usual = 6.0 * t.spread * t.unlike() + STRAY * STRAY;
                [
                    t.gain,
                    off,
                    w * t.trust() / (1.0 + off * off / usual).powi(2),
                    lit,
                ]
            };
            let each = here.iter().zip(seen).zip(&usable).enumerate();
            (each.map(pull).collect(), error)
        }
        None => {
            let (mh, ms, gain) = lit(&here, seen);
            let off = |(x, y): (&f64, &f64)| gain * (x - mh) - (y - ms);
            let off: Vec<f64> = here.iter().zip(seen).map(off).collect();
            let error = off.iter().map(|r| r.abs()).sum::<f64>() / off.len().max(1) as f64;
            let cut = (3.0 * error).max(4.0 / 255.0);
            let pull = |r: &f64| [gain, *r, (1.0 + (r / cut) * (r / cut)).powi(-2), 0.0];
            (off.iter().map(pull).collect(), error)
        }
    };
    let mut out = Sums {
        a: [[0.0; 8]; 8],
        b: [0.0; 8],
        error,
    };
    let mut lights = vec![Light::default(); if always.is_some() { TILES * TILES } else { 0 }];
    for (k, ((u, v), [gain, r, w, lit])) in grid(side).zip(&pulls).enumerate() {
        if *w <= 0.0 {
            continue;
        }
        let Some([x, y]) = project(h, [u, v]) else {
            continue;
        };
        let (px, py) = (x / scale - 0.5, y / scale - 0.5);
        let gx = gain * (plane.sample(px + 0.5, py) - plane.sample(px - 0.5, py)) / scale;
        let gy = gain * (plane.sample(px, py + 0.5) - plane.sample(px, py - 0.5)) / scale;
        let q = h[2][0] * u + h[2][1] * v + h[2][2];
        let pull = match model {
            Model::Move => [gx, gy, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            Model::Turn => {
                let (dx, dy) = (x - h[0][2], y - h[1][2]);
                let (grow, turn) = (gx * dx + gy * dy, gy * dx - gx * dy);
                [gx, gy, grow, turn, 0.0, 0.0, 0.0, 0.0]
            }
            Model::Flat => {
                let (gx, gy) = (gx / q, gy / q);
                let lean = -(gx * x + gy * y);
                [gx * u, gx * v, gx, gy * u, gy * v, gy, lean * u, lean * v]
            }
        };
        for (i, pi) in pull.iter().take(n).enumerate() {
            out.b[i] -= w * pi * r;
            for (k, pk) in pull.iter().take(n).enumerate() {
                out.a[i][k] += w * pi * pk;
            }
        }
        if let Some(light) = lights.get_mut(tile_of(k, side)) {
            light.all += w;
            light.own += w * lit * lit;
            for (i, p) in pull.iter().enumerate() {
                light.level[i] += w * p;
                light.gain[i] += w * p * lit;
            }
        }
    }
    for corner in CORNERS.iter().filter(|_| model == Model::Flat) {
        let Some((near, firm)) = near else {
            break;
        };
        let (Some(now), Some(near)) = (project(h, *corner), project(near, *corner)) else {
            continue;
        };
        let (off, [u, v]) = ([now[0] - near[0], now[1] - near[1]], *corner);
        let far = 1.0 + (off[0] * off[0] + off[1] * off[1]) / 9.0;
        out.error += firm * (far - 1.0) * 9.0 / far;
        let (w, q) = (
            firm * pull_back / (far * far),
            h[2][0] * u + h[2][1] * v + h[2][2],
        );
        for axis in 0..2 {
            let mut pull = [0.0; 8];
            pull[3 * axis..3 * axis + 3].copy_from_slice(&[u / q, v / q, 1.0 / q]);
            pull[6] = -now[axis] * u / q;
            pull[7] = -now[axis] * v / q;
            for i in 0..8 {
                out.b[i] -= w * pull[i] * off[axis];
                for k in 0..8 {
                    out.a[i][k] += w * pull[i] * pull[k];
                }
            }
        }
    }
    for light in lights.iter().filter(|l| l.all > 0.0) {
        let own = light.own.max(FLAT * FLAT * light.all);
        for i in 0..n {
            for k in 0..n {
                let level = light.level[i] * light.level[k] / light.all;
                out.a[i][k] -= level + light.gain[i] * light.gain[k] / own;
            }
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default)]
struct Light {
    all: f64,
    own: f64,
    level: [f64; 8],
    gain: [f64; 8],
}

fn nudged(h: &Mat3, d: &[f64; 8], model: Model) -> Mat3 {
    let mut out = *h;
    match model {
        Model::Move => {}
        Model::Turn => {
            let (grow, turn) = (1.0 + d[2], d[3]);
            for i in 0..2 {
                let (cx, cy) = (h[0][2] * h[2][i], h[1][2] * h[2][i]);
                let (x, y) = (h[0][i] - cx, h[1][i] - cy);
                out[0][i] = grow * x - turn * y + cx;
                out[1][i] = turn * x + grow * y + cy;
            }
            return shifted(&out, d[0], d[1]);
        }
        Model::Flat => {
            for (i, v) in d.iter().enumerate() {
                out[i / 3][i % 3] += v;
            }
            return out;
        }
    }
    out[0][2] += d[0];
    out[1][2] += d[1];
    out
}

fn solved(sums: &Sums, damping: f64, n: usize) -> Option<[f64; 8]> {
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
    let mut out = [0.0; 8];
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
    let fine = finest(half, SIDE).min(before.top());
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
            moved = refine(now, level, (&seen, None), &moved, None, Model::Move, 8);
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

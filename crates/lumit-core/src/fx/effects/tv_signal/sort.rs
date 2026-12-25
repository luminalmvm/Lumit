use std::f64::consts::{PI, TAU};

use super::rows::{FINDER_EDGES, SHOW_MASK, SHOW_SORTED_MAP};
use super::rows::{PATH_CIRCLES, PATH_LINES, PATH_RAYS, SHOW_MAP, SHOW_RESULT, SHOW_RUNS};
use super::stages::{half, measure, put, px, straight};
use super::TvSignal;

pub const IN_RUN: u32 = 1 << 31;
pub const INDEX: u32 = (1 << 24) - 1;
const FARTHEST: f32 = 16.0;
const SPARE: f64 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SortPlan {
    pub size: [u32; 2],
    pub middle: [f32; 2],
    pub path: u32,
    pub cos: f32,
    pub sin: f32,
    pub centre: [f32; 2],
    pub line_w: u32,
    pub line_h: u32,
    pub cell: u32,
    pub lines: u32,
    pub trigger: u32,
    pub key: u32,
    pub tie: u32,
    pub edge: Option<f32>,
    pub lower: f32,
    pub upper: f32,
    pub shortest: u32,
    pub longest: u32,
    pub falling: bool,
    pub show: u32,
    pub turn: u32,
    pub progress: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stretch {
    pub line: u32,
    pub first: u32,
    pub count: u32,
    pub at: u32,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stretches {
    pub starts: Vec<u32>,
    pub list: Vec<Stretch>,
    pub cells: u32,
}

impl Stretches {
    #[must_use]
    pub fn place(&self, line: u32, cell: u32) -> Option<usize> {
        let [from, to] = [line, line + 1].map(|k| self.starts[k as usize] as usize);
        let holds = |s: &&Stretch| cell >= s.first && cell - s.first < s.count;
        let s = self.list[from..to].iter().find(holds)?;
        Some((s.at + cell - s.first) as usize)
    }
}

#[must_use]
pub fn circle_steps(k: u32, cell: u32) -> u32 {
    let across = (2 * u64::from(k) + 1) * u64::from(cell);
    ((across * 355).div_ceil(113)).clamp(8, u64::from(INDEX)) as u32
}

impl TvSignal {
    pub(super) fn sorting(self, w: u32, h: u32, frame: [i32; 4], amount: f32) -> SortPlan {
        let path = self.sort_path.min(PATH_CIRCLES);
        let cell = (self.sort_cell.round() as u32).clamp(1, 1000);
        let (sin, cos) = self.sort_angle.to_radians().sin_cos();
        let (wf, hf) = (w as f32, h as f32);
        let centre = near_enough([self.sort_centre_x, self.sort_centre_y], wf, hf);
        let far = |c: f32, size: f32| c.abs().max((size - c).abs());
        let reach = far(centre[0], wf).hypot(far(centre[1], hf)).ceil().max(1.0) as u32;
        let [left, top, fw, fh] = frame.map(|v| v as f32);
        let near = far(centre[0] - left, fw).hypot(far(centre[1] - top, fh));
        let turn = (2 * (fw + fh) as u32)
            .max(3 * near.ceil().max(1.0) as u32)
            .max(4);
        let middle = [left + fw * 0.5, top + fh * 0.5];
        let past = [far(middle[0], wf) - fw * 0.5, far(middle[1], hf) - fh * 0.5];
        let long = |x: f32, y: f32| {
            let own = ((fw * x).abs() + (fh * y).abs()).ceil().max(1.0) as u32;
            let more = (past[0] * x).abs() + (past[1] * y).abs();
            own + 2 * cell * (more / cell as f32).ceil() as u32
        };
        let (line_w, line_h) = match path {
            PATH_LINES => (long(cos, sin), long(sin, cos)),
            PATH_RAYS => (reach, turn),
            _ => (circle_steps(reach.div_ceil(cell) - 1, cell), reach),
        };
        let (lower, upper) = (self.sort_lower / 100.0, self.sort_upper / 100.0);
        SortPlan {
            size: [w, h],
            middle,
            path,
            cos,
            sin,
            centre,
            line_w,
            line_h,
            cell,
            lines: line_h.div_ceil(cell),
            trigger: self.sort_trigger.min(7),
            key: self.sort_key.min(7),
            tie: self.sort_tie.min(7),
            edge: (self.sort_finder == FINDER_EDGES).then(|| {
                let s = (self.sort_edge / 100.0).clamp(0.0, 1.0);
                0.002 + 0.25 * (1.0 - s) * (1.0 - s)
            }),
            lower: lower.min(upper),
            upper: upper.max(lower),
            shortest: self.sort_shortest.max(0) as u32,
            longest: if self.sort_cap {
                self.sort_longest.max(1) as u32
            } else {
                u32::MAX
            },
            falling: self.sort_order == 1,
            show: self.sort_show.min(SHOW_MASK),
            turn,
            progress: (self.sort_progress / 100.0).clamp(0.0, 1.0) * amount,
        }
    }
}

fn near_enough(centre: [f32; 2], w: f32, h: f32) -> [f32; 2] {
    let middle = [w * 0.5, h * 0.5];
    let away = [centre[0] - middle[0], centre[1] - middle[1]];
    let far = away[0].hypot(away[1]);
    let most = FARTHEST * w.hypot(h);
    if far <= most {
        return centre;
    }
    let k = most / far;
    [middle[0] + away[0] * k, middle[1] + away[1] * k]
}

fn across(from: [f64; 2], along: [f64; 2], size: [u32; 2]) -> Option<[f64; 2]> {
    let mut span = [f64::NEG_INFINITY, f64::INFINITY];
    for axis in 0..2 {
        let edge = f64::from(size[axis]);
        if along[axis].abs() < 1e-12 {
            if from[axis] < 0.0 || from[axis] >= edge {
                return None;
            }
            continue;
        }
        let a = -from[axis] / along[axis];
        let b = (edge - from[axis]) / along[axis];
        span = [span[0].max(a.min(b)), span[1].min(a.max(b))];
    }
    (span[0] < span[1]).then_some(span)
}

fn arcs(centre: [f64; 2], r: f64, size: [u32; 2]) -> Vec<[f64; 2]> {
    let gap = |c: f64, size: u32| (-c).max(c - f64::from(size)).max(0.0);
    if r < gap(centre[0], size[0]).hypot(gap(centre[1], size[1])) {
        return Vec::new();
    }
    let mut cuts = vec![0.0, TAU];
    for edge in [0.0, f64::from(size[0])] {
        let c = (edge - centre[0]) / r;
        if c.abs() < 1.0 {
            cuts.extend([c.acos(), TAU - c.acos()]);
        }
    }
    for edge in [0.0, f64::from(size[1])] {
        let s = (edge - centre[1]) / r;
        if s.abs() < 1.0 {
            cuts.extend([s.asin().rem_euclid(TAU), PI - s.asin()]);
        }
    }
    cuts.sort_by(f64::total_cmp);
    let mut out: Vec<[f64; 2]> = Vec::new();
    for cut in cuts.windows(2) {
        let a = (cut[0] + cut[1]) * 0.5;
        let (x, y) = (centre[0] + r * a.cos(), centre[1] + r * a.sin());
        let on = x >= 0.0 && y >= 0.0 && x < f64::from(size[0]) && y < f64::from(size[1]);
        match out.last_mut() {
            _ if !on => {}
            Some(last) if last[1] == cut[0] => last[1] = cut[1],
            _ => out.push([cut[0], cut[1]]),
        }
    }
    out
}

impl SortPlan {
    #[must_use]
    pub fn length_of(&self, k: u32) -> u32 {
        if self.path == PATH_CIRCLES {
            circle_steps(k, self.cell)
        } else {
            self.line_w
        }
    }

    fn spans(&self, k: u32) -> Vec<[f64; 2]> {
        let middle = |i: u32| f64::from(i * self.cell + self.cell / 2) + 0.5;
        let centre = self.centre.map(f64::from);
        match self.path {
            PATH_CIRCLES => {
                let steps = f64::from(self.length_of(k)) / TAU;
                arcs(centre, middle(k), self.size)
                    .into_iter()
                    .map(|a| a.map(|v| v * steps))
                    .collect()
            }
            PATH_RAYS => {
                let (sin, cos) = (TAU * middle(k) / f64::from(self.turn)).sin_cos();
                across(centre, [cos, sin], self.size).into_iter().collect()
            }
            _ => {
                let (cos, sin) = (f64::from(self.cos), f64::from(self.sin));
                let (u, v) = (
                    -f64::from(self.line_w) * 0.5,
                    middle(k) - f64::from(self.line_h) * 0.5,
                );
                let from = [
                    f64::from(self.middle[0]) + u * cos - v * sin,
                    f64::from(self.middle[1]) + u * sin + v * cos,
                ];
                across(from, [cos, sin], self.size).into_iter().collect()
            }
        }
    }

    #[must_use]
    pub fn stretches(&self) -> Stretches {
        let mut out = Stretches::default();
        let half = f64::from(self.cell / 2) + 0.5;
        let cell = f64::from(self.cell);
        for k in 0..self.lines {
            out.starts.push(out.list.len() as u32);
            let most = f64::from(self.length_of(k).div_ceil(self.cell).min(INDEX));
            let mut done = 0;
            for span in self.spans(k) {
                let place =
                    |v: f64, spare: f64| ((v - half) / cell + spare).clamp(0.0, most) as u32;
                let mut first = place(span[0], -SPARE).max(done);
                let mut end = place(span[1], SPARE + 1.0);
                let on = |i: u32| self.cell_pixel(i, k).is_some();
                while first < end && !on(first) {
                    first += 1;
                }
                while first < end && !on(end - 1) {
                    end -= 1;
                }
                if first >= end {
                    continue;
                }
                done = end;
                out.list.push(Stretch {
                    line: k,
                    first,
                    count: end - first,
                    at: out.cells,
                });
                out.cells += end - first;
            }
        }
        out.starts.push(out.list.len() as u32);
        out
    }

    #[must_use]
    pub fn forward(&self, u: u32, v: u32) -> Option<(u32, u32)> {
        let [w, h] = self.size.map(|v| v as f32);
        let (x, y) = if self.path == PATH_LINES {
            let du = u as f32 + 0.5 - self.line_w as f32 * 0.5;
            let dv = v as f32 + 0.5 - self.line_h as f32 * 0.5;
            (
                self.middle[0] + du * self.cos - dv * self.sin,
                self.middle[1] + du * self.sin + dv * self.cos,
            )
        } else {
            let (r, i, turn) = if self.path == PATH_RAYS {
                (u, v, self.turn)
            } else {
                (v, u, self.length_of(v / self.cell))
            };
            let a = std::f32::consts::TAU * (i as f32 + 0.5) / turn as f32;
            let r = r as f32 + 0.5;
            (self.centre[0] + r * a.cos(), self.centre[1] + r * a.sin())
        };
        let (x, y) = (x.floor(), y.floor());
        (x >= 0.0 && y >= 0.0 && x < w && y < h).then_some((x as u32, y as u32))
    }

    #[must_use]
    pub fn inverse(&self, x: u32, y: u32) -> Option<(u32, u32)> {
        let (u, v) = if self.path == PATH_LINES {
            let dx = x as f32 + 0.5 - self.middle[0];
            let dy = y as f32 + 0.5 - self.middle[1];
            (
                (self.line_w as f32 * 0.5 + dx * self.cos + dy * self.sin).floor(),
                (self.line_h as f32 * 0.5 - dx * self.sin + dy * self.cos).floor(),
            )
        } else {
            let dx = x as f32 + 0.5 - self.centre[0];
            let dy = y as f32 + 0.5 - self.centre[1];
            let mut a = dy.atan2(dx);
            if a < 0.0 {
                a += std::f32::consts::TAU;
            }
            let r = dx.hypot(dy).floor();
            let turn = if self.path == PATH_RAYS {
                self.turn
            } else if r < self.line_h as f32 {
                self.length_of(r as u32 / self.cell)
            } else {
                return None;
            };
            let i = (a / std::f32::consts::TAU * turn as f32)
                .floor()
                .min(turn as f32 - 1.0);
            if self.path == PATH_RAYS {
                (r, i)
            } else {
                (i, r)
            }
        };
        (u >= 0.0 && v >= 0.0 && v < self.line_h as f32).then_some((u as u32, v as u32))
    }

    #[must_use]
    pub fn cell_pixel(&self, i: u32, k: u32) -> Option<(u32, u32)> {
        let half = self.cell / 2;
        self.forward(i * self.cell + half, k * self.cell + half)
    }
}

#[must_use]
pub fn measures(rgba: &[f32], p: &SortPlan) -> Vec<[f32; 4]> {
    let [w, h] = p.size;
    let at = |x: u32, y: u32| {
        let c = px(rgba, w, x, y);
        (straight(c), c[3])
    };
    let bright = |x: i32, y: i32| {
        let x = x.clamp(0, w as i32 - 1) as u32;
        let y = y.clamp(0, h as i32 - 1) as u32;
        let (s, a) = at(x, y);
        measure(0, s, a)
    };
    let mut out = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (s, a) = at(x, y);
            let follow = if p.edge.is_none() {
                measure(p.trigger, s, a)
            } else {
                let (x, y) = (x as i32, y as i32);
                let mut ring = 0.0f32;
                for (ox, oy) in (-1..=1).flat_map(|oy| (-1..=1).map(move |ox| (ox, oy))) {
                    if (ox, oy) != (0, 0) {
                        ring += bright(x + ox, y + oy);
                    }
                }
                (bright(x, y) - ring * 0.125).abs()
            };
            out.push([
                half(follow),
                half(measure(p.key, s, a)),
                half(measure(p.tie, s, a)),
                half(a),
            ]);
        }
    }
    out
}

#[must_use]
pub fn joins(s: [f32; 4], p: &SortPlan) -> bool {
    s[3] > 0.0
        && match p.edge {
            Some(level) => s[0] < level,
            None => s[0] >= p.lower && s[0] <= p.upper,
        }
}

fn before(ka: [f32; 2], a: u32, kb: [f32; 2], b: u32, falling: bool) -> bool {
    let (x, y) = if falling { (kb, ka) } else { (ka, kb) };
    if x[0] != y[0] {
        return x[0] < y[0];
    }
    if x[1] != y[1] {
        return x[1] < y[1];
    }
    a < b
}

#[must_use]
pub fn line_orders(m: &[[f32; 4]], p: &SortPlan, stretches: &Stretches) -> Vec<u32> {
    let mut order = vec![0u32; stretches.cells as usize];
    for s in &stretches.list {
        let cells = &mut order[s.at as usize..(s.at + s.count) as usize];
        sort_stretch(cells, s, m, p);
    }
    order
}

fn sort_stretch(cells: &mut [u32], s: &Stretch, m: &[[f32; 4]], p: &SortPlan) {
    let sample = |i: u32| match p.cell_pixel(i, s.line) {
        Some((x, y)) => m[(y * p.size[0] + x) as usize],
        None => [0.0; 4],
    };
    let joined = |i: usize| joins(sample(s.first + i as u32), p);
    for (i, e) in cells.iter_mut().enumerate() {
        *e = s.first + i as u32;
    }
    let mut i = 0;
    while i < cells.len() {
        let first = i;
        i += 1;
        if !joined(first) {
            continue;
        }
        while i < cells.len() && i - first < p.longest as usize {
            if i - first >= p.shortest as usize && !joined(i) {
                break;
            }
            i += 1;
        }
        let run = &mut cells[first..i];
        let keys = |e: u32| {
            let s = sample(e);
            [s[1], s[2]]
        };
        run.sort_by(|&a, &b| {
            if a == b {
                std::cmp::Ordering::Equal
            } else if before(keys(a), a, keys(b), b, p.falling) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Greater
            }
        });
        for e in run {
            *e |= IN_RUN;
        }
    }
}

#[must_use]
pub fn on_the_way(sorted: u32, here: u32, progress: f32) -> u32 {
    if progress >= 1.0 {
        return sorted;
    }
    let d = sorted as f32 - here as f32;
    (i64::from(here) + (d * progress + 0.5).floor() as i64).max(0) as u32
}

pub fn sort_pixels(rgba: &mut [f32], p: &SortPlan) {
    let [w, h] = p.size;
    let src = rgba.to_vec();
    let m = measures(&src, p);
    let stretches = p.stretches();
    let order = line_orders(&m, p, &stretches);
    let grey = |v: f32| [v, v, v, 1.0];
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let mut moved = px(&src, w, x, y);
            let mut moved_map = m[i][0];
            let mut run = false;
            if let Some((u, v)) = p.inverse(x, y) {
                let (cell, line) = (u / p.cell, v / p.cell);
                let e = stretches.place(line, cell).map_or(0, |at| order[at]);
                if e & IN_RUN != 0 {
                    run = true;
                    let from = on_the_way(e & INDEX, cell, p.progress);
                    if let Some((sx, sy)) = p.cell_pixel(from, line) {
                        moved = px(&src, w, sx, sy);
                        moved_map = m[(sy * w + sx) as usize][0];
                    }
                }
            }
            let out = match p.show {
                SHOW_RESULT => moved,
                SHOW_RUNS if run => moved,
                SHOW_RUNS => [0.0; 4],
                SHOW_MAP => grey(m[i][0]),
                SHOW_SORTED_MAP => grey(moved_map),
                _ => grey(if run { 1.0 } else { 0.0 }),
            };
            put(rgba, i, out);
        }
    }
}

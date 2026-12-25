use crate::{sample_scalar, FlowField, Texel};

const OFF_ABS: f32 = 3.0;
const OFF_REL: f32 = 0.05;
const OFF_MOST: f32 = 4.0;
const PATCH_ROWS: f32 = 180.0;
const PATCH_FALL: f32 = 0.14;
const NO_BETTER: [f32; 2] = [0.8, 1.4];
const APART: [f32; 2] = [0.02, 0.06];
const DIFFER: [f32; 2] = [0.04, 0.08];
const AT_ODDS: [f32; 2] = [0.3, 0.6];

#[derive(Clone, Copy)]
pub(crate) struct Passing {
    pub(crate) m: [f32; 2],
    off: [f32; 2],
    there: [f32; 2],
    bad: f32,
}

impl Passing {
    fn seen(&self, k: usize) -> f32 {
        1.0 - crate::smoothstep(0.5 * OFF_MOST, OFF_MOST, self.off[k])
    }

    pub(crate) fn kept(&self, trust: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|k| (1.0 - (1.0 - self.seen(k)) * trust[k]) * self.there[k])
    }

    pub(crate) fn shown(&self) -> [f32; 2] {
        std::array::from_fn(|k| self.seen(k) * self.there[k])
    }
}

fn len(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

pub(crate) fn along(at: [f32; 2], m: [f32; 2], by: f32) -> [f32; 2] {
    [at[0] + by * m[0], at[1] + by * m[1]]
}

fn motion(f: &FlowField, at: [f32; 2]) -> [f32; 2] {
    [&f.u, &f.v].map(|plane| sample_scalar(plane, f.w, f.h, at[0], at[1]))
}

fn passing([fwd, bwd]: [&FlowField; 2], m: [f32; 2], at: [f32; 2], phi: f32) -> Passing {
    let ends = [along(at, m, -phi), along(at, m, 1.0 - phi)];
    let slack = OFF_REL * len(m) + OFF_ABS;
    let (on, back) = (motion(fwd, ends[0]), motion(bwd, ends[1]));
    let apart = [
        len([on[0] - m[0], on[1] - m[1]]),
        len([back[0] + m[0], back[1] + m[1]]),
    ];
    let inside = |v: f32, n: usize| (-0.5..=n as f32 - 0.5).contains(&v);
    let there = ends.map(|p| f32::from(inside(p[0], fwd.w) && inside(p[1], fwd.h)));
    let off = apart.map(|d| (d / slack).min(OFF_MOST));
    Passing {
        m,
        off,
        there,
        bad: (0..2).map(|k| 1.0 + (off[k] - 1.0) * there[k]).sum(),
    }
}

pub(crate) fn motion_through(fields: [&FlowField; 2], at: [f32; 2], phi: f32) -> Passing {
    let away = |m: [f32; 2]| m.map(|v| -v);
    let on = motion(fields[0], at);
    let back = away(motion(fields[1], at));
    [
        back,
        motion(fields[0], along(at, on, -phi)),
        away(motion(fields[1], along(at, back, 1.0 - phi))),
    ]
    .into_iter()
    .fold(passing(fields, on, at, phi), |best, m| {
        let next = passing(fields, m, at, phi);
        if next.bad < best.bad {
            next
        } else {
            best
        }
    })
}

pub(crate) fn motion_fails(
    lit: [&[f32]; 2],
    (w, h): (usize, usize),
    here: [usize; 2],
    [sent, met]: [[f32; 2]; 2],
) -> f32 {
    let last = [w as f32 - 1.0, h as f32 - 1.0];
    let within = |p: [f32; 2]| (0..2).all(|k| (0.0..=last[k]).contains(&p[k]));
    let read = |plane: &[f32], x: usize, y: usize| {
        plane
            .get(y.min(h - 1) * w + x.min(w - 1))
            .copied()
            .unwrap_or(0.0)
    };
    let between = |plane: &[f32], [x, y]: [f32; 2]| {
        let (left, top) = (x.floor() as usize, y.floor() as usize);
        let (tx, ty) = (x - x.floor(), y - y.floor());
        let row = |y: usize| read(plane, left, y) * (1.0 - tx) + read(plane, left + 1, y) * tx;
        row(top) * (1.0 - ty) + row(top + 1) * ty
    };
    let start = sent.map(f32::round_ties_even);
    let across: [f32; 2] = std::array::from_fn(|k| start[k] - sent[k] + met[k]);
    let step = (h as f32 / PATCH_ROWS).max(1.0);
    let (mut moved, mut still, mut total) = (0.0f32, 0.0f32, 0.0f32);
    for (i, j) in (-2i32..=2).flat_map(|j| (-2i32..=2).map(move |i| (i, j))) {
        if (i + j) & 1 != 0 {
            continue;
        }
        let by = [i, j].map(|v| (step * v as f32).round_ties_even());
        let [p, q] = [start, across].map(|end| [end[0] + by[0], end[1] + by[1]]);
        if !within(p) || !within(q) {
            continue;
        }
        let weight = (-PATCH_FALL * (i * i + j * j) as f32).exp();
        let held: [usize; 2] =
            std::array::from_fn(|k| (here[k] as f32 + by[k]).clamp(0.0, last[k]) as usize);
        let one = read(lit[0], p[0] as usize, p[1] as usize);
        moved += weight * (one - between(lit[1], q)).abs();
        still += weight * (read(lit[0], held[0], held[1]) - read(lit[1], held[0], held[1])).abs();
        total += weight;
    }
    let ratio = moved / still.max(1e-3);
    crate::smoothstep(NO_BETTER[0], NO_BETTER[1], ratio)
        * crate::smoothstep(APART[0], APART[1], moved / total.max(1.0))
}

pub(crate) fn brightness<T: Texel>([r, g, b, _]: [f32; 4]) -> f32 {
    let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / T::FULL;
    if T::LINEAR {
        luma.max(0.0).sqrt()
    } else {
        luma
    }
}

pub(crate) fn at_odds<T: Texel>(ends: [[f32; 4]; 2], made: [f32; 4], plain: [f32; 4]) -> f32 {
    let [a, b, made, plain] = [ends[0], ends[1], made, plain].map(brightness::<T>);
    let differ = (a - b).abs();
    let ratio = differ / (made - plain).abs().max(1e-3);
    crate::smoothstep(DIFFER[0], DIFFER[1], differ)
        * crate::smoothstep(AT_ODDS[0], AT_ODDS[1], ratio)
}

fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (2.0 * t2 - t3 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (4.0 * t2 - 3.0 * t3 + t),
        0.5 * (t3 - t2),
    ]
}

pub(crate) fn sharp<T: Texel>(rgba: &[u8], (w, h): (usize, usize), at: [f32; 2]) -> [f32; 4] {
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let x = at[0].clamp(0.0, (w - 1) as f32);
    let y = at[1].clamp(0.0, (h - 1) as f32);
    let (across, down) = (cubic(x - x.floor()), cubic(y - y.floor()));
    let held = |v: f32, k: usize, n: usize| (v as usize + k).saturating_sub(1).min(n - 1);
    let taps: [[[f32; 4]; 4]; 4] = std::array::from_fn(|j| {
        std::array::from_fn(|i| crate::weighed::<T>(rgba, held(y, j, h) * w + held(x, i, w)))
    });
    std::array::from_fn(|c| {
        let near = |i: usize, j: usize| taps[j][i][c];
        let row = |j: usize| (0..4).map(|i| across[i] * near(i, j)).sum::<f32>();
        let sum = (0..4).map(|j| down[j] * row(j)).sum::<f32>();
        let four = [near(1, 1), near(2, 1), near(1, 2), near(2, 2)];
        let low = four.iter().fold(f32::MAX, |m, &v| m.min(v));
        let high = four.iter().fold(f32::MIN, |m, &v| m.max(v));
        sum.max(low).min(high)
    })
}

use crate::{sample_scalar, FlowField, Texel};

const OFF_ABS: f32 = 3.0;
const OFF_REL: f32 = 0.05;
const OFF_MOST: f32 = 4.0;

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

    pub(crate) fn sure(&self) -> f32 {
        (2.0 * (self.seen(0) * self.there[0] + self.seen(1) * self.there[1])).min(1.0)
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

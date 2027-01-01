use std::collections::HashMap;

use crate::geom::{mat_vec, mul3, transpose3, Mat3};
use crate::solve::{closest_rotation, CameraSolve};
use crate::surface::{dot, sub};

const LEAST_SHARED: usize = 6;
const ROUNDS: usize = 20;
const CLOSEST: f64 = 1e-4;
const LEAN: f64 = 1e-3;

struct Pair {
    ours: [f64; 3],
    theirs: [f64; 3],
    depth: f64,
}

struct Fit {
    size: f64,
    turn: Mat3,
    shift: [f64; 3],
}

impl Fit {
    fn of(shared: &[Pair], weights: &[f64], seen: &Mat3) -> Option<Self> {
        let all: f64 = weights.iter().sum();
        let middle = |of: fn(&Pair) -> [f64; 3]| {
            [0, 1, 2].map(|k| {
                let parts = shared.iter().zip(weights).map(|(p, w)| of(p)[k] * w);
                parts.sum::<f64>() / all
            })
        };
        let (ours, theirs) = (middle(|p| p.ours), middle(|p| p.theirs));
        let mut sum = [[0.0; 3]; 3];
        let (mut wide, mut spread) = (0.0, 0.0);
        for (pair, w) in shared.iter().zip(weights) {
            let (a, b) = (sub(pair.theirs, theirs), sub(pair.ours, ours));
            wide += w * dot(a, a);
            spread += w * dot(b, b);
            for (row, a) in sum.iter_mut().zip(a) {
                for (cell, b) in row.iter_mut().zip(b) {
                    *cell += w * a * b;
                }
            }
        }
        let lean = LEAN * (wide * spread).sqrt();
        for (row, seen) in sum.iter_mut().zip(seen) {
            for (cell, v) in row.iter_mut().zip(seen) {
                *cell += lean * v;
            }
        }
        let turn = closest_rotation(&sum)?;
        let along = shared.iter().zip(weights).map(|(pair, w)| {
            let turned = mat_vec(&turn, sub(pair.ours, ours));
            w * dot(sub(pair.theirs, theirs), turned)
        });
        let size = along.sum::<f64>() / spread;
        let middle = mat_vec(&turn, ours).map(|v| v * size);
        let fits = size.is_finite() && size > 0.0;
        fits.then(|| Fit {
            size,
            turn,
            shift: sub(theirs, middle),
        })
    }

    fn moved(&self, at: [f64; 3]) -> [f64; 3] {
        let turned = mat_vec(&self.turn, at);
        [0, 1, 2].map(|k| turned[k] * self.size + self.shift[k])
    }
}

pub fn align(solve: &mut CameraSolve, to: &CameraSolve) -> bool {
    let poses: HashMap<i64, _> = to.poses.iter().map(|p| (p.frame, p)).collect();
    let known: HashMap<u32, _> = to.points.iter().map(|p| (p.track, p)).collect();
    let mut turns = [[0.0; 3]; 3];
    for pose in &solve.poses {
        let Some(whole) = poses.get(&pose.frame) else {
            continue;
        };
        let turn = mul3(&transpose3(&whole.rotation), &pose.rotation);
        for (row, add) in turns.iter_mut().zip(turn) {
            for (cell, v) in row.iter_mut().zip(add) {
                *cell += v;
            }
        }
    }
    let Some(seen) = closest_rotation(&turns) else {
        return false;
    };
    let pair = |p: &crate::solve::ScenePoint| {
        let whole = known.get(&p.track)?;
        let pose = poses.get(&whole.frames[0])?;
        let depth = dot(pose.rotation[2], sub(whole.position, pose.position));
        (depth > 0.0).then_some(Pair {
            ours: p.position,
            theirs: whole.position,
            depth,
        })
    };
    let shared: Vec<Pair> = solve.points.iter().filter_map(pair).collect();
    if shared.len() < LEAST_SHARED {
        return false;
    }
    let mut weights: Vec<f64> = shared.iter().map(|p| p.depth.powi(-2)).collect();
    let mut found = None;
    for _ in 0..ROUNDS {
        let Some(fit) = Fit::of(&shared, &weights, &seen) else {
            return false;
        };
        for (w, pair) in weights.iter_mut().zip(&shared) {
            let off = sub(fit.moved(pair.ours), pair.theirs);
            let off = dot(off, off).sqrt() / pair.depth;
            *w = 1.0 / (off.max(CLOSEST) * pair.depth * pair.depth);
        }
        found = Some(fit);
    }
    let Some(fit) = found else {
        return false;
    };
    for point in &mut solve.points {
        point.position = fit.moved(point.position);
    }
    for pose in &mut solve.poses {
        pose.position = fit.moved(pose.position);
        pose.rotation = mul3(&pose.rotation, &transpose3(&fit.turn));
    }
    true
}

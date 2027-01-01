use std::collections::HashMap;

use crate::geom::{mat_vec, median, mul3, transpose3};
use crate::solve::{closest_rotation, CameraSolve};
use crate::surface::{dot, sub};

const LEAST_SHARED: usize = 6;

pub fn align(solve: &mut CameraSolve, to: &CameraSolve) -> bool {
    let theirs: HashMap<i64, _> = to.poses.iter().map(|p| (p.frame, p)).collect();
    let mut sum = [[0.0; 3]; 3];
    for (ours, theirs) in solve
        .poses
        .iter()
        .filter_map(|p| Some((p, theirs.get(&p.frame)?)))
    {
        let turn = mul3(&transpose3(&theirs.rotation), &ours.rotation);
        for (row, add) in sum.iter_mut().zip(turn) {
            for (cell, v) in row.iter_mut().zip(add) {
                *cell += v;
            }
        }
    }
    let Some(turn) = closest_rotation(&sum) else {
        return false;
    };

    let known: HashMap<u32, [f64; 3]> = to.points.iter().map(|p| (p.track, p.position)).collect();
    let shared: Vec<(i64, [f64; 3], [f64; 3])> = solve
        .points
        .iter()
        .filter_map(|p| Some((p.frames[0], p.position, *known.get(&p.track)?)))
        .collect();
    if shared.len() < LEAST_SHARED {
        return false;
    }
    let first = solve.poses.first().map_or(0, |p| p.frame);
    let depth = |pose: &crate::solve::SolvedPose, at: [f64; 3]| {
        dot(pose.rotation[2], sub(at, pose.position))
    };
    let mut ratios: Vec<f64> = shared
        .iter()
        .filter_map(|(frame, ours, whole)| {
            let pose = solve.poses.get(usize::try_from(frame - first).ok()?)?;
            let ratio = depth(theirs.get(frame)?, *whole) / depth(pose, *ours);
            (ratio.is_finite() && ratio > 0.0).then_some(ratio)
        })
        .collect();
    let Some(size) = median(&mut ratios) else {
        return false;
    };
    let placed = |p: [f64; 3]| mat_vec(&turn, p).map(|v| v * size);
    let shift = [0, 1, 2].map(|k| {
        let mut offs: Vec<f64> = shared
            .iter()
            .map(|(_, a, b)| b[k] - placed(*a)[k])
            .collect();
        median(&mut offs)
    });
    let [Some(x), Some(y), Some(z)] = shift else {
        return false;
    };
    let moved = |p: [f64; 3]| {
        let q = placed(p);
        [q[0] + x, q[1] + y, q[2] + z]
    };
    for point in &mut solve.points {
        point.position = moved(point.position);
    }
    for pose in &mut solve.poses {
        pose.position = moved(pose.position);
        pose.rotation = mul3(&pose.rotation, &transpose3(&turn));
    }
    true
}

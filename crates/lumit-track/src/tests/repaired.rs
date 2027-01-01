use super::*;
use crate::kept::{misfits, Packed};
use std::collections::HashSet;

#[test]
fn taking_out_the_loose_points_lowers_the_error() {
    let cams = orbit_cameras(25, 2.0, 6.0, 300.0);
    let mut set = solve_shot(&cams, &orbit_cloud(150), usize::MAX, [0.0; 3], 0.2);
    let loose: HashSet<u32> = set.tracks.iter().step_by(15).map(|t| t.id).collect();
    for track in set.tracks.iter_mut().filter(|t| loose.contains(&t.id)) {
        for p in &mut track.points {
            p.x += 3.0 * (hash2(p.frame, 71 + i64::from(track.id)) - 0.5);
            p.y += 3.0 * (hash2(p.frame, 97 + i64::from(track.id)) - 0.5);
        }
    }
    let kept = Packed::of(&set);
    let before = run_solve(&mut set).2.expect("the shot solves");
    let mut found = misfits(&set, &before);
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    let left = before.points.iter().filter(|p| loose.contains(&p.track));
    let left = left.count();
    assert!(left > 3, "only {left} loose points reached the solve");
    assert!(found[..left].iter().all(|(track, _)| loose.contains(track)));

    let mut set = kept.unpack();
    set.drop_tracks(&loose);
    let after = run_solve(&mut set).2.expect("the rest solves");
    assert!(
        after.mean_reprojection_px < before.mean_reprojection_px * 0.8,
        "{} is no better than {}",
        after.mean_reprojection_px,
        before.mean_reprojection_px
    );
}

#[test]
fn a_solve_with_another_lens_lies_over_the_first() {
    let cams = orbit_cameras(25, 2.0, 6.0, 300.0);
    let mut set = solve_shot(&cams, &orbit_cloud(150), usize::MAX, [0.0; 3], 0.2);
    let whole = run_solve(&mut set).2.expect("the shot solves");
    let mut other = whole.clone();
    let (s, c) = 0.3f64.sin_cos();
    let turn = [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]];
    let put = |p: [f64; 3]| {
        let q = geom::mat_vec(&turn, p).map(|v| v * 1.7);
        [q[0] + 4.0, q[1] - 2.0, q[2] + 9.0]
    };
    for point in &mut other.points {
        point.position = put(point.position);
    }
    for pose in &mut other.poses {
        pose.position = put(pose.position);
        pose.rotation = geom::mul3(&pose.rotation, &geom::transpose3(&turn));
    }
    for point in other.points.iter_mut().step_by(9) {
        point.position[1] += 3.0;
    }
    assert!(crate::align::align(&mut other, &whole));
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
    for (a, b) in other.poses.iter().zip(&whole.poses) {
        assert!(near(a.position, b.position), "{:?}", a.position);
    }
    let all = other.points.iter().zip(&whole.points).enumerate();
    for (_, (a, b)) in all.filter(|(i, _)| i % 9 != 0) {
        assert!(near(a.position, b.position), "{:?}", a.position);
    }
}

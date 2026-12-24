use super::*;

/// A camera that orbits, stays in one place for `hold` frames while it turns by
/// `pan`, then orbits on.
fn held(hold: usize, pan: f64) -> Vec<Camera> {
    (0..40 + hold)
        .map(|i| {
            let still = i.saturating_sub(19).min(hold);
            let orbit = (i - still) as f64 * 1.5f64.to_radians();
            let mut c = Camera::new(
                [
                    6.0 * orbit.sin(),
                    0.25 * (2.0 * orbit).sin(),
                    -6.0 * orbit.cos(),
                ],
                -orbit + pan * still as f64 / hold as f64,
                0.0,
            );
            c.f = 300.0;
            c
        })
        .collect()
}

#[test]
fn a_camera_that_stops_and_moves_on_keeps_one_path() {
    for pan in [0.0, 0.3] {
        let cams = held(120, pan);
        let mut set = solve_shot(&cams, &orbit_cloud(150), usize::MAX, [0.0; 3], 0.3);
        let (pairs, _, solved) = run_solve(&mut set);
        assert!(pairs
            .iter()
            .any(|p| p.from > 20 && p.verdict == PairVerdict::RotationOnly));
        let solved = solved.expect("the camera moves before and after it stops");
        let positions: Vec<[f64; 3]> = solved.poses.iter().map(|p| p.position).collect();
        let (rms, extent) = ate(&positions, &truth_positions(&cams));
        assert!(rms / extent < 0.003, "{rms} over {extent}, turning {pan}");
    }
}

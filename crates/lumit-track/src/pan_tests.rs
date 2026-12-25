#![allow(clippy::unwrap_used)]

use crate::bundle::so3_exp;
use crate::geom::mat_vec;
use crate::pairs::{estimate_pair, GeometrySettings};
use crate::solve::rotation_from_homography;
use crate::Correspondence;

#[test]
fn a_wide_pan_is_read_the_same_way_in_every_direction() {
    let (centre, size) = ([960.0, 540.0], (1920, 1080));
    let settings = GeometrySettings::default();
    for (focal, turn) in [(2304.0, 0.5_f64), (10_000.0, 0.15)] {
        for (x, y) in [(0.0, turn), (0.0, -turn), (turn, 0.0), (-turn, 0.0)] {
            let truth = so3_exp([x, y, 0.0]);
            let seen = |v: [f64; 3]| {
                [
                    centre[0] + focal * v[0] / v[2],
                    centre[1] + focal * v[1] / v[2],
                ]
            };
            let points: Vec<Correspondence> = (0..64)
                .map(|i| {
                    let (across, down) = (f64::from(i % 8), f64::from(i / 8));
                    let ray = [
                        (across - 3.5) * 220.0 / focal,
                        (down - 3.5) * 130.0 / focal,
                        1.0,
                    ];
                    Correspondence {
                        id: i as u32,
                        from: seen(ray),
                        to: seen(mat_vec(&truth, ray)),
                    }
                })
                .collect();
            let pair = estimate_pair(&points, size, 0, 30, &settings).unwrap();
            let found = rotation_from_homography(&pair.homography, focal, focal, centre).unwrap();
            for (found, truth) in found.iter().flatten().zip(truth.iter().flatten()) {
                assert!((found - truth).abs() < 1e-3, "turned {x}, {y} at {focal}");
            }
        }
    }
}

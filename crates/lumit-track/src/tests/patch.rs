use super::*;
use crate::geom::{project, Mat3};
use crate::patch::{joined, upright, Follower, Frame, Shape, Step, CORNERS};

const W: usize = 360;
const H: usize = 220;

fn shown(now: &Mat3, slide: f64, cover: Option<f64>) -> Frame {
    let back = crate::geom::invert3(now).unwrap();
    let mut luma = vec![0.0f32; W * H];
    for (i, out) in luma.iter_mut().enumerate() {
        let (x, y) = ((i % W) as f64 + 0.5, (i / W) as f64 + 0.5);
        let on = project(&back, [x, y]).filter(|p| p[0].abs() < 34.0 && p[1].abs() < 34.0);
        *out = match (cover, on) {
            (Some(at), _) if (x - at).abs() < 45.0 => texture(x * 1.7 + 900.0, y),
            (_, Some(p)) => texture(p[0] + 300.0, p[1] + 300.0),
            _ => 0.8 * texture(x - slide + 50.0, y + 40.0),
        };
    }
    Frame::new(FramePlane::new(&luma, W, H).unwrap())
}

fn sat(n: usize) -> Mat3 {
    let n = n as f64;
    let (s, c) = (0.9 * n).to_radians().sin_cos();
    let k = 1.0 + 0.006 * n;
    let (x, y) = (110.0 + 3.1 * n, 100.0 + 5.0 * (n / 6.0).sin());
    [[k * c, -k * s, x], [k * s, k * c, y], [0.0, 0.0, 1.0]]
}

fn placed(at: &Mat3, half: f64) -> Step {
    let warp = crate::geom::mul3(at, &upright([0.0, 0.0], half));
    Step {
        warp,
        score: 1.0,
        hidden: false,
    }
}

fn middle(h: &Mat3) -> [f64; 2] {
    project(h, [0.0, 0.0]).unwrap()
}

fn off(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn follow(frames: &[Frame], from: Step, shape: Shape) -> Vec<Step> {
    let mut follower = Follower::new(&frames[0], &from.warp, shape, 16.0, from);
    for pair in frames.windows(2) {
        follower.step(&pair[0], &pair[1]);
    }
    follower.finish()
}

#[test]
fn a_point_is_held_through_a_turn_and_something_passing_in_front() {
    let cover = |n: usize| (12..20).contains(&n).then(|| sat(n)[0][2]);
    let frames: Vec<Frame> = (0..36)
        .map(|n| shown(&sat(n), 1.5 * n as f64, cover(n)))
        .collect();
    let found = follow(&frames, placed(&sat(0), 15.0), Shape::Point);
    for (n, step) in found.iter().enumerate() {
        let error = off(middle(&step.warp), middle(&sat(n)));
        assert_eq!(step.hidden, (12..20).contains(&n), "frame {n}");
        assert!(error < if step.hidden { 6.0 } else { 0.25 }, "{n}: {error}");
        let turned = step.warp[1][0].atan2(step.warp[0][0]).to_degrees();
        assert!(step.hidden || (turned - 0.9 * n as f64).abs() < 0.5);
    }

    let backwards: Vec<Frame> = (0..36)
        .rev()
        .map(|n| shown(&sat(n), 1.5 * n as f64, cover(n)))
        .collect();
    let mut back = follow(&backwards, placed(&sat(35), 15.0), Shape::Point);
    back.reverse();
    for (n, step) in joined(&found, &back).iter().enumerate() {
        let error = off(middle(&step.warp), middle(&sat(n)));
        assert!(error < if step.hidden { 6.0 } else { 0.25 }, "{n}: {error}");
    }
}

fn lean(n: usize) -> Mat3 {
    let n = n as f64;
    let (x, y) = (120.0 + 2.2 * n, 105.0 - 0.8 * n);
    let (s, c) = (0.5 * n).to_radians().sin_cos();
    let back = [
        [1.0 - 0.004 * n, 0.002 * n, 0.0],
        [-0.003 * n, 1.0 + 0.002 * n, 0.0],
        [0.00012 * n, -0.00008 * n, 1.0],
    ];
    crate::geom::mul3(&[[c, -s, x], [s, c, y], [0.0, 0.0, 1.0]], &back)
}

fn phone(n: usize, finger: bool) -> Frame {
    let back = crate::geom::invert3(&lean(n)).unwrap();
    let seen = |x: f64, y: f64| {
        let tip = 95.0 + 6.0 * (n as f64 - 14.0).abs();
        if finger && (x - lean(n)[0][2] - 6.0).abs() < 11.0 && y > tip {
            return 0.75 + 0.2 * f64::from(texture(x + 600.0, y - tip));
        }
        match project(&back, [x, y]).map(|p| [p[0].abs(), p[1].abs()]) {
            Some([a, b]) if a < 40.0 && b < 26.0 => 0.08 + 0.02 * f64::from(texture(x, y)),
            Some([a, b]) if a < 43.0 && b < 29.0 => 0.7,
            _ => 0.25 + 0.5 * f64::from(texture(x - 1.5 * n as f64 + 50.0, y + 40.0)),
        }
    };
    let mut luma = vec![0.0f32; W * H];
    for (i, out) in luma.iter_mut().enumerate() {
        let (x, y) = ((i % W) as f64, (i / W) as f64);
        let parts = [0.25, 0.75].map(|a| [0.25, 0.75].map(|b| seen(x + a, y + b)));
        *out = (parts.iter().flatten().sum::<f64>() / 4.0) as f32;
    }
    Frame::new(FramePlane::new(&luma, W, H).unwrap())
}

fn corners_off(found: &[Step], half: [f64; 2]) -> Vec<f64> {
    let far = |(n, step): (usize, &Step)| {
        let each = CORNERS.map(|c| {
            let truth = project(&lean(n), [c[0] * half[0], c[1] * half[1]]).unwrap();
            off(project(&step.warp, c).unwrap(), truth)
        });
        each.into_iter().fold(0.0, f64::max)
    };
    found.iter().enumerate().map(far).collect()
}

fn screen(n: usize) -> Step {
    let size = [[40.0, 0.0, 0.0], [0.0, 26.0, 0.0], [0.0, 0.0, 1.0]];
    Step {
        warp: crate::geom::mul3(&lean(n), &size),
        ..placed(&lean(n), 1.0)
    }
}

#[test]
fn a_surface_is_held_at_all_four_corners_as_it_leans_away() {
    let frames: Vec<Frame> = (0..30).map(|n| shown(&lean(n), 0.0, None)).collect();
    let found = follow(&frames, placed(&lean(0), 24.0), Shape::Surface);
    for (n, error) in corners_off(&found, [24.0; 2]).iter().enumerate() {
        assert!(!found[n].hidden && *error < 0.3, "{n}: {error}");
    }
}

#[test]
fn a_surface_is_held_while_part_of_it_is_out_of_the_picture() {
    let left = |n: usize| {
        let by = 90.0 + 2.5 * n as f64;
        let [x, y, w] = lean(n);
        [[0, 1, 2].map(|i| x[i] - by * w[i]), y, w]
    };
    let frames: Vec<Frame> = (0..30).map(|n| shown(&left(n), 0.0, None)).collect();
    let found = follow(&frames, placed(&left(0), 24.0), Shape::Surface);
    for (n, step) in found.iter().enumerate() {
        for c in CORNERS {
            let truth = project(&left(n), [c[0] * 24.0, c[1] * 24.0]).unwrap();
            let error = off(project(&step.warp, c).unwrap(), truth);
            assert!(!step.hidden && error < 0.1, "{n}: {error}");
        }
    }
}

#[test]
fn a_blank_screen_is_held_by_its_edges_with_a_finger_over_it() {
    for finger in [false, true] {
        let frames: Vec<Frame> = (0..30).map(|n| phone(n, finger)).collect();
        let found = follow(&frames, screen(0), Shape::Surface);
        for (n, error) in corners_off(&found, [40.0, 26.0]).iter().enumerate() {
            assert!(
                !found[n].hidden && *error < 0.45,
                "{finger} {n}: {error} {}",
                found[n].score
            );
        }
    }
}

fn wall(n: usize, over: &dyn Fn(f64, f64, f64) -> f64) -> Frame {
    let back = crate::geom::invert3(&lean(n)).unwrap();
    let mut luma = vec![0.0f32; W * H];
    for (i, out) in luma.iter_mut().enumerate() {
        let (x, y) = ((i % W) as f64 + 0.5, (i / W) as f64 + 0.5);
        let on = project(&back, [x, y]).filter(|p| p[0].abs() < 50.0 && p[1].abs() < 50.0);
        let own = match on {
            Some(p) => texture(p[0] + 300.0, p[1] + 300.0),
            None => 0.8 * texture(x - 1.5 * n as f64 + 50.0, y + 40.0),
        };
        *out = over(f64::from(own), x, y) as f32;
    }
    Frame::new(FramePlane::new(&luma, W, H).unwrap())
}

#[test]
fn a_surface_is_held_while_something_wide_passes_in_front() {
    for (wide, most_seen, most_hidden) in [(0.4, 1.0, 0), (0.6, 1.0, 0), (1.5, 1.0, 20)] {
        let passing = |n: usize| {
            let at = lean(n)[0][2] - 60.0 + 4.1 * n as f64;
            wall(n, &move |own, x, y| match x - at {
                over if over.abs() < wide * 24.0 => f64::from(texture(over * 1.7 + 900.0, y)),
                _ => own,
            })
        };
        let frames: Vec<Frame> = (0..45).map(passing).collect();
        let found = follow(&frames, placed(&lean(0), 24.0), Shape::Surface);
        let far = corners_off(&found, [24.0; 2]);
        let hidden = found.iter().filter(|s| s.hidden).count();
        assert!(hidden <= most_hidden, "{wide}: {hidden}");
        assert!(far.iter().all(|far| *far < most_seen), "{wide}: {far:?}");
        assert!(!found[44].hidden && far[44] < 0.1, "{wide}: {}", far[44]);
    }
}

#[test]
fn a_shadow_and_a_glare_crossing_a_surface_do_not_pull_it_along() {
    let shadow = |n: usize| {
        wall(n, &move |own, x, _| {
            own * if x < 90.0 + 4.0 * n as f64 { 0.45 } else { 1.0 }
        })
    };
    let glare = |n: usize| {
        wall(n, &move |own, x, y| {
            let far = (x - 40.0 - 7.0 * n as f64).powi(2) + (y - 100.0).powi(2);
            (own + 1.2 * (-far / 300.0).exp()).min(1.0)
        })
    };
    let all: [(&dyn Fn(usize) -> Frame, f64); 2] = [(&shadow, 0.3), (&glare, 2.0)];
    for (light, most) in all {
        let frames: Vec<Frame> = (0..30).map(light).collect();
        let found = follow(&frames, placed(&lean(0), 24.0), Shape::Surface);
        let far = corners_off(&found, [24.0; 2]);
        assert!(found.iter().all(|s| !s.hidden), "{most}");
        assert!(far.iter().all(|far| *far < most), "{most}: {far:?}");
    }
}

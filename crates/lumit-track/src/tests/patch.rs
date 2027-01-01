use super::*;
use crate::geom::{project, Mat3};
use crate::patch::{joined, upright, Follower, Frame, Step};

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

fn follow(frames: &[Frame], from: Step) -> Vec<Step> {
    let mut follower = Follower::new(&frames[0], &from.warp, 16.0, from);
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
    let found = follow(&frames, placed(&sat(0), 15.0));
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
    let mut back = follow(&backwards, placed(&sat(35), 15.0));
    back.reverse();
    for (n, step) in joined(&found, &back).iter().enumerate() {
        let error = off(middle(&step.warp), middle(&sat(n)));
        assert!(error < if step.hidden { 6.0 } else { 0.25 }, "{n}: {error}");
    }
}

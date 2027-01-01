#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::*;
use crate::anim::{Animation, Keyframe, Property, SideInterp};
use crate::model::TransformGroup;
use crate::motion_path::{MotionPath, Trail};
use crate::time::Rational;

const WIDTH: f64 = 300.0;

const LOOP_THE_LOOP: &[Point] = &[
    [-1500.0, 330.0, 260.0],
    [-600.0, 345.0, 160.0],
    [330.0, 0.0, 40.0],
    [0.0, -330.0, 0.0],
    [-330.0, 0.0, -40.0],
    [600.0, 345.0, -160.0],
    [1500.0, 330.0, -260.0],
];
const HAIRPIN: &[Point] = &[
    [-900.0, 0.0, 0.0],
    [600.0, 0.0, 0.0],
    [640.0, 0.0, 60.0],
    [-900.0, 0.0, 80.0],
];
const RUN: &[Point] = &[[-900.0, 0.0, 0.0], [900.0, 0.0, 0.0]];
const RING: &[Point] = &[
    [600.0, 0.0, 0.0],
    [0.0, 0.0, 600.0],
    [-600.0, 0.0, 0.0],
    [0.0, 0.0, -600.0],
    [600.0, 0.0, 0.0],
];
const TILTED: &[Point] = &[
    [600.0, 200.0, 0.0],
    [0.0, 0.0, 600.0],
    [-600.0, -200.0, 0.0],
    [0.0, 0.0, -600.0],
    [600.0, 200.0, 0.0],
];
const WHEEL: &[Point] = &[
    [600.0, 0.0, 0.0],
    [0.0, 600.0, 0.0],
    [-600.0, 0.0, 0.0],
    [0.0, -600.0, 0.0],
    [600.0, 0.0, 0.0],
];
const CORNER: &[Point] = &[
    [-900.0, 300.0, 0.0],
    [0.0, -300.0, 0.0],
    [900.0, 300.0, 0.0],
];

fn key(k: usize, value: f64, side: SideInterp) -> Keyframe {
    Keyframe {
        time: Rational::new(k as i64, 1).unwrap(),
        value,
        interp_in: side,
        interp_out: side,
    }
}

fn keyed(points: &[Point], curved: bool) -> TransformGroup {
    let axis = |axis: usize| Property {
        animation: Animation::Keyframed(
            (points.iter().enumerate())
                .map(|(k, p)| key(k, p[axis], SideInterp::Linear))
                .collect(),
        ),
        extra: serde_json::Map::new(),
    };
    TransformGroup {
        position_x: axis(0),
        position_y: axis(1),
        position_z: axis(2),
        motion_path: match curved {
            true => MotionPath::Curved,
            false => MotionPath::Straight,
        },
        ..TransformGroup::default()
    }
}

fn way(points: &[Point], curved: bool) -> Way {
    let trail = Trail::of(&keyed(points, curved), false).unwrap();
    Way {
        points: trail.points,
        along: trail.along,
        closed: trail.closed,
    }
}

fn plain() -> Lay {
    Lay {
        width: WIDTH,
        ..Lay::default()
    }
}

struct Tightest {
    edgeways: f64,
    face: f64,
    least_step: f64,
}

fn tightest(ribbon: &Ribbon) -> Tightest {
    let (mut edgeways, mut face, mut least_step) = (0.0_f64, 0.0_f64, 1.0_f64);
    for w in ribbon.rows.windows(3) {
        let h = dist(w[1].at, w[2].at);
        let bend = add(add(w[0].at, w[2].at), scale(w[1].at, -2.0));
        let bend = scale(bend, 1.0 / (h * h));
        edgeways = edgeways.max(dot(bend, w[1].across).abs());
        face = face.max(dot(bend, cross(w[1].ahead, w[1].across)).abs());
        least_step = least_step.min(dot(w[1].across, w[0].across));
    }
    Tightest {
        edgeways: 1.0 / (edgeways * WIDTH).max(1e-9),
        face: 1.0 / (face * WIDTH).max(1e-9),
        least_step,
    }
}

#[test]
fn a_ribbon_holds_together_on_awkward_paths() {
    let bow: &[Point] = &[[0.0, 900.0, 0.0], [0.0, 0.0, 0.0], [0.0, -900.0, 0.0]];
    let wave: &[Point] = &[
        [-1200.0, 0.0, 150.0],
        [-600.0, 0.0, -200.0],
        [0.0, 0.0, 200.0],
        [600.0, 0.0, -200.0],
        [1200.0, 0.0, 100.0],
    ];
    let back: &[Point] = &[[-900.0, 0.0, 0.0], [600.0, 0.0, 0.0], [-900.0, 10.0, 0.0]];
    let run: &[Point] = &[[-1200.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1200.0, 0.0, 0.0]];
    let hook: &[Point] = &[
        [80.0, 0.0, 0.0],
        [0.0; 3],
        [1500.0, 0.0, 0.0],
        [1400.0, 0.0, 0.0],
    ];
    let step: &[Point] = &[
        [0.0; 3],
        [1500.0, 0.0, 0.0],
        [1300.0, 0.0, 0.0],
        [3000.0, 0.0, 0.0],
    ];
    let twice: &[Point] = &[RUN[0], RUN[1], RUN[0], RUN[1], RUN[0]];
    let steep: &[Point] = &[
        [-400.0, -300.0, 50.0],
        [400.0, 320.0, -200.0],
        [-400.0, -300.0, 50.0],
        [400.0, 320.0, -200.0],
        [-400.0, -300.0, 50.0],
    ];
    let short: &[Point] = &[[0.0, 0.0, 0.0], [20.0, 10.0, 0.0], [40.0, 0.0, 0.0]];
    let same: &[Point] = &[[0.0; 3], [0.0; 3], [1.0, 0.0, 0.0]];
    let twist = |twist: f64| Lay { twist, ..plain() };
    let spare = Lay {
        spare: 900.0,
        ..plain()
    };
    let cases = [
        ("wave", way(wave, true), plain(), 0.0),
        ("sharp corner", way(CORNER, false), plain(), 0.0),
        ("back on itself", way(back, false), plain(), 0.0),
        ("back at its join", way(twice, true), plain(), 0.0),
        ("back on a slope", way(steep, false), plain(), 0.0),
        ("hooked ends", way(hook, false), plain(), 0.0),
        ("a step back", way(step, false), plain(), 0.0),
        ("hairpin", way(HAIRPIN, true), plain(), 0.0),
        ("straight up", way(bow, true), plain(), 0.0),
        ("loop the loop", way(LOOP_THE_LOOP, true), plain(), 0.0),
        ("rolled", way(LOOP_THE_LOOP, true), plain(), 90.0),
        ("twisted", way(run, true), twist(2.0), 0.0),
        ("ring", way(RING, true), plain(), 0.0),
        ("tilted ring", way(TILTED, true), twist(0.6), 0.0),
        ("wheel", way(WHEEL, true), plain(), 0.0),
        ("two points", way(&run[..2], true), plain(), 0.0),
        ("same place", way(same, true), plain(), 0.0),
        ("far too short", way(short, true), spare, 0.0),
    ];
    for (name, way, lay, degrees) in cases {
        let turn = f64::to_radians(degrees);
        let ribbon = Ribbon::of(&way, &lay, &|_| turn).expect(name);
        let q = tightest(&ribbon);
        let whole = ribbon.rows.iter().all(|r| {
            [r.at, r.ahead, r.across]
                .iter()
                .flatten()
                .all(|v| v.is_finite())
        });
        assert!(whole, "{name} has holes");
        assert!(q.least_step > 0.8, "{name} flips: {}", q.least_step);
        if ribbon.length > WIDTH {
            assert!(q.edgeways > 0.5, "{name} folds over itself: {}", q.edgeways);
            assert!(q.face > 0.12, "{name} creases: {}", q.face);
        }
        let ends = (ribbon.rows.first().unwrap(), ribbon.rows.last().unwrap());
        if ribbon.closed {
            assert!(
                dot(ends.0.across, ends.1.across) > 0.99,
                "{name} doesn't join"
            );
            assert!(dist(ends.0.at, ends.1.at) < 1e-6, "{name} has a gap");
        } else {
            assert!(ends.1.along >= ribbon.length + lay.spare - 1e-6, "{name}");
        }
    }
    assert!(Ribbon::of(&way(&[[5.0; 3], [5.0; 3]], true), &plain(), &|_| 0.0).is_none());
    assert!(Ribbon::of(&way(run, true), &Lay::default(), &|_| 0.0).is_none());
}

#[test]
fn a_short_path_there_and_back_never_shrinks_to_nothing() {
    for d in 1..=600 {
        let d = f64::from(d);
        for path in [
            [[0.0; 3], [d, 0.0, 0.0], [-d, 0.0, 0.0], [0.0; 3]],
            [[0.0; 3], [d / 2.0, 0.0, 0.0], [d, 0.0, 0.0], [0.0; 3]],
        ] {
            let ribbon = Ribbon::of(&way(&path, true), &plain(), &|_| 0.0);
            assert!(ribbon.is_none_or(|r| r.length > 1e-6), "{d} px");
        }
    }
}

#[test]
fn a_level_ribbon_stands_upright_with_its_pictures_to_the_front() {
    let run: &[Point] = &[[-900.0, 40.0, 0.0], [0.0, 0.0, 0.0], [900.0, 40.0, 0.0]];
    let ribbon = Ribbon::of(&way(run, true), &plain(), &|_| 0.0).unwrap();
    for r in &ribbon.rows {
        assert!(r.across[1] < -0.95, "{:?}", r.across);
        assert!(cross(r.ahead, r.across)[2] * ribbon.front < -0.95);
    }
    let over = Lay {
        turned: true,
        ..plain()
    };
    let over = Ribbon::of(&way(run, true), &over, &|_| 0.0).unwrap();
    assert_eq!(over.front, -ribbon.front);

    let ring = Ribbon::of(&way(RING, true), &plain(), &|_| 0.0).unwrap();
    for r in &ring.rows {
        assert!(dot(cross(r.ahead, r.across), norm(r.at)) * ring.front > 0.9);
    }
}

#[test]
fn twisting_a_ribbon_keeps_its_front() {
    for path in [RUN, LOOP_THE_LOOP, HAIRPIN, CORNER] {
        let front = |k: i32| {
            let twist = f64::from(k) / 8.0;
            let lay = Lay { twist, ..plain() };
            Ribbon::of(&way(path, true), &lay, &|_| 0.0).unwrap().front
        };
        assert!((-24..=24).all(|k| front(k) == front(0)));
    }
}

#[test]
fn a_place_on_the_path_is_found_on_the_ribbon() {
    let tr = keyed(LOOP_THE_LOOP, true);
    let trail = Trail::of(&tr, false).unwrap();
    let way = way(LOOP_THE_LOOP, true);
    let ribbon = Ribbon::of(&way, &plain(), &|_| 0.0).unwrap();
    assert_eq!(ribbon.reached(0.0), 0.0);
    assert!((ribbon.reached(6.0) - ribbon.length).abs() < 1e-6);
    let mut last = -1.0;
    for k in 0..=60 {
        let lt = f64::from(k) / 10.0;
        let far = ribbon.reached(trail.reached(&tr, false, lt));
        assert!(far > last, "{far} after {last} at {lt}");
        last = far;
        let (x, y, z) = crate::motion_path::position(&tr, lt, false, &|p| p.value_at(lt));
        let off = dist(ribbon.row(far).at, [x, y, z]);
        assert!(off < WIDTH * 0.35, "{off} px off the path at {lt}");
    }
}

#[test]
fn a_straight_path_follows_its_keyframe_handles() {
    let ease = |speed: f64| SideInterp::Bezier {
        speed,
        influence: 0.8,
    };
    let axis = |sides: [SideInterp; 2], to: f64| Property {
        animation: Animation::Keyframed(vec![key(0, 0.0, sides[0]), key(1, to, sides[1])]),
        extra: serde_json::Map::new(),
    };
    let mut tr = keyed(&[[0.0; 3], [600.0, 300.0, 0.0]], false);
    tr.position_x = axis([ease(0.0), SideInterp::Linear], 600.0);
    tr.position_y = axis([SideInterp::Linear, ease(0.0)], 300.0);
    let trail = Trail::of(&tr, true).unwrap();
    assert!(trail.points.len() > 10);
    for (p, along) in trail.points.iter().zip(&trail.along) {
        let lt = *along;
        let (x, y, _) = crate::motion_path::position(&tr, lt, true, &|p| p.value_at(lt));
        assert!(dist(*p, [x, y, 0.0]) < 1e-9);
        assert!((trail.reached(&tr, true, lt) - along).abs() < 1e-9);
    }
    tr.position_y = axis([ease(0.0), SideInterp::Linear], 300.0);
    let trail = Trail::of(&tr, true).unwrap();
    assert_eq!(trail.points, [[0.0; 3], [600.0, 300.0, 0.0]]);
    let (x, _, _) = crate::motion_path::position(&tr, 0.3, true, &|p| p.value_at(0.3));
    assert!((trail.reached(&tr, true, 0.3) - x / 600.0).abs() < 1e-9);
}

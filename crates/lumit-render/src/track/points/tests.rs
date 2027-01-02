use std::sync::atomic::AtomicBool;

use lumit_core::tracking::{Mark, Path, Seen, Stretch, TrackPoint};
use uuid::Uuid;

use super::{followed, Ask, Found};
use crate::track::LumaFrames;

const FRAMES: i64 = 40;
const UNREADABLE: [i64; 2] = [8, 25];

struct Boat;

fn truth(n: i64) -> [f64; 2] {
    let n = n as f64;
    [60.0 + 2.6 * n, 70.0 + 12.0 * (n / 7.0).sin()]
}

fn grain(x: f64, y: f64) -> f64 {
    0.5 + 0.2 * (x * 0.31).sin() * (y * 0.23).cos() + 0.2 * (x * 0.11 + y * 0.17).sin()
}

impl LumaFrames for Boat {
    fn info(&self) -> (usize, u32, u32, f64) {
        (FRAMES as usize, 220, 140, 24.0)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        if UNREADABLE.contains(&(n as i64)) {
            return None;
        }
        let at = truth(n as i64);
        let pixel = |k: usize| {
            let (x, y) = ((k % 220) as f64 + 0.5, (k / 220) as f64 + 0.5);
            let (dx, dy) = (x - at[0], y - at[1]);
            if dx.abs() < 24.0 && dy.abs() < 24.0 {
                grain(dx * 1.7 + 90.0, dy * 1.7) as f32
            } else {
                0.6 * grain(x + 300.0, y + 300.0) as f32
            }
        };
        Some((0..220 * 140).map(pixel).collect())
    }
}

fn track(point: &mut TrackPoint, stretches: Vec<Stretch>) -> Found {
    let ask = Ask {
        id: point.id,
        half: point.half,
        reach: point.reach,
        path: point.path.clone(),
        stretches,
    };
    let open = Box::new(|| Some(Box::new(Boat) as Box<dyn LumaFrames>));
    let found = followed(point.id, open, &[ask], &AtomicBool::new(false)).unwrap();
    for (n, seen) in &found[&point.id] {
        point.path.set(*n, *seen);
    }
    found
}

#[test]
fn a_point_is_followed_both_ways_and_only_between_keys_once_it_is_moved() {
    let span = (0, FRAMES - 1);
    let mut path = Path::default();
    path.place(15, Mark::at(truth(15)));
    let mut point = TrackPoint {
        id: Uuid::now_v7(),
        name: "luminal".into(),
        colour: 0,
        half: 14.0,
        reach: 20.0,
        source: Uuid::nil(),
        fps: 24.0,
        frames: FRAMES,
        path,
        extra: Default::default(),
    };
    let whole = point.all(span);
    track(&mut point, whole);
    assert!(!point.due(span));
    let off = |seen: &Seen, n: i64, by: f64| {
        let (at, to) = (seen.mark.at, truth(n));
        (at[0] - to[0] - by).hypot(at[1] - to[1])
    };
    for (n, seen) in point.path.iter() {
        let lost = UNREADABLE.contains(&n);
        let most = if lost { 1.0 } else { 0.3 };
        assert!(
            seen.hidden == lost && off(seen, n, 0.0) < most,
            "{n}: {seen:?}"
        );
    }

    let to = truth(30);
    point.path.place(30, Mark::at([to[0] + 4.0, to[1]]));
    let again = point.all(span);
    let found = track(&mut point, again);
    assert!(found[&point.id]
        .keys()
        .copied()
        .eq((16..30).chain(31..FRAMES)));
    let seen = |n: i64| *point.path.get(n).unwrap();
    assert!(off(&seen(5), 5, 0.0) < 0.3 && off(&seen(38), 38, 4.0) < 0.3);
    assert!(off(&seen(22), 22, 4.0 * 7.0 / 15.0) < 0.4, "{:?}", seen(22));
    assert!(seen(15).key && seen(30).key && !seen(22).key);
}

#[test]
fn a_surface_keeps_its_four_corners_and_a_moved_one_pulls_only_up_to_the_next_key() {
    let span = (0, FRAMES - 1);
    let on = |n: i64, by: f64| {
        let [x, y] = truth(n);
        [
            [-22.0, -20.0],
            [22.0, -20.0],
            [22.0 + by, 20.0],
            [-22.0, 20.0],
        ]
        .map(|c: [f64; 2]| [x + c[0], y + c[1]])
    };
    let mut path = Path::default();
    path.place(15, Mark::on(on(15, 0.0), 21.0, 0.0));
    let mut wall = TrackPoint {
        id: Uuid::now_v7(),
        name: "kiriko".into(),
        colour: 0,
        half: 21.0,
        reach: 20.0,
        source: Uuid::nil(),
        fps: 24.0,
        frames: FRAMES,
        path,
        extra: Default::default(),
    };
    let off = |seen: &Seen, n: i64, by: f64| {
        let quad = seen.mark.quad.unwrap();
        let each = quad.iter().zip(on(n, by));
        each.map(|(a, b)| (a[0] - b[0]).hypot(a[1] - b[1]))
            .fold(0.0, f64::max)
    };
    let whole = wall.all(span);
    track(&mut wall, whole);
    for (n, seen) in wall.path.iter() {
        let lost = UNREADABLE.contains(&n);
        let most = if lost { 1.5 } else { 0.5 };
        assert!(
            seen.hidden == lost && off(seen, n, 0.0) < most,
            "{n}: {} {seen:?}",
            off(seen, n, 0.0)
        );
    }

    wall.path.place(30, Mark::on(on(30, 6.0), 21.0, 0.0));
    let again = wall.all(span);
    track(&mut wall, again);
    let seen = |n: i64| *wall.path.get(n).unwrap();
    assert!(off(&seen(5), 5, 0.0) < 0.5 && off(&seen(38), 38, 6.0) < 0.5);
    assert!(
        off(&seen(22), 22, 6.0 * 7.0 / 15.0) < 0.6,
        "{}",
        off(&seen(22), 22, 2.8)
    );
}

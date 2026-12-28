use super::*;
use crate::{Track, TrackPoint, TrackState, TrackStep};

const CLIP: usize = 424;
const CUT: i64 = 256;
const SCALE: f64 = 2.0;
const SCENE: usize = 40;
const SPECKS: usize = 110;

fn camera(n: i64) -> [f64; 2] {
    let t = n as f64;
    [9.0 * (t * 0.31).sin(), 6.0 * (t * 0.27).cos()]
}

fn speck(which: usize, n: i64) -> [f64; 2] {
    let k = (which % SCENE) as f64;
    let [x, y] = camera(n);
    if which >= SCENE {
        let i = which - SCENE;
        let at = [
            400.0 + (i % 10) as f64 * 16.0,
            180.0 + (i / 10) as f64 * 28.0,
        ];
        return [at[0] + x + 6.0 * (n % 2) as f64, at[1] + y];
    }
    let at = match which % 4 {
        0 => [20.0 + k, 20.0 + 12.0 * k],
        1 => [930.0 - k, 20.0 + 12.0 * k],
        2 => [30.0 + 22.0 * k, 22.0],
        _ => [30.0 + 22.0 * k, 520.0 - (k % 3.0)],
    };
    [at[0] + x, at[1] + y]
}

fn followed(index: usize) -> Piece {
    let (first, end) = frames_of(index, CLIP);
    let (first, end) = (first as i64, end as i64);
    let from = (first - LEAD as i64).max(0);
    let mut tracks = Vec::new();
    for (start, stop) in [(0, CUT), (CUT + 1, CLIP as i64 - 1)] {
        let (start, stop) = (start.max(from), stop.min(end));
        for n in 0..SPECKS {
            let which = if index % 2 == 1 { SPECKS - 1 - n } else { n };
            let off = 0.3 * ((which * 7 + index) as f64).sin();
            let points: Vec<_> = (start..=stop)
                .map(|frame| {
                    let [x, y] = speck(which, frame);
                    let (x, y) = (x + off, y - off);
                    TrackPoint { frame, x, y }
                })
                .collect();
            if points.is_empty() {
                continue;
            }
            let step = TrackStep {
                a: [[1.0, 0.0], [0.0, 1.0]],
                ncc: 1.0,
                fb: 0.0,
            };
            tracks.push(Track {
                id: tracks.len() as u32,
                steps: vec![step; points.len() - 1],
                points,
                state: TrackState::Live,
                parent: None,
            });
        }
    }
    let set = TrackSet {
        tracks,
        width: 960,
        height: 540,
    };
    let jumps: Vec<_> = (from..end).map(|n| n == CUT).collect();
    measure(&set, &shape(from), &jumps, index, (first, end), &|| false).unwrap()
}

fn shape(decoded_from: i64) -> Shape {
    Shape {
        fps: 30.0,
        rate_scale: 1.0,
        decoded_from,
        first: 0,
        asked: 0,
        width: 1920,
        height: 1080,
        scale: SCALE,
    }
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.01
}

#[test]
fn a_clip_is_cut_into_pieces_that_share_one_frame() {
    for clip in [1usize, 2, 90, 129, 150, 161, 400, 1000] {
        let all: Vec<_> = (0..count(clip)).map(|n| frames_of(n, clip)).collect();
        assert_eq!(all[0].0, 0);
        assert_eq!(all[all.len() - 1].1, clip - 1);
        assert!(all.windows(2).all(|w| w[0].1 == w[1].0), "{clip}: {all:?}");
    }
    assert_eq!(covering((PIECE, PIECE + 1), 1000), (1, 1));
    assert_eq!(covering((3, PIECE + 1), 1000), (0, 1));
}

#[test]
fn pieces_join_into_one_shot_with_no_seam() {
    let pieces: Vec<_> = (0..count(CLIP)).map(followed).collect();
    assert_eq!(pieces.len(), 4);
    assert!(pieces.iter().all(Piece::is_sound));
    let all: Vec<_> = pieces.iter().collect();
    let (whole, names) = join(&all, &shape(0), &|| false).unwrap();
    assert_eq!((whole.first, whole.frames), (0, CLIP as u32));
    assert_eq!(whole.readout, [0.0; 2]);
    let moved = |a: i64, b: i64| {
        let (a, b) = (camera(a), camera(b));
        [(b[0] - a[0]) * SCALE, (b[1] - a[1]) * SCALE]
    };
    for (n, step) in (0..).zip(&whole.steps) {
        assert_eq!(step.cut, n == CUT, "step {n}");
        if !step.cut {
            let [a, b, x, y] = step.similarity;
            let [dx, dy] = moved(n, n + 1);
            assert!(near(a, 1.0) && near(b, 0.0), "step {n}");
            assert!(near(x, dx) && near(y, dy), "step {n}: {x} {y}");
        }
    }

    assert_eq!(whole.runs.len(), 2 * SPECKS);
    let mut scene = 0;
    for run in &whole.runs {
        let shot = if run.first == 0 { (0, 256) } else { (257, 423) };
        assert_eq!((run.first, run.last()), shot);
        let agreed = (run.first..run.last()).map(|n| run.agreed_at(n));
        if agreed.clone().all(|agreed| agreed) {
            scene += 1;
            let from = i64::from(run.first);
            for (n, p) in (from..).zip(&run.points) {
                let [dx, dy] = moved(from, n);
                let (x, y) = (p[0] - run.points[0][0], p[1] - run.points[0][1]);
                assert!(near(x.into(), dx) && near(y.into(), dy), "frame {n}");
            }
        } else {
            assert_eq!(agreed.filter(|agreed| *agreed).count(), 0);
        }
    }
    assert_eq!(scene, 2 * SCENE);
    assert_eq!(names.len(), 2 * SPECKS);
    let ids: Vec<_> = whole.runs.iter().map(|run| run.id).collect();
    assert!(names.iter().all(|(_, first)| ids.contains(first)));

    let (middle, _) = join(&all[1..3], &shape(0), &|| false).unwrap();
    assert_eq!((middle.first, middle.frames), (128, 257));
    assert_eq!(middle.steps, whole.steps[128..384]);
}

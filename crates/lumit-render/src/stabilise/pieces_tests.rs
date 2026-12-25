use super::pieces::{family, grown, retain};
use super::*;
use lumit_core::stabilise::frame::{Edges, Framing};
use lumit_core::stabilise::path::Model;
use lumit_core::stabilise::plan::{build, PlanRows, Smoothness};
use lumit_track::stabilise::pieces::{count, covering, frames_of, PIECE};

const W: usize = 480;
const H: usize = 320;
const PAD: usize = 40;

struct Panned {
    scene: Arc<Vec<f32>>,
    frames: usize,
    read: Arc<Mutex<Vec<usize>>>,
}

fn scene() -> Arc<Vec<f32>> {
    let (w, h) = (W + 2 * PAD, H + 2 * PAD);
    let mut out = vec![0.4f32; w * h];
    let mut state = 7u64;
    let mut next = |to: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (state >> 33) as usize % to
    };
    for i in 0..700 {
        let (x, y, r) = (next(w), next(h), 2 + next(7));
        let v = if i % 2 == 0 { 0.85 } else { 0.1 };
        for row in out.chunks_exact_mut(w).skip(y).take(r) {
            row.iter_mut().skip(x).take(r).for_each(|p| *p = v);
        }
    }
    Arc::new(out)
}

fn slide(n: usize) -> [f64; 2] {
    let t = n as f64;
    [
        7.0 * (t * 0.31).sin() + 3.0 * (t * 0.83).cos(),
        5.0 * (t * 0.27).cos() - 2.0 * (t * 0.71).sin(),
    ]
}

impl LumaFrames for Panned {
    fn info(&self) -> (usize, u32, u32, f64) {
        (self.frames, W as u32, H as u32, 30.0)
    }

    fn luma(&mut self, n: usize) -> Option<Vec<f32>> {
        self.read.lock().unwrap().push(n);
        let [dx, dy] = slide(n);
        let (x0, y0) = (PAD as f64 - dx, PAD as f64 - dy);
        let (ix, iy) = (x0.floor() as usize, y0.floor() as usize);
        let (fx, fy) = (x0.fract() as f32, y0.fract() as f32);
        let w = W + 2 * PAD;
        let mut out = Vec::with_capacity(W * H);
        for y in 0..H {
            let a = &self.scene[(iy + y) * w + ix..][..W + 1];
            let b = &self.scene[(iy + y + 1) * w + ix..][..W + 1];
            for x in 0..W {
                let top = a[x] + (a[x + 1] - a[x]) * fx;
                let low = b[x] + (b[x + 1] - b[x]) * fx;
                out.push(top + (low - top) * fy);
            }
        }
        Some(out)
    }
}

struct Clip {
    scene: Arc<Vec<f32>>,
    frames: usize,
    read: Arc<Mutex<Vec<usize>>>,
    named: Key,
    effect: Uuid,
}

impl Clip {
    fn new(frames: usize) -> Self {
        let effect = Uuid::now_v7();
        let print = Fingerprint {
            size: 1,
            mtime_secs: 0,
            head_tail_hash: effect.to_string(),
        };
        Clip {
            scene: scene(),
            frames,
            read: Arc::default(),
            named: family(
                &print,
                AnalysisSettings::default(),
                &MaskTrack::default(),
                None,
                1.0,
            ),
            effect,
        }
    }

    fn job(&self, reads: Reads) -> Job {
        let clip = Panned {
            scene: Arc::clone(&self.scene),
            frames: self.frames,
            read: Arc::clone(&self.read),
        };
        Job {
            effect: self.effect,
            source: Uuid::nil(),
            key: [0; 32],
            on_disk: false,
            settings: AnalysisSettings::default(),
            masks: MaskTrack::default(),
            open: Box::new(move || Some(Box::new(clip) as Box<dyn LumaFrames>)),
            fresh: false,
            reads,
            family: self.named,
            rate: None,
            rate_scale: 1.0,
        }
    }

    fn over(&self, span: (f64, f64)) -> (Analysis, Vec<(u32, u32)>) {
        let cancel = Arc::new(AtomicBool::new(false));
        grown(self.job(Reads::Pieces(span)), span, &cancel, &|_| {})
            .unwrap()
            .join(&cancel)
            .unwrap()
    }

    fn done(self) {
        retain(|id| *id != self.effect);
    }
}

fn rows(frames: usize) -> PlanRows {
    PlanRows {
        model: Model::Perspective,
        lock: None,
        smoothing: Smoothness::Even(20.0),
        keep_scale: false,
        framing: Framing {
            edges: Edges::Show,
            max_scale: 1.5,
            margin: 0.0,
            smooth_more: 1.0,
            fps: 30.0,
        },
        shown: (0, frames - 1),
        dropped: Vec::new(),
    }
}

fn furthest(a: &[lumit_core::stabilise::motion::Mat3], b: &[[[f64; 3]; 3]]) -> f64 {
    let corners = [[0.0, 0.0], [480.0, 0.0], [0.0, 320.0], [480.0, 320.0]];
    a.iter()
        .zip(b)
        .flat_map(|(a, b)| {
            corners.map(|p| {
                let at = lumit_core::stabilise::motion::apply;
                let (p, q) = (at(a, p).unwrap(), at(b, p).unwrap());
                (p[0] - q[0]).hypot(p[1] - q[1])
            })
        })
        .fold(0.0, f64::max)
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
fn an_analysis_grown_in_any_order_is_the_one_made_in_one_go() {
    let whole = (0.0, 12.9);
    let once = Clip::new(390);
    let (want, joined) = once.over(whole);
    assert_eq!(want.frames, 390);
    assert!(!joined.is_empty(), "specks carry on from piece to piece");
    let thirds = [(0.0, 4.0), (4.5, 8.0), (8.8, 12.9)];
    for order in [[0, 1, 2], [2, 0, 1], [1, 2, 0]] {
        let clip = Clip {
            scene: Arc::clone(&once.scene),
            ..Clip::new(390)
        };
        for n in order {
            clip.over(thirds[n]);
        }
        let before = clip.read.lock().unwrap().len();
        let (got, names) = clip.over(whole);
        assert_eq!(
            clip.read.lock().unwrap().len(),
            before,
            "nothing read again"
        );
        assert!(got == want && names == joined, "{order:?}");
        clip.done();
    }

    let cancel = Arc::new(AtomicBool::new(false));
    let (single, read) = analyse(once.job(Reads::Whole), &cancel, &|_| {}).unwrap();
    assert!(read);
    let (a, b) = (build(&want, 1, &rows(390)), build(&single, 2, &rows(390)));
    let apart = furthest(&a.maps, &b.maps);
    assert!(apart < 0.1, "{apart} px from one long analysis");
    once.done();
}

#[test]
fn a_longer_layer_reads_only_what_is_new_and_keeps_its_points() {
    let clip = Clip::new(520);
    let (short, _) = clip.over((4.6, 8.0));
    let first = clip.read.lock().unwrap().len();
    assert!(first <= PIECE + 2, "{first} frames read");
    let picked: Vec<u32> = (short.runs.iter())
        .filter(|r| r.first == 0)
        .map(|r| r.id)
        .collect();
    assert!(picked.len() > 50);
    let (long, joined) = clip.over((0.0, 8.0));
    assert_eq!(clip.read.lock().unwrap().len() - first, PIECE + 1);
    let filed = lumit_core::stabilise::analysis::Filed {
        key: [0; 32],
        source: Uuid::nil(),
        generation: 1,
        points: [0; 32],
        name: [0; 32],
        joined: Arc::new(joined),
        clip: 520,
        analysis: Arc::new(long),
    };
    assert!(picked.iter().all(|&id| filed.run_of(id).is_some()));
    clip.done();
}

#[test]
fn a_plain_clip_says_nothing_could_be_followed() {
    let clip = Clip::new(400);
    let mut plain = (*clip.scene).clone();
    plain.iter_mut().for_each(|p| *p = 0.5);
    let blank = Clip {
        scene: Arc::new(plain),
        ..Clip::new(400)
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let span = (0.0, 13.0);
    let found = grown(blank.job(Reads::Pieces(span)), span, &cancel, &|_| {}).unwrap();
    assert!(found.join(&cancel).is_err(), "nothing followed at all");
    blank.done();
    clip.done();
}

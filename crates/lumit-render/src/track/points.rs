use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use lumit_core::tracking::surface::over;
use lumit_core::tracking::{Mark, Path, Seen, Stretch};
use lumit_track::geom::{mul3, project, Mat3};
use lumit_track::patch::{joined, upright, Follower, Frame, Shape, Step, CORNERS};
use lumit_track::FramePlane;
use rayon::prelude::*;
use uuid::Uuid;

use super::{finish, report, start, AnalysisError, LumaFrames, OpenFrames, Progress, Requested};

pub struct Ask {
    pub id: Uuid,
    pub half: f64,
    pub reach: f64,
    pub path: Path,
    pub stretches: Vec<Stretch>,
}

pub type Found = HashMap<Uuid, BTreeMap<i64, Seen>>;

#[derive(Debug, Clone, Default)]
pub struct Live {
    pub frame: i64,
    pub found: Found,
}

fn lives() -> &'static Mutex<HashMap<Uuid, Live>> {
    static LIVES: OnceLock<Mutex<HashMap<Uuid, Live>>> = OnceLock::new();
    LIVES.get_or_init(Default::default)
}

pub fn live<T>(layer: Uuid, read: impl FnOnce(&Live) -> T) -> Option<T> {
    lives().lock().ok()?.get(&layer).map(read)
}

#[must_use]
pub fn is_running(layer: Uuid) -> bool {
    let held = super::jobs().lock().ok();
    held.is_some_and(|held| held.running.as_ref().is_some_and(|(id, _)| *id == layer))
}

#[must_use]
pub fn length(file: &lumit_media::sequence::MediaSource) -> Option<i64> {
    let index = crate::media_index::load_or_build_index(file).ok()?;
    i64::try_from(index.frame_count()).ok()
}

pub fn follow_points(
    layer: Uuid,
    asked: Vec<(OpenFrames, Vec<Ask>)>,
    done: impl FnOnce(Found, bool) + Send + 'static,
) -> Requested {
    start(layer, move |cancel| {
        let mut found = Found::new();
        let mut outcome = Ok(());
        for (open, points) in asked {
            match followed(layer, open, &points, cancel) {
                Ok(more) => found.extend(more),
                Err(why) => outcome = Err(why),
            }
            if outcome.is_err() || cancel.load(Ordering::Relaxed) {
                break;
            }
        }
        let stopped = cancel.load(Ordering::Relaxed);
        let none = found.is_empty();
        if !none {
            done(found, stopped || outcome.is_err());
        }
        let ended = match outcome {
            Ok(()) if stopped => Progress::Cancelled,
            Ok(()) if none => Progress::Failed(AnalysisError::Unreadable),
            Ok(()) => Progress::Done,
            Err(why) => Progress::Failed(why),
        };
        if let Ok(mut lives) = lives().lock() {
            lives.remove(&layer);
        }
        finish(layer, Some(ended));
    })
}

struct Run<'a> {
    ask: &'a Ask,
    from: i64,
    to: i64,
    key: i64,
    second: bool,
    stretch: usize,
    follower: Option<Follower>,
    steps: Option<Vec<Step>>,
}

impl Run<'_> {
    fn forwards(&self) -> bool {
        self.to > self.from
    }

    fn at(&self, frame: i64) -> bool {
        (self.from.min(self.to)..=self.from.max(self.to)).contains(&frame)
    }
}

fn runs(asked: &[Ask]) -> Vec<Run<'_>> {
    let mut out = Vec::new();
    for ask in asked {
        for (stretch, s) in ask.stretches.iter().enumerate() {
            let keyed = ask.path.get(s.to).is_some_and(|k| k.key);
            let back = keyed.then_some((s.to, s.from, true));
            for (from, to, second) in [Some((s.from, s.to, false)), back].into_iter().flatten() {
                let behind = |k: &i64| if to > from { *k <= from } else { *k >= from };
                let keys = || ask.path.keys();
                let near = if to > from {
                    keys().rfind(behind)
                } else {
                    keys().find(behind)
                };
                let key = near.or_else(|| keys().min_by_key(|k| (k - from).abs()));
                out.extend(key.map(|key| Run {
                    ask,
                    from,
                    to,
                    key,
                    second,
                    stretch,
                    follower: None,
                    steps: None,
                }));
            }
        }
    }
    out
}

fn warp(mark: &Mark, half: f64) -> Mat3 {
    if let Some(over) = mark.quad.as_ref().and_then(over) {
        let whole = mul3(&over, &[[0.5, 0.0, 0.5], [0.0, 0.5, 0.5], [0.0, 0.0, 1.0]]);
        return whole.map(|row| row.map(|v| v / whole[2][2]));
    }
    let (sin, cos) = mark.turn.to_radians().sin_cos();
    let mut out = upright(mark.at, half * mark.size);
    let size = out[0][0];
    (out[0][0], out[0][1]) = (size * cos, -size * sin);
    (out[1][0], out[1][1]) = (size * sin, size * cos);
    out
}

fn mark(warp: &Mat3, half: f64, last: f64) -> Mark {
    let turn = warp[1][0].atan2(warp[0][0]).to_degrees();
    Mark {
        at: [warp[0][2], warp[1][2]],
        turn: turn + 360.0 * ((last - turn) / 360.0).round(),
        size: warp[0][0].hypot(warp[1][0]) / half,
        quad: None,
    }
}

impl Ask {
    fn shape(&self) -> Shape {
        match self.path.iter().next() {
            Some((_, seen)) if seen.mark.quad.is_some() => Shape::Surface,
            _ => Shape::Point,
        }
    }
}

fn seen(step: &Step, ask: &Ask, last: f64) -> Seen {
    let corner = |k: usize| project(&step.warp, CORNERS[k]);
    let quad = match (ask.shape(), [corner(0), corner(1), corner(2), corner(3)]) {
        (Shape::Surface, [Some(a), Some(b), Some(c), Some(d)]) => Some([a, b, c, d]),
        _ => None,
    };
    let mark = match quad {
        Some(quad) => Mark::on(quad, ask.half, last),
        None => mark(&step.warp, ask.half, last),
    };
    Seen {
        score: step.score.clamp(0.0, 1.0),
        hidden: step.hidden,
        key: false,
        ..Seen::key(mark)
    }
}

struct Reader {
    frames: Box<dyn LumaFrames>,
    size: (usize, usize),
    held: VecDeque<(i64, Frame)>,
    room: usize,
}

impl Reader {
    fn new(frames: Box<dyn LumaFrames>) -> Result<Self, AnalysisError> {
        let (clip, w, h, fps) = frames.info();
        if clip == 0 || w == 0 || h == 0 || !fps.is_finite() || fps <= 0.0 {
            return Err(AnalysisError::NoFrames);
        }
        let size = (w as usize, h as usize);
        const MEMORY: usize = 384 << 20;
        let room = (MEMORY / (size.0 * size.1 * 6)).clamp(4, 24);
        Ok(Reader {
            frames,
            size,
            held: VecDeque::new(),
            room,
        })
    }

    fn read(&mut self, n: i64) -> Option<Frame> {
        let luma = self.frames.luma(usize::try_from(n).ok()?)?;
        let plane = FramePlane::new(&luma, self.size.0, self.size.1).ok()?;
        Some(Frame::new(plane))
    }

    fn take(&mut self, n: i64, forwards: bool) -> Option<Frame> {
        if let Some(at) = self.held.iter().position(|(k, _)| *k == n) {
            return self.held.remove(at).map(|(_, frame)| frame);
        }
        if forwards {
            return self.read(n);
        }
        self.held.clear();
        for k in (n - self.room as i64 + 1).max(0)..n {
            let frame = self.read(k);
            self.held.extend(frame.map(|frame| (k, frame)));
        }
        self.read(n)
    }
}

fn followed(
    layer: Uuid,
    open: OpenFrames,
    asked: &[Ask],
    cancel: &AtomicBool,
) -> Result<Found, AnalysisError> {
    let mut reader = Reader::new(open().ok_or(AnalysisError::Unreadable)?)?;
    let mut all = runs(asked);
    let first_way = all.first().is_none_or(Run::forwards);
    let way = |forwards: bool, all: &[Run<'_>]| -> Vec<i64> {
        let going: Vec<_> = all.iter().filter(|r| r.forwards() == forwards).collect();
        let low = going.iter().map(|r| r.from.min(r.to)).min();
        let high = going.iter().map(|r| r.from.max(r.to)).max();
        let (Some(low), Some(high)) = (low, high) else {
            return Vec::new();
        };
        let needed = |n: &i64| going.iter().any(|r| r.at(*n));
        let mut frames: Vec<i64> = (low..=high).filter(needed).collect();
        if !forwards {
            frames.reverse();
        }
        frames
    };
    let sweeps = [first_way, !first_way].map(|forwards| (forwards, way(forwards, &all)));
    let total = sweeps.iter().map(|s| s.1.len()).sum();
    let mut looks: HashMap<i64, Frame> = HashMap::new();
    for key in all.iter().filter(|r| r.key != r.from).map(|r| r.key) {
        if !looks.contains_key(&key) {
            looks.extend(reader.read(key).map(|frame| (key, frame)));
        }
    }
    let mut done = 0;
    'sweeps: for (forwards, frames) in &sweeps {
        let mut before: Option<Frame> = None;
        for &n in frames {
            if cancel.load(Ordering::Relaxed) {
                break 'sweeps;
            }
            report(layer, Progress::Tracking { done, total });
            done += 1;
            let now = reader.take(n, *forwards);
            let going = |r: &Run<'_>| r.forwards() == *forwards && r.at(n);
            let last = before.as_ref().or(now.as_ref());
            all.par_iter_mut()
                .filter(|r| going(r))
                .for_each(|run| one(run, n, now.as_ref(), last, &looks));
            if let Ok(mut lives) = lives().lock() {
                let live = lives.entry(layer).or_default();
                live.frame = n;
                for run in all.iter().filter(|r| going(r) && !r.second) {
                    let last = run.follower.as_ref().and_then(Follower::last);
                    let Some(step) = last.filter(|_| run.ask.path.get(n).is_none_or(|s| !s.key))
                    else {
                        continue;
                    };
                    let found = live.found.entry(run.ask.id).or_default();
                    let beside = n - if *forwards { 1 } else { -1 };
                    let turned = found.get(&beside).map_or(0.0, |s: &Seen| s.mark.turn);
                    found.insert(n, seen(&step, run.ask, turned));
                }
            }
            before = now;
        }
    }
    for run in &mut all {
        run.steps = run.follower.take().map(Follower::finish);
    }
    Ok(settled(&all))
}

fn one(
    run: &mut Run<'_>,
    n: i64,
    now: Option<&Frame>,
    before: Option<&Frame>,
    looks: &HashMap<i64, Frame>,
) {
    if n == run.from {
        let (ask, half) = (run.ask, run.ask.half);
        let Some(placed) = ask.path.get(run.key) else {
            return;
        };
        let begun = ask.path.get(n).unwrap_or(placed);
        let from = Step {
            warp: warp(&begun.mark, half),
            score: begun.score,
            hidden: begun.hidden,
        };
        let own = now.filter(|_| run.key == n);
        let Some(look) = own.or_else(|| looks.get(&run.key)) else {
            return;
        };
        let look_at = warp(&placed.mark, half);
        let reach = ask.reach;
        run.follower = Some(Follower::new(look, &look_at, ask.shape(), reach, from));
        return;
    }
    let Some(follower) = &mut run.follower else {
        return;
    };
    match (before, now) {
        (Some(before), Some(now)) => {
            follower.step(before, now);
        }
        _ => follower.skip(),
    }
}

fn settled(all: &[Run<'_>]) -> Found {
    let mut out = Found::new();
    for run in all.iter().filter(|r| !r.second) {
        let Some(steps) = &run.steps else { continue };
        let whole = (run.to - run.from).unsigned_abs() as usize + 1;
        let other = all
            .iter()
            .find(|r| r.second && r.ask.id == run.ask.id && r.stretch == run.stretch);
        let back = other.and_then(|r| r.steps.as_ref());
        let back = back.filter(|b| b.len() == whole && steps.len() == whole);
        let both = back.map(|back| {
            let back: Vec<Step> = back.iter().rev().copied().collect();
            joined(steps, &back)
        });
        let steps = both.as_ref().unwrap_or(steps);
        let way = if run.forwards() { 1 } else { -1 };
        let found = out.entry(run.ask.id).or_default();
        let mut turned = run.ask.path.get(run.from).map_or(0.0, |s| s.mark.turn);
        for (k, step) in steps.iter().enumerate() {
            let n = run.from + way * k as i64;
            let made = seen(step, run.ask, turned);
            turned = made.mark.turn;
            if run.ask.path.get(n).is_none_or(|s| !s.key) {
                found.insert(n, made);
            }
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use std::sync::{Arc, Mutex, PoisonError};

use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum BandRange<'a> {
    Fixed(f64, f64),
    Moving {
        until: f64,
        at: &'a dyn Fn(f64) -> (f64, f64),
        named: Option<u64>,
    },
}

#[derive(Clone, Copy)]
pub struct BandWant<'a> {
    pub layer: Option<Uuid>,
    pub clip: Option<Uuid>,
    pub range: BandRange<'a>,
}

#[derive(Debug, Clone)]
pub struct BandTrack {
    pub first: f64,
    pub step: f64,
    pub db: Arc<[f32]>,
    pub runs: Runs,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub floor: f64,
    pub ceiling: f64,
    pub threshold: f64,
    pub decay: f64,
}

impl Shape {
    #[must_use]
    pub fn level(&self, db: f64) -> f64 {
        let span = self.ceiling - self.floor;
        if span <= 0.0 {
            return f64::from(u8::from(db >= self.floor));
        }
        ((db - self.floor) / span).clamp(0.0, 1.0)
    }

    fn release(&self, dt: f64) -> f64 {
        if self.decay > 0.0 {
            (-dt / self.decay).exp()
        } else {
            0.0
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reading {
    pub level: f64,
    pub total: f64,
    pub open: bool,
    pub count: u32,
    pub opened: Option<f64>,
}

const REARM: f64 = 0.8;

#[derive(Debug, Clone, Copy)]
struct Walk {
    now: Reading,
    before: f64,
    at: f64,
}

impl Walk {
    fn step(&mut self, first: f64, t: f64, db: f64, shape: Shape) {
        let now = &mut self.now;
        let raw = shape.level(db);
        let dt = t - self.at;
        let level = raw.max(now.level * shape.release(dt));
        now.total += (now.level + level) * 0.5 * dt;
        now.level = level;
        let threshold = shape.threshold.max(1e-6);
        if now.open {
            now.open = raw >= threshold * REARM;
        } else if raw >= threshold {
            let share = if raw > self.before {
                ((threshold - self.before) / (raw - self.before)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            now.open = true;
            now.count += 1;
            now.opened = Some((self.at + share * dt).max(first));
        }
        self.before = raw;
        self.at = t;
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Shaped {
    Still([u64; 4]),
    Keyed(u64),
}

type Run = (Shaped, Arc<[Walk]>);

const EVERY: usize = 64;
const MOST_RUNS: usize = 16;

#[derive(Debug, Clone, Default)]
pub struct Runs(Arc<Mutex<Vec<Run>>>);

impl BandTrack {
    #[must_use]
    pub fn new(first: f64, step: f64, db: Arc<[f32]>) -> Self {
        Self {
            first,
            step,
            db,
            runs: Runs::default(),
        }
    }

    #[must_use]
    pub fn bytes(&self) -> usize {
        let run = self.db.len().div_ceil(EVERY) * std::mem::size_of::<Walk>();
        std::mem::size_of_val::<[f32]>(&self.db) + MOST_RUNS * run
    }

    fn time(&self, i: usize) -> f64 {
        self.first + i as f64 * self.step
    }

    fn start(&self) -> Walk {
        Walk {
            now: Reading::default(),
            before: 0.0,
            at: self.first - self.step,
        }
    }

    fn walk(
        &self,
        walk: &mut Walk,
        steps: std::ops::Range<usize>,
        shape_at: &mut dyn FnMut(f64) -> Shape,
    ) {
        for i in steps {
            let t = self.time(i);
            walk.step(self.first, t, f64::from(self.db[i]), shape_at(t));
        }
    }

    fn run(&self, key: Shaped, shape_at: &mut dyn FnMut(f64) -> Shape) -> Arc<[Walk]> {
        let held = || self.runs.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, run)) = held().iter().find(|(k, _)| *k == key) {
            return Arc::clone(run);
        }
        let mut walk = self.start();
        let made: Arc<[Walk]> = (0..self.db.len())
            .step_by(EVERY)
            .map(|from| {
                let before = walk;
                self.walk(&mut walk, from..(from + EVERY).min(self.db.len()), shape_at);
                before
            })
            .collect();
        let mut runs = held();
        if runs.len() >= MOST_RUNS {
            runs.remove(0);
        }
        runs.push((key, Arc::clone(&made)));
        made
    }

    fn held(&self, until: f64, key: Shaped, shape_at: &mut dyn FnMut(f64) -> Shape) -> Reading {
        if self.nothing(until) {
            return Reading::default();
        }
        let whole = self.whole(until);
        let from = whole / EVERY;
        let mut walk = self.run(key, shape_at)[from];
        self.walk(&mut walk, from * EVERY..whole + 1, shape_at);
        self.finish(walk, until, shape_at)
    }

    fn nothing(&self, until: f64) -> bool {
        self.db.is_empty() || self.step <= 0.0 || until < self.first
    }

    fn whole(&self, until: f64) -> usize {
        let steps = ((until - self.first) / self.step + 1e-6).floor() as usize;
        steps.min(self.db.len().saturating_sub(1))
    }

    fn finish(
        &self,
        mut walk: Walk,
        until: f64,
        shape_at: &mut dyn FnMut(f64) -> Shape,
    ) -> Reading {
        let done = self.whole(until);
        let left = until - self.time(done);
        if left <= self.step * 1e-6 {
            return walk.now;
        }
        let next = self.db.get(done + 1).copied().unwrap_or(SILENT_DB);
        let share = (left / self.step).min(1.0);
        let db = f64::from(self.db[done]) + f64::from(next - self.db[done]) * share;
        if left <= self.step {
            walk.step(self.first, until, db, shape_at(until));
            return walk.now;
        }
        let end = self.time(done + 1);
        walk.step(self.first, end, db, shape_at(end));
        let shape = shape_at(until);
        let rest = left - self.step;
        let now = &mut walk.now;
        now.total += now.level * shape.decay.max(0.0) * (1.0 - shape.release(rest));
        now.level *= shape.release(rest);
        now.open = false;
        walk.now
    }
}

#[must_use]
pub fn follow(track: &BandTrack, until: f64, shape_at: &mut dyn FnMut(f64) -> Shape) -> Reading {
    if track.nothing(until) {
        return Reading::default();
    }
    let mut walk = track.start();
    track.walk(&mut walk, 0..track.whole(until) + 1, shape_at);
    track.finish(walk, until, shape_at)
}

#[must_use]
pub fn follow_keyed(
    track: &BandTrack,
    until: f64,
    named: u64,
    shape_at: &mut dyn FnMut(f64) -> Shape,
) -> Reading {
    track.held(until, Shaped::Keyed(named), shape_at)
}

#[must_use]
pub fn follow_still(track: &BandTrack, until: f64, shape: Shape) -> Reading {
    let key = [shape.floor, shape.ceiling, shape.threshold, shape.decay].map(f64::to_bits);
    track.held(until, Shaped::Still(key), &mut |_| shape)
}

const SILENT_DB: f32 = -120.0;

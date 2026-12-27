use std::sync::Arc;

use uuid::Uuid;

#[derive(Clone, Copy)]
pub enum BandRange<'a> {
    Fixed(f64, f64),
    Moving {
        until: f64,
        at: &'a dyn Fn(f64) -> (f64, f64),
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

#[must_use]
pub fn follow(track: &BandTrack, until: f64, shape_at: &mut dyn FnMut(f64) -> Shape) -> Reading {
    let mut now = Reading::default();
    if track.db.is_empty() || track.step <= 0.0 || until < track.first {
        return now;
    }
    let mut before = 0.0;
    let mut at = track.first - track.step;
    let mut step = |now: &mut Reading, t: f64, db: f64| {
        let shape = shape_at(t);
        let raw = shape.level(db);
        let dt = t - at;
        let level = raw.max(now.level * shape.release(dt));
        now.total += (now.level + level) * 0.5 * dt;
        now.level = level;
        let threshold = shape.threshold.max(1e-6);
        if now.open {
            now.open = raw >= threshold * REARM;
        } else if raw >= threshold {
            let share = if raw > before {
                ((threshold - before) / (raw - before)).clamp(0.0, 1.0)
            } else {
                1.0
            };
            now.open = true;
            now.count += 1;
            now.opened = Some((at + share * dt).max(track.first));
        }
        before = raw;
        at = t;
    };
    let last = track.db.len() - 1;
    let whole = ((until - track.first) / track.step + 1e-6).floor() as usize;
    for (i, db) in track.db.iter().enumerate().take(whole + 1) {
        step(
            &mut now,
            track.first + i as f64 * track.step,
            f64::from(*db),
        );
    }
    let done = whole.min(last);
    let left = until - (track.first + done as f64 * track.step);
    if left > track.step * 1e-6 {
        let next = track.db.get(done + 1).copied().unwrap_or(SILENT_DB);
        let share = (left / track.step).min(1.0);
        let db = f64::from(track.db[done]) + f64::from(next - track.db[done]) * share;
        if left <= track.step {
            step(&mut now, until, db);
        } else {
            step(&mut now, track.first + (done + 1) as f64 * track.step, db);
            let shape = shape_at(until);
            let rest = left - track.step;
            now.total += now.level * shape.decay.max(0.0) * (1.0 - shape.release(rest));
            now.level *= shape.release(rest);
            now.open = false;
        }
    }
    now
}

const SILENT_DB: f32 = -120.0;

use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;
use web_time::{Duration, Instant};

const DIVISORS: [u32; 7] = [1, 2, 3, 4, 6, 8, 16];
const BUDGET: f64 = 0.025;
const SLOW: f64 = 2.0;
const GAP: Duration = Duration::from_millis(250);
const SCRUB: Duration = Duration::from_millis(150);
const RECENT: Duration = Duration::from_millis(400);
const AUTO_LIMIT: u32 = 8;
const UNMEASURED_PIXELS: u64 = 640 * 360;
const FILL_DEAR: f64 = 0.1;
const MEASURE_LIMIT: f64 = 0.25;
const STALE: Duration = Duration::from_secs(5);
const EASY: f64 = 0.15;
const UP: f64 = 0.8;
pub(crate) const MIDDLE: f64 = 0.4;
pub(crate) static PLAYHEAD_DRAGGED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

type Key = (Uuid, u32, u32);

#[derive(Default)]
struct Book {
    cost: [Option<f64>; DIVISORS.len()],
    gesture: Option<Gesture>,
    still: Option<(u64, u64, Instant)>,
    fill: Option<(u64, f64)>,
    dragged: bool,
    measure: Option<(u64, f64)>,
}

#[derive(Clone, Copy)]
struct Gesture {
    at: usize,
    last: Instant,
    slow: u32,
    frames: u32,
    eased: bool,
    from: Option<usize>,
}

static BOOKS: Mutex<Option<HashMap<Key, Book>>> = Mutex::new(None);

fn key(comp: Uuid, view: u32, scale: f32) -> Key {
    let rung = crate::render::quality_for(scale).display_scale;
    (comp, view, (rung * 1000.0).round() as u32)
}

fn with<R>(at: Key, f: impl FnOnce(&mut Book) -> R) -> R {
    let mut books = BOOKS.lock().unwrap_or_else(PoisonError::into_inner);
    let books = books.get_or_insert_with(HashMap::new);
    if books.len() >= 64 && !books.contains_key(&at) {
        books.clear();
    }
    f(books.entry(at).or_default())
}

fn top(limit: u32) -> usize {
    let cap = if limit == 0 { AUTO_LIMIT } else { limit };
    DIVISORS.iter().rposition(|d| *d <= cap).unwrap_or(0)
}

impl Book {
    fn estimate(&self, i: usize) -> Option<f64> {
        if let Some(c) = self.cost[i] {
            return Some(c);
        }
        let scaled = |j: usize| {
            self.cost[j].map(|c| {
                let r = f64::from(DIVISORS[j]) / f64::from(DIVISORS[i]);
                c * r * r
            })
        };
        (0..i)
            .rev()
            .find_map(scaled)
            .or_else(|| (i + 1..DIVISORS.len()).find_map(scaled))
    }

    fn fitting(&self, top: usize) -> usize {
        (0..=top)
            .find(|&i| self.estimate(i).is_none_or(|c| c <= BUDGET))
            .unwrap_or(top)
    }
}

pub(crate) fn pixels(doc: &lumit_core::model::Document, comp: Uuid, scale: f32) -> u64 {
    let full = doc
        .comp(comp)
        .map_or(0, |c| u64::from(c.width) * u64::from(c.height));
    (full as f64 * f64::from(scale * scale)) as u64
}

fn unmeasured(pixels: u64) -> usize {
    (1..=4u64)
        .position(|d| pixels / (d * d) <= UNMEASURED_PIXELS)
        .unwrap_or(3)
}

fn floor(pixels: u64) -> usize {
    if crate::framecache::gpu::unified() {
        unmeasured(pixels)
    } else {
        0
    }
}

pub(crate) fn drag_divisor(
    comp: Uuid,
    view: u32,
    scale: f32,
    pixels: u64,
    limit: u32,
    now: Instant,
) -> u32 {
    with(key(comp, view, scale), |b| {
        let top = top(limit);
        let fresh = b
            .gesture
            .is_none_or(|g| now.saturating_duration_since(g.last) > GAP);
        if fresh {
            let start = if b.dragged {
                floor(pixels)
            } else {
                unmeasured(pixels)
            };
            b.gesture = Some(Gesture {
                at: b.fitting(top).max(start).min(top),
                last: now,
                slow: 0,
                frames: 0,
                eased: false,
                from: None,
            });
        }
        match b.gesture.as_mut() {
            Some(g) => {
                g.last = now;
                g.at = g.at.max(floor(pixels)).min(top);
                DIVISORS[g.at]
            }
            None => 1,
        }
    })
}

pub(crate) fn observe_drag(comp: Uuid, view: u32, scale: f32, divisor: u32, cost: f64, limit: u32) {
    with(key(comp, view, scale), |b| {
        let Some(i) = DIVISORS.iter().position(|d| *d == divisor) else {
            return;
        };
        b.dragged = true;
        b.cost[i] = Some(b.cost[i].map_or(cost, |c| 0.5 * c + 0.5 * cost));
        let top = top(limit);
        let fits = (i..=top)
            .find(|&j| {
                let r = f64::from(DIVISORS[i]) / f64::from(DIVISORS[j]);
                cost * r * r <= BUDGET
            })
            .unwrap_or(top);
        let Some(g) = b.gesture.as_mut().filter(|g| g.at == i) else {
            return;
        };
        g.frames += 1;
        g.slow = if cost > SLOW * BUDGET { g.slow + 1 } else { 0 };
        let patience = if g.from.is_some() { 1 } else { 2 };
        if g.slow >= patience && g.at < top {
            g.at = g.from.take().unwrap_or(fits).max(g.at + 1).min(top);
            g.slow = 0;
        } else if !g.eased && g.frames >= 2 && g.at > 0 && cost <= EASY * BUDGET {
            g.from = Some(g.at);
            g.at = 0;
            g.eased = true;
            g.frames = 0;
        }
    });
}

pub(crate) fn yielded(comp: Uuid, view: u32, scale: f32, divisor: u32) {
    with(key(comp, view, scale), |b| {
        let Some(i) = DIVISORS.iter().position(|d| *d == divisor) else {
            return;
        };
        if let Some(g) = b.gesture.as_mut() {
            g.at = g.at.max(i + 1).min(DIVISORS.len() - 1);
            g.from = None;
            g.eased = true;
        }
    });
}

pub(crate) fn observe_still(comp: Uuid, view: u32, scale: f32, cost: f64) {
    with(key(comp, view, scale), |b| {
        b.cost[0] = Some(b.cost[0].map_or(cost, |c| 0.5 * c + 0.5 * cost));
    });
}

pub(crate) fn observe_cut(comp: Uuid, view: u32, scale: f32, cost: f64) {
    with(key(comp, view, scale), |b| {
        b.cost[0] = Some(b.cost[0].map_or(cost, |c| c.max(cost)));
    });
}

pub(crate) fn observe_fill(comp: Uuid, view: u32, scale: f32, revision: u64, cost: f64) {
    with(key(comp, view, scale), |b| {
        let was = b.fill.filter(|(r, _)| *r == revision);
        b.fill = Some((revision, was.map_or(cost, |(_, c)| 0.5 * c + 0.5 * cost)));
    });
}

pub(crate) fn fill_lull(comp: Uuid, view: u32, scale: f32, revision: u64) -> Duration {
    match with(key(comp, view, scale), |b| b.fill) {
        Some((r, c)) if r == revision && c > FILL_DEAR => Duration::from_millis(1500),
        _ => Duration::from_millis(200),
    }
}

pub(crate) fn measured_later(comp: Uuid, view: u32, scale: f32) -> bool {
    full_cost(comp, view, scale).is_none_or(|c| c <= MEASURE_LIMIT)
}

pub(crate) fn observe_measure(comp: Uuid, view: u32, scale: f32, revision: u64, cost: f64) {
    with(key(comp, view, scale), |b| {
        let was = b.measure.filter(|(r, _)| *r == revision);
        b.measure = Some((revision, was.map_or(cost, |(_, c)| c.max(cost))));
    });
}

pub(crate) fn measure_lull(comp: Uuid, view: u32, scale: f32, revision: u64) -> Option<Duration> {
    match with(key(comp, view, scale), |b| b.measure) {
        Some((r, c)) if c > MEASURE_LIMIT => (r != revision).then_some(STALE),
        _ => Some(Duration::ZERO),
    }
}

pub(crate) fn full_cost(comp: Uuid, view: u32, scale: f32) -> Option<f64> {
    with(key(comp, view, scale), |b| b.estimate(0))
}

pub(crate) fn still_asked(
    comp: Uuid,
    view: u32,
    scale: f32,
    frame: u64,
    revision: u64,
    now: Instant,
) -> (bool, bool, bool) {
    with(key(comp, view, scale), |b| {
        let edited = b.still.is_some_and(|(f, r, _)| f == frame && r != revision);
        let moved = b.still.is_some_and(|(f, _, _)| f != frame);
        let scrubbing = moved
            && b.still
                .is_some_and(|(_, _, at)| now.saturating_duration_since(at) < SCRUB);
        let dragged = b
            .gesture
            .is_some_and(|g| now.saturating_duration_since(g.last) < RECENT);
        b.still = Some((frame, revision, now));
        (scrubbing, scrubbing || dragged || edited, edited)
    })
}

pub(crate) fn edit_divisor(comp: Uuid, view: u32, scale: f32, limit: u32) -> u32 {
    with(key(comp, view, scale), |b| {
        if b.estimate(0).is_some_and(|cost| cost > SLOW * BUDGET) {
            DIVISORS[b.fitting(top(limit))]
        } else {
            1
        }
    })
}

pub(crate) fn slow(comp: Uuid, view: u32, scale: f32) -> bool {
    full_cost(comp, view, scale).is_none_or(|cost| cost > SLOW * BUDGET)
}

pub(crate) fn still_done(comp: Uuid, view: u32, scale: f32, now: Instant) {
    with(key(comp, view, scale), |b| {
        if let Some((_, _, at)) = b.still.as_mut() {
            *at = now;
        }
    });
}

pub(crate) fn scrub_divisor(comp: Uuid, view: u32, scale: f32, limit: u32, now: Instant) -> u32 {
    if crate::framecache::gpu::unified() || !PLAYHEAD_DRAGGED.load(Ordering::Relaxed) {
        return 1;
    }
    with(key(comp, view, scale), |b| {
        let top = top(limit);
        if b.gesture
            .is_none_or(|g| now.saturating_duration_since(g.last) > GAP)
        {
            b.gesture = Some(Gesture {
                at: b.fitting(top),
                last: now,
                slow: 0,
                frames: 0,
                eased: false,
                from: None,
            });
        }
        b.gesture.as_mut().map_or(1, |g| {
            g.last = now;
            g.at = g.at.min(top);
            DIVISORS[g.at]
        })
    })
}

pub(crate) fn observe_scrub(
    comp: Uuid,
    view: u32,
    scale: f32,
    divisor: u32,
    cost: f64,
    limit: u32,
) {
    if !PLAYHEAD_DRAGGED.load(Ordering::Relaxed) {
        return;
    }
    with(key(comp, view, scale), |b| {
        let Some(i) = DIVISORS.iter().position(|d| *d == divisor) else {
            return;
        };
        let at = |j: usize| {
            let r = f64::from(DIVISORS[i]) / f64::from(DIVISORS[j]);
            cost * r * r
        };
        let top = top(limit);
        let fits = (0..=top).find(|&j| at(j) <= BUDGET).unwrap_or(top);
        let up = (0..i).find(|&j| at(j) <= UP * BUDGET);
        let Some(g) = b.gesture.as_mut().filter(|g| g.at == i) else {
            return;
        };
        let avg = b.cost[i].map_or(cost, |c| 0.5 * (c + cost));
        b.cost[i] = Some(avg);
        g.slow = if cost > BUDGET { g.slow + 1 } else { 0 };
        if let Some(j) = up {
            g.at = j;
            g.slow = 0;
        } else if g.slow >= 2 {
            let finer = (0..i).find(|&j| b.cost[j].is_some_and(|c| c <= avg * 1.10));
            if let Some(j) = finer {
                g.at = j;
            } else if fits > i && b.cost[fits].is_none_or(|c| avg > c * 1.20) {
                g.at = fits;
            }
            g.slow = 0;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_comp_drags_coarse_and_a_quick_one_at_its_own_size() {
        let (quick, slow) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let (now, hd) = (Instant::now(), 1920 * 1080);
        observe_still(quick, 0, 1.0, 0.002);
        assert_eq!(drag_divisor(quick, 0, 1.0, hd, 0, now), 3);
        observe_drag(quick, 0, 1.0, 3, 0.001, 0);
        assert_eq!(drag_divisor(quick, 0, 1.0, hd, 0, now + GAP * 2), 1);
        observe_still(slow, 0, 1.0, 0.130);
        let d = drag_divisor(slow, 0, 1.0, hd, 0, now);
        assert!(d > 1, "{d}");
        assert_eq!(drag_divisor(slow, 0, 1.0, hd, 2, now + GAP * 2), 2);
    }
}

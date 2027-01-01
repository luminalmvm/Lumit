mod keys;
pub mod scan;

use super::{Animation, Clip, Rational, SideInterp};
use crate::anim::{span_cubic, Keyframe};

fn push_time(points: &mut Vec<Rational>, time: f64) {
    if let Ok(t) = Rational::from_f64_on_grid(time, Rational::FLICK_DEN) {
        points.push(t);
    }
}

fn cubic_turns(keys: &[Keyframe], index: usize, out: &mut Vec<Rational>) {
    let (x, y) = span_cubic(keys, index).control_points();
    let a = -y[0] + 3.0 * y[1] - 3.0 * y[2] + y[3];
    let b = 2.0 * (y[0] - 2.0 * y[1] + y[2]);
    let c = y[1] - y[0];
    let mut root = |t: f64| {
        if t > 0.0 && t < 1.0 {
            let w = 1.0 - t;
            push_time(
                out,
                w * w * w * x[0]
                    + 3.0 * w * w * t * x[1]
                    + 3.0 * w * t * t * x[2]
                    + t * t * t * x[3],
            );
        }
    };
    if a.abs() < 1e-14 {
        if b.abs() > 1e-14 {
            root(-c / b);
        }
    } else {
        let d = b * b - 4.0 * a * c;
        if d > 0.0 {
            let q = -0.5 * (b + d.sqrt().copysign(b));
            root(q / a);
            if q != 0.0 {
                root(c / q);
            }
        }
    }
}

impl Clip {
    pub fn source_bounds(&self) -> Option<(Rational, Rational)> {
        if self.expression_timing() {
            return None;
        }
        let start = self.source_at(self.place_start)?;
        let end = self.source_at(self.place_end())?;
        let mut range = (start.min(end), start.max(end));
        for local in self.source_turns() {
            let sampled = self.source_at(self.place_start.checked_add(local).ok()?)?;
            range = (range.0.min(sampled), range.1.max(sampled));
        }
        Some(range)
    }

    pub fn source_turns(&self) -> Vec<Rational> {
        let mut turns = Vec::new();
        let Some(Animation::Keyframed(keys)) = self.retime.as_ref().map(|p| &p.animation) else {
            return turns;
        };
        for (i, key) in keys.iter().enumerate() {
            if key.time >= self.place_duration {
                break;
            }
            if key.time > Rational::ZERO {
                turns.push(key.time);
            }
            let Some(to) = keys.get(i + 1) else {
                break;
            };
            if to.time <= Rational::ZERO || to.time <= key.time {
                continue;
            }
            match (key.interp_out, to.interp_in) {
                (SideInterp::Hold, _) | (SideInterp::Linear, SideInterp::Linear) => {}
                (SideInterp::Dynamic(curve), _) => {
                    let start = key.time.to_f64();
                    let length = to.time.to_f64() - start;
                    let mut before = curve.shape(0.);
                    let mut last = curve.shape(1. / 256.);
                    for j in 2..=256 {
                        let after = curve.shape(f64::from(j) / 256.);
                        if (last - before) * (after - last) < 0.0 {
                            let mut a = f64::from(j - 2) / 256.;
                            let mut b = f64::from(j) / 256.;
                            for _ in 0..28 {
                                let (l, r) = ((2. * a + b) / 3., (a + 2. * b) / 3.);
                                if (curve.shape(l) < curve.shape(r)) == (last > before) {
                                    a = l;
                                } else {
                                    b = r;
                                }
                            }
                            push_time(&mut turns, start + length * (a + b) / 2.);
                        }
                        before = last;
                        last = after;
                    }
                }
                _ => cubic_turns(keys, i, &mut turns),
            }
        }
        turns.retain(|t| *t > Rational::ZERO && *t < self.place_duration);
        turns.sort_unstable();
        turns.dedup();
        turns
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SourceVisit {
    pub source: Rational,
    pub first: Rational,
    pub last: Rational,
    pub end_exclusive: bool,
    pub speed_in: f64,
    pub speed_out: f64,
}

impl Clip {
    fn source_slopes(&self, local: Rational) -> (f64, f64) {
        let Some(map) = self.retime.as_ref() else {
            return (1., 1.);
        };
        let t = local.to_f64();
        match &map.animation {
            Animation::Static(_) => (0., 0.),
            Animation::Keyframed(keys) => {
                let speed = |i: usize| {
                    if i == 0 || i >= keys.len() {
                        return 0.;
                    }
                    crate::anim::evaluate_speed_span(keys, i - 1, t)
                };
                (
                    speed(keys.partition_point(|k| k.time < local)),
                    speed(keys.partition_point(|k| k.time <= local)),
                )
            }
            Animation::Layered(_) | Animation::Expression(_) => {
                let sample = |t| super::placement::mapped_time(map, t);
                let centre = sample(t);
                const H: f64 = 1e-5;
                ((centre - sample(t - H)) / H, (sample(t + H) - centre) / H)
            }
        }
    }

    pub fn source_visit(&self, local: Rational) -> Option<SourceVisit> {
        let source = self.source_at(self.place_start.checked_add(local).ok()?)?;
        let (speed_in, speed_out) = self.source_slopes(local);
        Some(SourceVisit {
            source,
            first: local,
            last: local,
            end_exclusive: false,
            speed_in,
            speed_out,
        })
    }

    pub fn expression_timing(&self) -> bool {
        matches!(
            self.retime.as_ref().map(|p| &p.animation),
            Some(Animation::Expression(_))
        )
    }

    pub fn source_visits(&self, requested: &[Rational]) -> Option<Vec<SourceVisit>> {
        if self.expression_timing() {
            return None;
        }
        let mut keys = requested.to_vec();
        keys.sort_unstable();
        keys.dedup();
        let mut split = self.source_turns();
        split.push(self.place_duration);
        self.visits_between(&keys, Rational::ZERO, split.into_iter().map(Some))
    }

    fn visits_between(
        &self,
        keys: &[Rational],
        mut a: Rational,
        split: impl Iterator<Item = Option<Rational>>,
    ) -> Option<Vec<SourceVisit>> {
        let mut result = Vec::new();
        if keys.is_empty() || self.place_duration <= Rational::ZERO {
            return Some(result);
        }
        let at = |t: Rational| self.source_at(self.place_start.checked_add(t).ok()?);
        let mut from = at(a)?;
        let mut visits = std::collections::BTreeMap::<Rational, Vec<SourceVisit>>::new();
        for b in split {
            let b = b?;
            let to = at(b)?;
            let blank = self.retime.as_ref().is_some_and(|p| {
                let Animation::Keyframed(keys) = &p.animation else {
                    return false;
                };
                let idx = keys.partition_point(|k| k.time <= a);
                idx > 0 && idx < keys.len() && matches!(keys[idx - 1].interp_out, SideInterp::Hold)
            });
            let slice = keys.partition_point(|key| *key < from.min(to))
                ..keys.partition_point(|key| *key <= from.max(to));
            for &key in &keys[slice] {
                let (first, last) = if from == to || blank {
                    if key == from {
                        (a, b)
                    } else if key == to {
                        (b, b)
                    } else {
                        continue;
                    }
                } else {
                    let Some(local) = self.crossing(a, b, from, to, key) else {
                        continue;
                    };
                    (local, local)
                };
                let end_exclusive = blank && from != to && key == from;
                let (speed_in, mut speed_out) = self.source_slopes(first);
                if end_exclusive {
                    speed_out = 0.0;
                } else if first != last {
                    speed_out = self.source_slopes(last).1;
                }
                let entries = visits.entry(key).or_default();
                if let Some(prev) = entries.last_mut().filter(|v| v.last == first) {
                    prev.last = last;
                    prev.end_exclusive = end_exclusive;
                    prev.speed_out = speed_out;
                } else {
                    entries.push(SourceVisit {
                        source: key,
                        first,
                        last,
                        end_exclusive,
                        speed_in,
                        speed_out,
                    });
                }
            }
            a = b;
            from = to;
        }
        for span in visits.into_values() {
            result.extend(span);
        }
        result.sort_by_key(|v| (v.first, v.last));
        Some(result)
    }

    fn crossing(
        &self,
        a: Rational,
        b: Rational,
        from: Rational,
        to: Rational,
        key: Rational,
    ) -> Option<Rational> {
        if key == from {
            return Some(a);
        }
        if key == to {
            return Some(b);
        }
        let Some(map) = self.retime.as_ref() else {
            return key.checked_sub(self.source_in).ok();
        };
        if let Animation::Keyframed(keys) = &map.animation {
            let i = keys.partition_point(|k| k.time <= a);
            if i > 0
                && i < keys.len()
                && matches!(
                    (keys[i - 1].interp_out, keys[i].interp_in),
                    (SideInterp::Linear, SideInterp::Linear)
                )
            {
                if let Ok(tau) = key
                    .checked_sub(from)
                    .and_then(|d| d.checked_div(to.checked_sub(from)?))
                    .and_then(|d| d.checked_mul(b.checked_sub(a)?))
                    .and_then(|d| d.checked_add(a))
                {
                    return Some(tau);
                }
            }
        }
        let (mut lo, mut hi) = (a.to_f64(), b.to_f64());
        for _ in 0..64 {
            let mid = (lo + hi) * 0.5;
            if mid == lo || mid == hi {
                break;
            }
            if (super::placement::mapped_time(map, mid) < key.to_f64()) == (from < to) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        if self.expression_timing() {
            let close = |t| (super::placement::mapped_time(map, t) - key.to_f64()).abs();
            let limit = 1.0 / Rational::FLICK_DEN as f64 + f64::EPSILON * key.to_f64().abs() * 16.0;
            if close(lo).min(close(hi)) > limit {
                return None;
            }
        }
        Rational::from_f64_on_grid((lo + hi) * 0.5, Rational::FLICK_DEN).ok()
    }
}

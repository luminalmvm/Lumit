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
    pub speed: f64,
}

impl Clip {
    pub fn source_visits(&self, requested: &[Rational]) -> Option<Vec<SourceVisit>> {
        let mut keys = requested.to_vec();
        keys.sort_unstable();
        keys.dedup();
        let mut result = Vec::new();
        if keys.is_empty() || self.place_duration <= Rational::ZERO {
            return Some(result);
        }
        let mut split = self.source_turns();
        if matches!(
            self.retime.as_ref().map(|p| &p.animation),
            Some(Animation::Expression(_))
        ) {
            for i in 1..=512_i64 {
                split.push(
                    self.place_duration
                        .checked_mul(Rational::new(i, 513).ok()?)
                        .ok()?,
                );
            }
        }
        split.push(self.place_duration);
        let at = |t: Rational| self.source_at(self.place_start.checked_add(t).ok()?);
        let mut a = Rational::ZERO;
        let mut from = at(a)?;
        let mut visits = std::collections::BTreeMap::<Rational, Vec<SourceVisit>>::new();
        for b in split {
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
                let (first, last, speed) = if from == to || blank {
                    if key == from {
                        (a, b, 0.)
                    } else if key == to {
                        (b, b, 0.)
                    } else {
                        continue;
                    }
                } else {
                    let local = self.crossing(a, b, from, to, key)?;
                    let start = a.to_f64();
                    let end = b.to_f64();
                    let near = ((end - start) * 1e-5).clamp(1e-8, 1e-4);
                    let left = (local.to_f64() - near).max(start);
                    let right = (local.to_f64() + near).min(end);
                    let at = |t: f64| self.held_source_time(self.place_start.to_f64() + t);
                    let speed = if right > left {
                        (at(right) - at(left)) / (right - left)
                    } else {
                        0.
                    };
                    (local, local, speed)
                };
                let entries = visits.entry(key).or_default();
                if let Some(prev) = entries.last_mut().filter(|v| v.last == first) {
                    prev.last = last;
                    if first != last {
                        prev.speed = 0.;
                    }
                } else {
                    entries.push(SourceVisit {
                        source: key,
                        first,
                        last,
                        speed,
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
        Rational::from_f64_on_grid((lo + hi) * 0.5, Rational::FLICK_DEN).ok()
    }
}

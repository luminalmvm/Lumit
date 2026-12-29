use std::rc::Rc;

use crate::files::Reader;
use crate::{Interpolation, SceneError};

const DENSE: f64 = 30.0;
const MOST_DENSE: f64 = 100_000.0;

pub(crate) struct Source {
    pub values: Rc<Vec<f32>>,
    pub first: usize,
    pub stride: usize,
}

impl Source {
    pub fn at<const N: usize>(&self, k: usize) -> Option<[f32; N]> {
        let from = k.checked_mul(self.stride)?.checked_add(self.first)?;
        self.values.get(from..from.checked_add(N)?)?.try_into().ok()
    }

    pub fn count(&self) -> usize {
        self.values.len().saturating_sub(self.first) / self.stride
    }
}

pub(crate) struct Curve<'a> {
    pub sid: &'a str,
    pub member: Option<usize>,
    pub times: Rc<Vec<f32>>,
    pub values: Source,
    pub kinds: Vec<&'a str>,
    pub leaving: Option<Source>,
    pub coming: Option<Source>,
}

pub(crate) fn between(first: f64, last: f64, rate: f64) -> impl Iterator<Item = f64> {
    let step = rate / DENSE;
    let count = (last - first) / step;
    let count = if count < MOST_DENSE { count as u32 } else { 0 };
    (0..count).map(move |k| first + f64::from(k) * step)
}

pub(crate) fn moments(
    r: &mut Reader,
    moving: &[(usize, Rc<Curve>)],
    turning: bool,
) -> Result<(Vec<f32>, Interpolation), SceneError> {
    let mut times = Vec::new();
    for (_, curve) in moving {
        r.take(curve.times.len().saturating_mul(8))?;
        r.step(0, curve.kinds.len())?;
        times.extend_from_slice(&curve.times);
    }
    let all = |kind: &str| {
        let mut kinds = moving.iter().map(|m| &m.1.kinds);
        kinds.all(|k| !k.is_empty() && k.iter().all(|k| *k == kind))
    };
    let how = if all("STEP") {
        Interpolation::Step
    } else {
        Interpolation::Linear
    };
    let first = times.iter().copied().fold(f32::INFINITY, f32::min);
    let last = times.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if how == Interpolation::Linear && (turning || !all("LINEAR")) {
        times.extend(between(first.into(), last.into(), 1.0).map(|t| t as f32));
    }
    times.sort_by(f32::total_cmp);
    times.dedup();
    Ok((times, how))
}

impl Curve<'_> {
    pub fn sample(&self, t: f32, out: &mut [f32]) {
        let times = self.times.as_slice();
        let after = times.partition_point(|&x| x <= t);
        let b = after.min(times.len() - 1);
        let a = after.saturating_sub(1).min(b);
        let span = times[b] - times[a];
        let first = self.member.unwrap_or(0);
        let width = if self.member.is_some() {
            1
        } else {
            self.values.stride
        };
        let value = |source: &Source, k: usize, d: usize| {
            let at = k.checked_mul(source.stride)?.checked_add(source.first)?;
            source.values.get(at.checked_add(d)?).copied()
        };
        for d in 0..width.min(out.len().saturating_sub(first)) {
            let (Some(x), Some(y)) = (value(&self.values, a, d), value(&self.values, b, d)) else {
                return;
            };
            let kind = self.kinds.get(a).copied().unwrap_or("LINEAR");
            let u = if span > 0.0 {
                (t - times[a]) / span
            } else {
                0.0
            };
            out[first + d] = match (kind, &self.leaving, &self.coming) {
                ("STEP", ..) => x,
                ("BEZIER" | "HERMITE", Some(leaving), Some(coming)) => {
                    let pull = |source: &Source, k: usize, third: f32| {
                        let pairs = source.stride >= width * 2;
                        let time = if pairs { value(source, k, d * 2) } else { None };
                        let rise = value(source, k, if pairs { d * 2 + 1 } else { d });
                        (time, rise.unwrap_or(0.0), third)
                    };
                    let place =
                        |(time, rise, third): (Option<f32>, f32, f32), key: usize, end: f32| {
                            let (at, rise) = if kind == "HERMITE" {
                                let side = if key == a { 1.0 } else { -1.0 };
                                let time = time.map(|t| times[key] + side * t / 3.0);
                                (time, end + side * rise / 3.0)
                            } else {
                                (time, rise)
                            };
                            let at = at
                                .map_or(third, |at| (at - times[a]) / span.max(f32::MIN_POSITIVE));
                            (at.clamp(0.0, 1.0), rise)
                        };
                    let (x1, y1) = place(pull(leaving, a, 1.0 / 3.0), a, x);
                    let (x2, y2) = place(pull(coming, b, 2.0 / 3.0), b, y);
                    let bend = |s: f32, p: [f32; 4]| {
                        let n = 1.0 - s;
                        n * n * n * p[0]
                            + 3.0 * n * n * s * p[1]
                            + 3.0 * n * s * s * p[2]
                            + s * s * s * p[3]
                    };
                    let (mut low, mut high) = (0.0f32, 1.0f32);
                    for _ in 0..20 {
                        let middle = (low + high) / 2.0;
                        if bend(middle, [0.0, x1, x2, 1.0]) < u {
                            low = middle;
                        } else {
                            high = middle;
                        }
                    }
                    bend((low + high) / 2.0, [x, y1, y2, y])
                }
                _ => x + (y - x) * u,
            };
        }
    }
}

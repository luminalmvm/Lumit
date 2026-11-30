use std::borrow::Cow;
use std::f64::consts::TAU;

use serde::{Deserialize, Serialize};

use super::{resolved_side, Keyframe, SideInterp};
use crate::time::Rational;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DynamicKind {
    Back,
    Bounce,
    Elastic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EaseDirection {
    In,
    Out,
    InOut,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DynamicEase {
    pub kind: DynamicKind,
    pub direction: EaseDirection,
    pub amplitude: f64,
    pub period: f64,
}

const BACK_STRENGTH: f64 = 1.70158;
const BOUNCE_N: f64 = 7.5625;
const BOUNCE_D: f64 = 2.75;
const ELASTIC_STEPS_PER_PERIOD: f64 = 8.0;
const MAX_BAKED_STEPS: usize = 256;

impl DynamicEase {
    #[must_use]
    pub fn new(kind: DynamicKind, direction: EaseDirection) -> Self {
        Self {
            kind,
            direction,
            amplitude: 1.0,
            period: 0.3,
        }
    }

    #[must_use]
    pub fn shape(self, u: f64) -> f64 {
        if u <= 0.0 {
            return 0.0;
        }
        if u >= 1.0 {
            return 1.0;
        }
        match self.kind {
            DynamicKind::Back => self.back(u),
            DynamicKind::Bounce => bounce(self.direction, u),
            DynamicKind::Elastic => self.elastic(u),
        }
    }

    fn back(self, u: f64) -> f64 {
        let s = BACK_STRENGTH * self.amplitude.max(0.0);
        match self.direction {
            EaseDirection::In => u * u * ((s + 1.0) * u - s),
            EaseDirection::Out => {
                let w = u - 1.0;
                w * w * ((s + 1.0) * w + s) + 1.0
            }
            EaseDirection::InOut => {
                let s2 = s * 1.525;
                if u < 0.5 {
                    let p = 2.0 * u;
                    0.5 * p * p * ((s2 + 1.0) * p - s2)
                } else {
                    let p = 2.0 * u - 2.0;
                    0.5 * (p * p * ((s2 + 1.0) * p + s2) + 2.0)
                }
            }
        }
    }

    fn elastic_period(self) -> f64 {
        self.period.clamp(0.02, 2.0)
    }

    fn elastic(self, u: f64) -> f64 {
        let a = self.amplitude.max(1.0);
        let p = self.elastic_period();
        let decay = |x: f64| (2f64.powf(-10.0 * x) - 2f64.powi(-10)) / (1.0 - 2f64.powi(-10));
        let out_e = |u: f64, p: f64| {
            let s = p / TAU * (1.0 / a).asin();
            a * decay(u) * ((u - s) * TAU / p).sin() + 1.0
        };
        let in_e = |u: f64, p: f64| 1.0 - out_e(1.0 - u, p);
        match self.direction {
            EaseDirection::Out => out_e(u, p),
            EaseDirection::In => in_e(u, p),
            EaseDirection::InOut if u < 0.5 => 0.5 * in_e(2.0 * u, 2.0 * p),
            EaseDirection::InOut => 0.5 * out_e(2.0 * u - 1.0, 2.0 * p) + 0.5,
        }
    }

    #[must_use]
    pub fn slope_at(self, u: f64) -> f64 {
        let h = 1e-4;
        let (lo, hi) = ((u - h).max(0.0), (u + h).min(1.0));
        (self.shape(hi) - self.shape(lo)) / (hi - lo)
    }

    fn one_sided_slope(self, u: f64, h: f64) -> f64 {
        let f = |k: f64| self.shape(u + k * h);
        (-11.0 * f(0.0) + 18.0 * f(1.0) - 9.0 * f(2.0) + 2.0 * f(3.0)) / (6.0 * h)
    }

    fn breakpoints(self) -> Vec<f64> {
        let mut points: Vec<f64> = match self.kind {
            DynamicKind::Back => Vec::new(),
            DynamicKind::Bounce => {
                let out = [1.0 / BOUNCE_D, 2.0 / BOUNCE_D, 2.5 / BOUNCE_D];
                match self.direction {
                    EaseDirection::Out => out.to_vec(),
                    EaseDirection::In => out.iter().map(|k| 1.0 - k).collect(),
                    EaseDirection::InOut => out
                        .iter()
                        .flat_map(|k| [(1.0 - k) / 2.0, 0.5 + k / 2.0])
                        .collect(),
                }
            }
            DynamicKind::Elastic => {
                let step = (self.elastic_period() / ELASTIC_STEPS_PER_PERIOD)
                    .max(1.0 / MAX_BAKED_STEPS as f64);
                (1..MAX_BAKED_STEPS)
                    .map(|k| k as f64 * step)
                    .take_while(|u| *u < 1.0)
                    .collect()
            }
        };
        if self.direction == EaseDirection::InOut {
            points.push(0.5);
        }
        points.sort_by(f64::total_cmp);
        points
    }
}

fn bounce_out(u: f64) -> f64 {
    let (n, d) = (BOUNCE_N, BOUNCE_D);
    if u < 1.0 / d {
        n * u * u
    } else if u < 2.0 / d {
        let u = u - 1.5 / d;
        n * u * u + 0.75
    } else if u < 2.5 / d {
        let u = u - 2.25 / d;
        n * u * u + 0.9375
    } else {
        let u = u - 2.625 / d;
        n * u * u + 0.984375
    }
}

fn bounce(direction: EaseDirection, u: f64) -> f64 {
    let bounce_in = |u: f64| 1.0 - bounce_out(1.0 - u);
    match direction {
        EaseDirection::Out => bounce_out(u),
        EaseDirection::In => bounce_in(u),
        EaseDirection::InOut if u < 0.5 => 0.5 * bounce_in(2.0 * u),
        EaseDirection::InOut => 0.5 * bounce_out(2.0 * u - 1.0) + 0.5,
    }
}

fn plain(side: SideInterp) -> SideInterp {
    match side {
        SideInterp::Dynamic(_) => SideInterp::Linear,
        other => other,
    }
}

#[must_use]
pub fn baked(keys: &[Keyframe]) -> Cow<'_, [Keyframe]> {
    let is_dynamic = |s: SideInterp| matches!(s, SideInterp::Dynamic(_));
    if !keys
        .iter()
        .any(|k| is_dynamic(k.interp_in) || is_dynamic(k.interp_out))
    {
        return Cow::Borrowed(keys);
    }
    let mut out: Vec<Keyframe> = Vec::with_capacity(keys.len());
    let mut next_in = None;
    for (i, key) in keys.iter().enumerate() {
        let touches_dynamic =
            is_dynamic(key.interp_out) || (i > 0 && is_dynamic(keys[i - 1].interp_out));
        let side = |stored: SideInterp, is_out: bool| {
            plain(if touches_dynamic {
                resolved_side(keys, i, is_out)
            } else {
                stored
            })
        };
        out.push(Keyframe {
            interp_in: next_in.take().unwrap_or(side(key.interp_in, false)),
            interp_out: side(key.interp_out, true),
            ..*key
        });
        if let (SideInterp::Dynamic(ease), Some(next)) = (key.interp_out, keys.get(i + 1)) {
            next_in = bake_span(&mut out, next, ease);
        }
    }
    Cow::Owned(out)
}

fn bake_span(out: &mut Vec<Keyframe>, b: &Keyframe, ease: DynamicEase) -> Option<SideInterp> {
    let a = *out.last()?;
    let (t1, t2) = (a.time.to_f64(), b.time.to_f64());
    let dt = t2 - t1;
    if dt <= 0.0 {
        return None;
    }
    let rate = (b.value - a.value) / dt;
    let h = 1e-4;
    let side = |u: f64, h: f64| SideInterp::Bezier {
        speed: rate * ease.one_sided_slope(u, h),
        influence: 1.0 / 3.0,
    };
    if let Some(first) = out.last_mut() {
        first.interp_out = side(0.0, h);
    }
    for u in ease.breakpoints() {
        let Ok(time) = Rational::from_f64_on_grid(t1 + dt * u, Rational::FLICK_DEN) else {
            continue;
        };
        if out.last().is_some_and(|k| time <= k.time) || time >= b.time {
            continue;
        }
        let at = (time.to_f64() - t1) / dt;
        out.push(Keyframe {
            time,
            value: a.value + (b.value - a.value) * ease.shape(at),
            interp_in: side(u, -h),
            interp_out: side(u, h),
        });
    }
    Some(side(1.0, -h))
}

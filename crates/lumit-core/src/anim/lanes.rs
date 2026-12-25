use super::{evaluate, Animation, Rational};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Blend {
    Additive,
    Multiply,
    Override,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lane {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub blend: Blend,
    pub value: Animation,
    pub weight: Animation,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stack {
    pub base: Animation,
    pub lanes: Vec<Lane>,
}

impl Stack {
    pub fn apply(&self, mut current: f64, time: f64) -> f64 {
        for lane in &self.lanes {
            if !lane.enabled {
                continue;
            }
            let weight = lane.weight.sample(time, &|_| 0.0).clamp(0.0, 100.0) / 100.0;
            if weight == 0.0 {
                continue;
            }
            let v = lane.value.sample(time, &|_| 0.0);
            let target = match lane.blend {
                Blend::Additive => current + v,
                Blend::Multiply => current * (v / 100.0),
                Blend::Override => v,
            };
            let result = if weight == 1.0 {
                target
            } else {
                current * (1.0 - weight) + target * weight
            };
            if result.is_finite() {
                current = result;
            }
        }
        current
    }

    pub(super) fn scale_values(&mut self, factor: f64) {
        self.base.scale_values(factor);
        for lane in &mut self.lanes {
            if lane.blend != Blend::Multiply {
                lane.value.scale_values(factor);
            }
        }
    }
}

impl Animation {
    pub fn map_clock(
        &mut self,
        keys: &mut impl FnMut(&mut Vec<super::Keyframe>) -> Option<()>,
    ) -> Option<()> {
        match self {
            Self::Layered(stack) => {
                stack.base.map_clock(keys)?;
                for lane in &mut stack.lanes {
                    lane.value.map_clock(keys)?;
                    lane.weight.map_clock(keys)?;
                }
            }
            Self::Keyframed(k) => {
                let last = k.last().map_or(0.0, |x| x.value);
                keys(k)?;
                if k.is_empty() {
                    *self = Self::Static(last);
                }
            }
            _ => {}
        }
        Some(())
    }

    pub fn stretched(&self, about: Rational, factor: Rational) -> Option<Self> {
        if matches!(self.base(), Self::Expression(_)) || factor <= Rational::ZERO {
            return None;
        }
        let mut next = self.clone();
        next.map_clock(&mut |keys| {
            *keys = crate::retime::stretch_keys(keys, about, factor)?;
            Some(())
        })?;
        Some(next)
    }

    pub fn visit_times(&self, visit: &mut impl FnMut(Rational)) {
        match self {
            Self::Layered(s) => {
                s.base.visit_times(visit);
                for l in &s.lanes {
                    l.value.visit_times(visit);
                    l.weight.visit_times(visit);
                }
            }
            Self::Keyframed(keys) => keys.iter().for_each(|k| visit(k.time)),
            _ => {}
        }
    }

    pub fn base(&self) -> &Self {
        match self {
            Self::Layered(s) => &s.base,
            _ => self,
        }
    }

    pub fn base_mut(&mut self) -> &mut Self {
        match self {
            Self::Layered(s) => &mut s.base,
            _ => self,
        }
    }

    pub fn with_base(&self, base: Self) -> Self {
        match self {
            Self::Layered(stack) => Self::Layered(Box::new(Stack {
                base,
                lanes: stack.lanes.clone(),
            })),
            _ => base,
        }
    }

    pub fn sample(&self, time: f64, expression: &dyn Fn(&str) -> f64) -> f64 {
        match self {
            Self::Static(v) => *v,
            Self::Keyframed(keys) => evaluate(keys, time).unwrap_or(0.0),
            Self::Expression(text) => expression(text),
            Self::Layered(s) => s.apply(s.base.sample(time, expression), time),
        }
    }
}

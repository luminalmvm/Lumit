use super::{evaluate, Animation, Property, Rational, SideInterp};
use crate::expression::ExpressionContext;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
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
    #[serde(default)]
    pub linked: bool,
    pub blend: Blend,
    #[serde(deserialize_with = "read_curve")]
    pub value: Property,
    #[serde(deserialize_with = "read_curve")]
    pub weight: Property,
}

fn read_curve<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Property, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Curve {
        Property(Property),
        Animation(Animation),
    }
    Ok(match Curve::deserialize(input)? {
        Curve::Property(p) => p,
        Curve::Animation(animation) => Property {
            animation,
            extra: Default::default(),
        },
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stack {
    pub base: Animation,
    pub lanes: Vec<Lane>,
}

impl Stack {
    pub fn apply(&self, mut current: f64, sample: &dyn Fn(&Property) -> f64) -> f64 {
        for lane in &self.lanes {
            if !lane.enabled {
                continue;
            }
            let weight = sample(&lane.weight).clamp(0.0, 100.0) / 100.0;
            if weight == 0.0 {
                continue;
            }
            let v = sample(&lane.value);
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
                lane.value.animation.scale_values(factor);
            }
        }
    }
}

impl Animation {
    pub fn scale_values(&mut self, factor: f64) {
        match self {
            Self::Layered(stack) => stack.scale_values(factor),
            Self::Static(value) => *value *= factor,
            Self::Keyframed(keys) => {
                for key in keys {
                    key.value *= factor;
                    for side in [&mut key.interp_in, &mut key.interp_out] {
                        if let SideInterp::Bezier { speed, .. } | SideInterp::Auto { speed, .. } =
                            side
                        {
                            *speed *= factor;
                        }
                    }
                }
            }
            Self::Expression(_) => {}
        }
    }
}

#[cfg(test)]
impl Property {
    pub(crate) fn with_still_lane(&self) -> Self {
        let lane = Lane {
            id: Uuid::now_v7(),
            name: String::new(),
            enabled: true,
            linked: false,
            blend: Blend::Additive,
            value: Property::fixed(0.0),
            weight: Property::fixed(100.0),
        };
        Property {
            animation: Animation::Layered(Box::new(Stack {
                base: self.animation.clone(),
                lanes: vec![lane],
            })),
            extra: self.extra.clone(),
        }
    }
}

impl Property {
    fn map_clock(
        &mut self,
        keys: &mut impl FnMut(&mut Vec<super::Keyframe>) -> Option<()>,
    ) -> Option<()> {
        self.animation.map_clock(keys)?;
        if let Some(mut kept) = self.keys_under_expression() {
            keys(&mut kept)?;
            self.set_keys_under_expression(&kept);
        }
        Some(())
    }

    pub fn value_at(&self, t: f64) -> f64 {
        self.animation.sample(t, &|expression| {
            crate::expression::evaluate_property_at(expression, None, &self.extra, t)
        })
    }

    pub fn value_at_comp_time(&self, t: f64, comp_time: f64) -> f64 {
        if !self.animation.has_expression() {
            return self.value_at(t);
        }
        let mut at = ExpressionContext::detached();
        at.comp_time = comp_time;
        self.value_at_with_context(t, Arc::new(at))
    }

    pub fn value_at_with_context(&self, t: f64, context: Arc<ExpressionContext>) -> f64 {
        self.value_in(t, &context)
    }

    pub fn value_in(&self, t: f64, context: &Arc<ExpressionContext>) -> f64 {
        let base = self.animation.base().sample(t, &|expression| {
            crate::expression::evaluate_property_at(
                expression,
                Some(context.clone()),
                &self.extra,
                t,
            )
        });
        self.under_lanes(base, &|lane| lane.value_in(t, context))
    }

    pub(crate) fn under_lanes(&self, base: f64, read: &dyn Fn(&Property) -> f64) -> f64 {
        match &self.animation {
            Animation::Layered(stack) => stack.apply(base, read),
            _ => base,
        }
    }

    pub(crate) fn value_apart(&self, t: f64, expression: &dyn Fn(&Property) -> f64) -> f64 {
        if !self.animation.has_expression() {
            return self.value_at(t);
        }
        let Animation::Layered(stack) = &self.animation else {
            return expression(self);
        };
        let base = Property {
            animation: stack.base.clone(),
            extra: self.extra.clone(),
        };
        self.under_lanes(base.value_apart(t, expression), &|lane| {
            lane.value_apart(t, expression)
        })
    }
}

impl Animation {
    pub fn is_keyed(&self) -> bool {
        match self {
            Self::Keyframed(keys) => !keys.is_empty(),
            Self::Layered(s) => {
                s.base.is_keyed()
                    || s.lanes.iter().any(|l| {
                        l.enabled && (l.value.animation.is_keyed() || l.weight.animation.is_keyed())
                    })
            }
            _ => false,
        }
    }

    pub fn has_expression(&self) -> bool {
        match self {
            Self::Expression(_) => true,
            Self::Layered(s) => {
                s.base.has_expression()
                    || s.lanes.iter().any(|l| {
                        l.enabled
                            && (l.value.animation.has_expression()
                                || l.weight.animation.has_expression())
                    })
            }
            _ => false,
        }
    }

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
        if self.has_expression() || factor <= Rational::ZERO {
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
                    l.value.animation.visit_times(visit);
                    l.weight.animation.visit_times(visit);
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
            Self::Layered(s) => s.apply(s.base.sample(time, expression), &|p| p.value_at(time)),
        }
    }
}

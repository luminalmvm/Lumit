use super::{evaluate, remapped, Animation, Keyframe, Property, Rational, SideInterp};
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
            let result = match lane.blend {
                Blend::Additive => current + v * weight,
                Blend::Multiply if weight == 1.0 => current * (v / 100.0),
                Blend::Multiply => current * (1.0 + (v / 100.0 - 1.0) * weight),
                Blend::Override if weight == 1.0 => v,
                Blend::Override => current * (1.0 - weight) + v * weight,
            };
            if result.is_finite() {
                current = result;
            }
        }
        current
    }

    fn cover(&self) -> Option<usize> {
        self.lanes.iter().rposition(|lane| {
            let whole = matches!(lane.weight.animation, Animation::Static(w) if w >= 100.0);
            lane.enabled && lane.blend == Blend::Override && whole
        })
    }

    fn shown(&self, cover: Option<usize>) -> &Animation {
        cover.map_or(&self.base, |i| &self.lanes[i].value.animation)
    }

    fn showing(&self, cover: Option<usize>, curve: Animation) -> Animation {
        let mut next = self.clone();
        match cover {
            Some(i) => next.lanes[i].value.animation = curve,
            None => next.base = curve,
        }
        Animation::Layered(Box::new(next))
    }

    fn above(&self, cover: Option<usize>) -> Property {
        let stack = Stack {
            base: Animation::Static(0.0),
            lanes: self.lanes[cover.map_or(0, |i| i + 1)..].to_vec(),
        };
        Property {
            animation: Animation::Layered(Box::new(stack)),
            extra: Default::default(),
        }
    }

    pub(super) fn remapped(&self, gain: f64, offset: f64) -> Option<Animation> {
        let mut next = self.clone();
        let mut under = offset;
        for lane in next.lanes.iter_mut().rev() {
            match lane.blend {
                Blend::Additive => lane.value.animation.scale_values(gain),
                Blend::Override => {
                    lane.value.animation = remapped(&lane.value.animation, gain, under)?;
                }
                Blend::Multiply if lane.enabled && under != 0.0 => {
                    let still = [&lane.value, &lane.weight].map(|p| match p.animation {
                        Animation::Static(v) => Some(v),
                        _ => None,
                    });
                    let part = match still {
                        [Some(v), Some(w)] => 1.0 + (v / 100.0 - 1.0) * w.clamp(0.0, 100.0) / 100.0,
                        _ => 0.0,
                    };
                    if part.abs() > 1e-6 {
                        under /= part;
                        continue;
                    }
                    let seen = Property {
                        animation: Animation::Layered(Box::new(self.clone())),
                        extra: Default::default(),
                    };
                    if seen.animation.has_expression() {
                        continue;
                    }
                    let (times, _) = key_times(&[&seen]);
                    let moved = if times.is_empty() {
                        Animation::Static(seen.value_at(0.0))
                    } else {
                        Animation::Keyframed(seen.keys_at(&times))
                    };
                    return Some(seen.seen_as(remapped(&moved, gain, offset)?, 0.0));
                }
                Blend::Multiply => {}
            }
        }
        next.base = remapped(&next.base, gain, under)?;
        Some(Animation::Layered(Box::new(next)))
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

#[must_use]
pub fn key_times(rows: &[&Property]) -> (Vec<Rational>, bool) {
    let (mut base, mut live) = (Vec::new(), Vec::new());
    for p in rows {
        (p.animation.base()).visit_times(&mut |time| base.push(time));
        p.animation.visit_live_times(&mut |time| live.push(time));
    }
    let laned = rows.iter().any(|p| p.moved_by_lanes(&live));
    let mut times = if laned { live } else { base };
    times.sort();
    times.dedup();
    (times, laned)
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
    fn map_clock(&mut self, keys: &mut impl FnMut(&mut Vec<Keyframe>) -> Option<()>) -> Option<()> {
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

    #[must_use]
    pub fn moved_by_lanes(&self, times: &[Rational]) -> bool {
        matches!(self.animation, Animation::Layered(_))
            && !self.animation.base().has_expression()
            && times.iter().any(|time| {
                let t = time.to_f64();
                self.value_at(t) != self.animation.base().sample(t, &|_| 0.0)
            })
    }

    fn below_lanes(&self, seen: f64, read: &dyn Fn(&Property) -> f64) -> Option<f64> {
        let offset = self.under_lanes(0.0, read);
        let gain = self.under_lanes(1.0, read) - offset;
        (gain.abs() > 1e-6).then(|| (seen - offset) / gain)
    }

    #[must_use]
    pub fn corrected(
        &self,
        gain: f64,
        to: f64,
        lt: f64,
        context: &Arc<ExpressionContext>,
    ) -> Option<Animation> {
        let Animation::Layered(stack) = &self.animation else {
            return None;
        };
        let cover = stack.cover();
        let read = |p: &Property| p.value_in(lt, context);
        let to = stack.above(cover).below_lanes(to, &read)?;
        let curve = stack.shown(cover);
        let curve = remapped(curve, gain, to - gain * curve.sample(lt, &|_| 0.0))?;
        Some(stack.showing(cover, curve))
    }

    #[must_use]
    pub fn seen_as(&self, seen: Animation, lt: f64) -> Animation {
        let Animation::Layered(stack) = &self.animation else {
            return seen;
        };
        let cover = stack.cover();
        if let Some(curve) = stack.above(cover).base_as(&seen, lt) {
            return stack.showing(cover, curve);
        }
        let mut next = stack.clone();
        next.lanes.retain(|lane| !lane.enabled);
        if next.lanes.is_empty() {
            return seen;
        }
        next.base = seen;
        Animation::Layered(next)
    }

    fn base_as(&self, seen: &Animation, lt: f64) -> Option<Animation> {
        let under = |v: f64, t: f64| self.below_lanes(v, &|p| p.value_at(t));
        match seen {
            Animation::Static(v) => under(*v, lt).map(Animation::Static),
            Animation::Keyframed(keys) => {
                let values: Option<Vec<f64>> = (keys.iter())
                    .map(|k| under(k.value, k.time.to_f64()))
                    .collect();
                values.map(|values| {
                    let side = |side: SideInterp, i: usize, to: Option<usize>| {
                        let change = |to: usize| {
                            let all = keys.get(to)?.value - keys[i].value;
                            (all != 0.0).then(|| (values[to] - values[i]) / all)
                        };
                        match (side, to.and_then(change)) {
                            (SideInterp::Bezier { speed, influence }, Some(part)) => {
                                let speed = speed * part;
                                SideInterp::Bezier { speed, influence }
                            }
                            _ => side,
                        }
                    };
                    let keys = keys.iter().enumerate().map(|(i, k)| Keyframe {
                        value: values[i],
                        interp_in: side(k.interp_in, i, i.checked_sub(1)),
                        interp_out: side(k.interp_out, i, Some(i + 1)),
                        ..*k
                    });
                    Animation::Keyframed(keys.collect())
                })
            }
            _ => None,
        }
    }

    #[must_use]
    pub fn keys_at(&self, times: &[Rational]) -> Vec<Keyframe> {
        let curve = |animation: &Animation| Property {
            animation: animation.clone(),
            extra: Default::default(),
        };
        let mut curves = vec![curve(self.animation.base())];
        if let Animation::Layered(stack) = &self.animation {
            for lane in stack.lanes.iter().filter(|l| l.enabled) {
                curves.push(curve(&lane.value.animation));
                curves.push(curve(&lane.weight.animation));
            }
        }
        curves.retain(|c| c.animation.is_keyed());
        for curve in &mut curves {
            for time in times {
                curve.insert_key_preserving_shape(*time);
            }
        }
        let side = |time: Rational, to: Option<&Rational>, pick: fn(&Keyframe) -> SideInterp| {
            let change = |p: &Property| {
                to.map_or(0.0, |to| {
                    p.value_at(to.to_f64()) - p.value_at(time.to_f64())
                })
            };
            let moving = curves.iter().find(|c| change(c) != 0.0);
            let Some(curve) = moving.or(curves.first()) else {
                return SideInterp::Linear;
            };
            let own = match &curve.animation {
                Animation::Keyframed(keys) => keys.iter().find(|k| k.time == time).map(pick),
                _ => None,
            };
            match own.unwrap_or(SideInterp::Linear) {
                SideInterp::Bezier { speed, influence } if moving.is_some() => SideInterp::Bezier {
                    speed: speed * (change(self) / change(curve)),
                    influence,
                },
                other => other,
            }
        };
        (times.iter().enumerate())
            .map(|(i, &time)| Keyframe {
                time,
                value: self.value_at(time.to_f64()),
                interp_in: side(time, i.checked_sub(1).and_then(|i| times.get(i)), |k| {
                    k.interp_in
                }),
                interp_out: side(time, times.get(i + 1), |k| k.interp_out),
            })
            .collect()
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
    #[must_use]
    pub fn landed(self, to: f64, lt: f64) -> Self {
        let stack = match &self {
            Self::Layered(stack) => (**stack).clone(),
            plain => Stack {
                base: plain.clone(),
                lanes: Vec::new(),
            },
        };
        let (cover, read) = (stack.cover(), |p: &Property| p.value_at(lt));
        let above = stack.above(cover);
        let mut curve = Property {
            animation: stack.shown(cover).clone(),
            extra: Default::default(),
        };
        let settled = self.has_expression()
            || !curve.animation.is_keyed()
            || (above.under_lanes(curve.value_at(lt), &read) - to).abs() < 1e-2;
        let time = Rational::from_f64_on_grid(lt, Rational::FLICK_DEN);
        let (false, Ok(time), Some(value)) = (settled, time, above.below_lanes(to, &read)) else {
            return self;
        };
        curve.insert_key_preserving_shape(time);
        if let Self::Keyframed(keys) = &mut curve.animation {
            for key in keys.iter_mut().filter(|k| k.time == time) {
                key.value = value;
            }
        }
        match self {
            Self::Layered(_) => stack.showing(cover, curve.animation),
            _ => curve.animation,
        }
    }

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
        keys: &mut impl FnMut(&mut Vec<Keyframe>) -> Option<()>,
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

    pub fn visit_live_times(&self, visit: &mut impl FnMut(Rational)) {
        let Self::Layered(s) = self else {
            return self.visit_times(visit);
        };
        s.base.visit_times(visit);
        for l in s.lanes.iter().filter(|l| l.enabled) {
            l.value.animation.visit_times(visit);
            l.weight.animation.visit_times(visit);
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

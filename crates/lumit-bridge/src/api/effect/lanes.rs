use super::*;
use lumit_core::anim::lanes::{Blend, Lane, Stack};

impl BridgeAnimationLane {
    #[frb(ignore)]
    pub(super) fn read(lane: &Lane, offset: Rational) -> Self {
        Self {
            id: lane.id,
            name: lane.name.clone(),
            enabled: lane.enabled,
            linked: lane.linked,
            blend: match lane.blend {
                Blend::Additive => BridgeLaneBlend::Additive,
                Blend::Multiply => BridgeLaneBlend::Multiply,
                Blend::Override => BridgeLaneBlend::Override,
            },
            value: BridgeScalar::read_at(&lane.value, offset),
            weight: BridgeScalar::read_at(&lane.weight, offset),
        }
    }

    #[frb(ignore)]
    fn write(&self, offset: Rational) -> Result<Lane, BridgeError> {
        if [&self.value, &self.weight]
            .iter()
            .any(|s| matches!(s, BridgeScalar::Layered(..)))
        {
            return Err(BridgeError::InvalidKeyframes);
        }
        let curve = |s: &BridgeScalar| -> Result<Property, BridgeError> {
            let mut p = Property {
                animation: s.animation_at(offset)?,
                extra: Default::default(),
            };
            if let BridgeScalar::Expression(_, language, _) = s {
                p.set_expression_language(language.read());
                if let Some(keys) = s.keys_under_at(offset) {
                    p.set_keys_under_expression(&keys);
                }
            }
            Ok(p)
        };
        Ok(Lane {
            id: self.id,
            name: self.name.clone(),
            enabled: self.enabled,
            linked: self.linked,
            blend: match self.blend {
                BridgeLaneBlend::Additive => Blend::Additive,
                BridgeLaneBlend::Multiply => Blend::Multiply,
                BridgeLaneBlend::Override => Blend::Override,
            },
            value: curve(&self.value)?,
            weight: curve(&self.weight)?,
        })
    }
}

impl BridgeScalar {
    #[frb(ignore)]
    pub(crate) fn over(
        &self,
        before: &Animation,
        mut next: Animation,
        offset: Rational,
    ) -> Animation {
        if !matches!(self, Self::Layered(..)) {
            return before.with_base(next);
        }
        self.bind_lanes(before, &mut next, offset);
        next
    }

    #[frb(ignore)]
    fn bind_lanes(&self, before: &Animation, next: &mut Animation, offset: Rational) {
        let (Self::Layered(_, inputs), Animation::Layered(stack)) = (self, next) else {
            return;
        };
        for (input, lane) in inputs.iter().zip(&mut stack.lanes) {
            let old = match before {
                Animation::Layered(was) => was.lanes.iter().find(|l| l.id == lane.id),
                _ => None,
            };
            for (scalar, dest, prior) in [
                (&input.value, &mut lane.value, old.map(|l| &l.value)),
                (&input.weight, &mut lane.weight, old.map(|l| &l.weight)),
            ] {
                if !matches!(scalar, Self::Expression(..)) {
                    continue;
                }
                let mut property = prior.cloned().unwrap_or_else(Property::zero);
                property.set_animation(dest.animation.clone());
                if let Self::Expression(_, language, _) = scalar {
                    property.set_expression_language(language.read());
                    if let Some(keys) = scalar.keys_under_at(offset) {
                        property.set_keys_under_expression(&keys);
                    }
                }
                *dest = property;
            }
        }
    }

    #[frb(ignore)]
    pub(crate) fn base_scalar(&self) -> &Self {
        match self {
            Self::Layered(base, _) => base,
            _ => self,
        }
    }

    #[frb(ignore)]
    pub(super) fn stack_at(
        base: &Self,
        lanes: &[BridgeAnimationLane],
        offset: Rational,
    ) -> Result<Animation, BridgeError> {
        if matches!(base, Self::Layered(..)) {
            return Err(BridgeError::InvalidKeyframes);
        }
        let base = base.animation_at(offset)?;
        if lanes.is_empty() {
            return Ok(base);
        }
        let mut ids = std::collections::BTreeSet::new();
        let lanes = lanes
            .iter()
            .map(|lane| {
                if !ids.insert(lane.id) {
                    return Err(BridgeError::InvalidKeyframes);
                }
                lane.write(offset)
            })
            .collect::<Result<_, _>>()?;
        Ok(Animation::Layered(Box::new(Stack { base, lanes })))
    }
}

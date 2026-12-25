use super::*;
use lumit_core::anim::lanes::{Blend, Lane, Stack};

impl BridgeAnimationLane {
    #[frb(ignore)]
    pub(super) fn read(lane: &Lane, property: &Property, offset: Rational) -> Self {
        Self {
            id: lane.id,
            name: lane.name.clone(),
            enabled: lane.enabled,
            blend: match lane.blend {
                Blend::Additive => BridgeLaneBlend::Additive,
                Blend::Multiply => BridgeLaneBlend::Multiply,
                Blend::Override => BridgeLaneBlend::Override,
            },
            value: BridgeScalar::read_curve(&lane.value, property, offset),
            weight: BridgeScalar::read_curve(&lane.weight, property, offset),
        }
    }

    #[frb(ignore)]
    fn write(&self, offset: Rational) -> Result<Lane, BridgeError> {
        if [&self.value, &self.weight]
            .iter()
            .any(|s| matches!(s, BridgeScalar::Layered(..) | BridgeScalar::Expression(..)))
        {
            return Err(BridgeError::InvalidKeyframes);
        }
        Ok(Lane {
            id: self.id,
            name: self.name.clone(),
            enabled: self.enabled,
            blend: match self.blend {
                BridgeLaneBlend::Additive => Blend::Additive,
                BridgeLaneBlend::Multiply => Blend::Multiply,
                BridgeLaneBlend::Override => Blend::Override,
            },
            value: self.value.animation_at(offset)?,
            weight: self.weight.animation_at(offset)?,
        })
    }
}

impl BridgeScalar {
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

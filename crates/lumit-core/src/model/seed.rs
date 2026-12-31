use super::{EffectInstance, EffectParam, EffectValue};
use crate::anim::{Animation, Property};

impl EffectParam {
    #[must_use]
    pub fn new(id: impl Into<String>, value: EffectValue) -> Self {
        Self {
            id: id.into(),
            value,
            seed_keys: None,
            extra: serde_json::Map::new(),
        }
    }

    #[must_use]
    pub fn keyed_seed(&self) -> Option<&Property> {
        self.seed_keys.as_ref().filter(|keys| keys.is_animated())
    }

    #[must_use]
    pub fn seed_at(&self, lt: f64) -> Option<u32> {
        match &self.value {
            EffectValue::Seed(seed) => Some(
                self.keyed_seed()
                    .map_or(*seed, |keys| Self::whole_seed(keys.value_at(lt))),
            ),
            EffectValue::Float(number) => Some(Self::whole_seed(number.value_at(lt))),
            _ => None,
        }
    }

    #[must_use]
    pub fn whole_seed(number: f64) -> u32 {
        number.round() as u32
    }

    pub(crate) fn hold(&mut self, number: f64) {
        match &mut self.value {
            EffectValue::Float(property) => *property = Property::fixed(number),
            EffectValue::Seed(seed) => {
                *seed = Self::whole_seed(number);
                self.seed_keys = None;
            }
            _ => {}
        }
    }

    pub fn set_seed(&mut self, animation: Animation) -> bool {
        let EffectValue::Seed(seed) = &mut self.value else {
            return false;
        };
        let keys = match animation {
            Animation::Layered(_) => {
                self.seed_keys = Some(Property {
                    animation,
                    extra: Default::default(),
                });
                return true;
            }
            Animation::Static(v) => {
                *seed = Self::whole_seed(v);
                Vec::new()
            }
            Animation::Keyframed(keys) => keys,
            Animation::Expression(_) => return false,
        };
        let keys: Vec<_> = keys
            .into_iter()
            .map(|k| crate::anim::Keyframe {
                value: f64::from(Self::whole_seed(k.value)),
                ..k.to_hold()
            })
            .collect();
        if let Some(first) = keys.first() {
            *seed = Self::whole_seed(first.value);
        }
        self.seed_keys = (!keys.is_empty()).then(|| Property {
            animation: Animation::Keyframed(keys),
            extra: serde_json::Map::new(),
        });
        true
    }
}

impl EffectInstance {
    #[must_use]
    pub fn seed_at(&self, id: &str, lt: f64) -> Option<u32> {
        self.params.iter().find(|p| p.id == id)?.seed_at(lt)
    }
}

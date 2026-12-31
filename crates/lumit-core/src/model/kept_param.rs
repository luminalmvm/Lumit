use std::borrow::Cow;

use serde::{Deserialize, Serialize, Serializer};

use super::{EffectParam, EffectValue};
use crate::anim::Property;

type Extra = serde_json::Map<String, serde_json::Value>;

#[derive(Deserialize)]
pub(super) struct Read {
    id: String,
    value: EffectValue,
    #[serde(default)]
    seed_keys: Option<Property>,
    #[serde(default)]
    gradient_ends: Option<[f64; 2]>,
    #[serde(default)]
    gradient_midpoints: Option<[f64; 2]>,
    #[serde(flatten, default)]
    extra: Extra,
}

impl From<Read> for EffectParam {
    fn from(read: Read) -> Self {
        let mut value = read.value;
        if let EffectValue::Gradient(ramp) = &mut value {
            if let Some(ends) = read.gradient_ends {
                [ramp.start, ramp.end] = ends;
            }
            ramp.midpoints = read.gradient_midpoints.unwrap_or(ramp.midpoints);
        }
        Self {
            id: read.id,
            value,
            seed_keys: read.seed_keys,
            extra: read.extra,
        }
    }
}

#[derive(Serialize)]
struct Written<'a> {
    id: &'a str,
    value: Cow<'a, EffectValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed_keys: Option<&'a Property>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gradient_ends: Option<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gradient_midpoints: Option<[f64; 2]>,
    #[serde(flatten)]
    extra: &'a Extra,
}

impl Serialize for EffectParam {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        let moved = match &self.value {
            EffectValue::Gradient(ramp) if !ramp.ends_rest() => Some(ramp),
            _ => None,
        };
        Written {
            id: &self.id,
            value: moved.map_or(Cow::Borrowed(&self.value), |ramp| {
                Cow::Owned(EffectValue::Gradient(ramp.stops.clone().into()))
            }),
            seed_keys: self.seed_keys.as_ref(),
            gradient_ends: moved
                .map(|ramp| [ramp.start, ramp.end])
                .filter(|ends| *ends != [0.0, 100.0]),
            gradient_midpoints: moved
                .map(|ramp| ramp.midpoints)
                .filter(|middles| *middles != crate::shape::gradient::middles()),
            extra: &self.extra,
        }
        .serialize(to)
    }
}

use super::Clip;
use crate::anim::{Animation, Property};
use crate::time::Rational;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub(super) fn unity() -> Property {
    Property::fixed(0.0)
}

pub(super) fn is_unity(gain: &Property) -> bool {
    gain.extra.is_empty() && matches!(gain.animation, Animation::Static(db) if db == 0.0)
}

pub(super) fn serialize<S: Serializer>(gain: &Property, to: S) -> Result<S::Ok, S::Error> {
    match gain.animation {
        Animation::Static(db) if gain.extra.is_empty() => to.serialize_f64(db),
        _ => gain.serialize(to),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Level(f64),
    Keyed(Property),
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Property, D::Error> {
    Ok(match Stored::deserialize(from)? {
        Stored::Level(db) => Property::fixed(db),
        Stored::Keyed(gain) => gain,
    })
}

#[must_use]
pub fn shifted(gain: &Property, by: Rational) -> Property {
    let mut out = gain.clone();
    if let Animation::Keyframed(keys) = &mut out.animation {
        for key in keys.iter_mut() {
            if let Ok(moved) = key.time.checked_add(by) {
                key.time = moved;
            }
        }
    }
    out
}

#[must_use]
pub fn raised(gain: &Property, db: f64) -> Property {
    let mut out = gain.clone();
    match &mut out.animation {
        Animation::Static(v) => *v += db,
        Animation::Keyframed(keys) => {
            for key in keys.iter_mut() {
                key.value += db;
            }
        }
        Animation::Expression(_) => {}
    }
    out
}

impl Clip {
    #[must_use]
    pub fn gain_keyed(&self) -> bool {
        !matches!(self.gain_db.animation, Animation::Static(_))
    }

    #[must_use]
    pub fn gain_level(&self) -> f64 {
        match &self.gain_db.animation {
            Animation::Static(db) => *db,
            Animation::Keyframed(keys) if !keys.is_empty() => keys
                .iter()
                .map(|k| k.value)
                .fold(f64::NEG_INFINITY, f64::max),
            _ => self.gain_db.value_at(0.0),
        }
    }
}

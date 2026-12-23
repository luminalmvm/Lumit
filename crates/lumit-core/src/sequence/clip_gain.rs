use super::Clip;
use crate::anim::{Animation, Property, SideInterp};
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

#[must_use]
pub fn stretched(gain: &Property, k: Rational) -> Option<Property> {
    let mut out = gain.clone();
    if let Animation::Keyframed(keys) = &mut out.animation {
        *keys = crate::retime::stretch_keys(keys, Rational::ZERO, k)?;
    }
    Some(out)
}

#[must_use]
pub fn joined(a: &Property, b: &Property) -> Property {
    let (Animation::Keyframed(over), Animation::Keyframed(under)) = (&a.animation, &b.animation)
    else {
        return match (&a.animation, &b.animation) {
            (_, Animation::Static(db)) => raised(a, *db),
            (Animation::Static(db), _) => raised(b, *db),
            _ => a.clone(),
        };
    };
    let mut keys: Vec<_> = over.iter().chain(under).copied().collect();
    keys.sort_by_key(|k| k.time);
    keys.dedup_by_key(|k| k.time);
    for key in &mut keys {
        let t = key.time.to_f64();
        key.value = a.value_at(t) + b.value_at(t);
        let eased = |s| !matches!(s, SideInterp::Hold | SideInterp::Linear);
        if eased(key.interp_in) {
            key.interp_in = SideInterp::Linear;
        }
        if eased(key.interp_out) {
            key.interp_out = SideInterp::Linear;
        }
    }
    Property {
        animation: Animation::Keyframed(keys),
        extra: a.extra.clone(),
    }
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

impl Clip {
    pub(super) fn keys_moved(mut self, by: Rational) -> Clip {
        self.gain_db = shifted(&self.gain_db, by);
        crate::preset::shift_keys(&mut self.effects, by);
        if let Some(inputs) = &mut self.inputs {
            crate::preset::shift_keys(std::slice::from_mut(inputs), by);
        }
        let stored = self.grade_versions.iter_mut();
        for version in stored.flat_map(|s| s.versions.iter_mut()) {
            crate::preset::shift_keys(&mut version.effects, by);
        }
        self
    }
}

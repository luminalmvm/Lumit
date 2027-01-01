use serde::Deserialize;

use crate::anim::{Animation, Keyframe, Property, SideInterp, EASY_EASE};
use crate::fx::{
    params::Value, registry::DriverCx, registry::EffectDef, registry::EffectMetadata,
    registry::Signature, schema::EffectSchema, schema::Port, schema::PortType,
};
use crate::model::EffectInstance;
use crate::time::Rational;
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "hit_shape";
const VALUE_PORT: &str = "value";
const KEY: &str = "hit_shape";
const OUTPUTS: &[Port] = &[Port::new(VALUE_PORT, "Value", PortType::Number)];
const FULL: f64 = 100.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Attack,
    Release,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Attack, Side::Release];

    fn id(self) -> &'static str {
        match self {
            Side::Attack => "attack",
            Side::Release => "release",
        }
    }

    fn ends(self) -> (f64, f64) {
        match self {
            Side::Attack => (0.0, FULL),
            Side::Release => (FULL, 0.0),
        }
    }

    fn plain(self) -> Property {
        let (from, to) = self.ends();
        let key = |time, value, interp_in, interp_out| Keyframe {
            time,
            value,
            interp_in,
            interp_out,
        };
        Property {
            animation: Animation::Keyframed(vec![
                key(Rational::ZERO, from, SideInterp::Linear, SideInterp::Linear),
                key(Rational::ONE, to, EASY_EASE, SideInterp::Linear),
            ]),
            extra: serde_json::Map::new(),
        }
    }

    fn fits(self, curve: &Property) -> bool {
        let Animation::Keyframed(keys) = &curve.animation else {
            return false;
        };
        let (from, to) = self.ends();
        matches!(keys.as_slice(), [a, b]
            if a.time == Rational::ZERO && b.time == Rational::ONE
                && a.value == from && b.value == to)
    }
}

#[must_use]
pub fn curve(node: &EffectInstance, side: Side) -> Property {
    let held = node.extra.get(KEY).and_then(|kept| kept.get(side.id()));
    held.and_then(|told| Property::deserialize(told).ok())
        .filter(|curve| side.fits(curve))
        .unwrap_or_else(|| side.plain())
}

pub fn bend(node: &mut EffectInstance, side: Side, to: &Property) -> bool {
    if !side.fits(to) {
        return false;
    }
    let Ok(told) = serde_json::to_value(to) else {
        return false;
    };
    let kept = node
        .extra
        .entry(KEY.to_owned())
        .or_insert_with(|| serde_json::json!({}));
    let Some(kept) = kept.as_object_mut() else {
        return false;
    };
    kept.insert(side.id().to_owned(), told);
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "hit_shape",
    label = "Hit shape",
    version = 1,
    category = Drivers,
    cost = Trivial,
    roi = Exact,
    matte = false,
)]
pub struct HitShape {
    #[slider(label = "Time since last", min = 0.0, max = 2.0, default = 0.0, unit = Seconds)]
    pub since: f32,

    #[slider(label = "Count", min = 0.0, max = 10.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub count: f32,

    #[slider(label = "Amount", min = -100.0, max = 100.0, default = 1.0, unit = Raw)]
    pub amount: f32,

    #[slider(label = "Attack", min = 0.0, max = 2.0, default = 0.05, hard_min = 0.0, unit = Seconds)]
    pub attack: f32,

    #[slider(label = "Release", min = 0.0, max = 2.0, default = 0.4, hard_min = 0.0, unit = Seconds)]
    pub release: f32,
}

impl HitShape {
    fn at(&self, node: &EffectInstance) -> f64 {
        let [since, attack, release] = [self.since, self.attack, self.release].map(f64::from);
        if self.count < 1.0 || since.is_nan() || since < 0.0 {
            return 0.0;
        }
        let (side, along) = if since < attack {
            (Side::Attack, since / attack)
        } else if since - attack < release {
            (Side::Release, (since - attack) / release)
        } else {
            return 0.0;
        };
        curve(node, side).value_at(along) / FULL * f64::from(self.amount)
    }
}

pub struct HitShapeDef;

impl EffectDef for HitShapeDef {
    fn schema(&self) -> &'static EffectSchema {
        &<HitShape as EffectMetadata>::SCHEMA
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn signature(&self) -> Signature {
        Signature::Data {
            inputs: &[],
            outputs: OUTPUTS,
        }
    }

    fn eval_driver(&self, cx: &DriverCx<'_>, push: &mut dyn FnMut(&'static str, Value)) {
        let value = HitShape::read(cx.params).at(cx.inst);
        if value.is_finite() {
            push(VALUE_PORT, Value::Float(value as f32));
        }
    }
}

use super::{EffectInstance, EffectParam, EffectValue};
use crate::anim::Property;

impl EffectInstance {
    pub fn param(&self, id: &str) -> Option<&EffectValue> {
        self.params.iter().find(|p| p.id == id).map(|p| &p.value)
    }
}

macro_rules! visit {
    ($param:ident, $f:ident $(, $access:tt)?) => {{
        use EffectValue as V;
        if let Some(seed) = & $($access)? $param.seed_keys {
            $f(seed);
        }
        match & $($access)? $param.value {
            V::Float(p) => $f(p),
            V::Point(x, y) => {
                $f(x);
                $f(y);
            }
            V::Colour(channels) => {
                for channel in channels {
                    $f(channel);
                }
            }
            V::File(file) => $f(& $($access)? file.index),
            V::Gradient(stops) => {
                for stop in stops {
                    $f(& $($access)? stop.position);
                    for channel in & $($access)? stop.colour {
                        $f(channel);
                    }
                    $f(& $($access)? stop.opacity);
                }
            }
            V::Bool(_) | V::Choice(_) | V::Seed(_) | V::Layer(_) | V::Clip(_)
            | V::MaskPath(_) | V::Curve(_) | V::Shape(_) | V::Text(_) => {}
        }
    }};
}

impl EffectParam {
    pub fn for_each_property(&self, mut f: impl FnMut(&Property)) {
        visit!(self, f);
    }
    pub fn for_each_property_mut(&mut self, mut f: impl FnMut(&mut Property)) {
        visit!(self, f, mut);
    }
}

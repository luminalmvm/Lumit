use super::{EffectInstance, EffectParam, EffectValue, Layer, LayerKind};
use crate::anim::Property;
use crate::sequence::ClipData;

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
            V::Gradient(ramp) => {
                for stop in & $($access)? ramp.stops {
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

macro_rules! stored_effects {
    ($name:ident, $iter:ident $(, $m:tt)?) => {
        impl ClipData {
            pub fn $name(&$($m)? self) -> impl Iterator<Item = &$($m)? EffectInstance> {
                self.effects.$iter()
                    .chain(self.graph.$iter().flat_map(|g| &$($m)? g.nodes))
                    .chain(&$($m)? self.transition)
                    .chain(self.edges.$iter().flatten().map(|e| &$($m)? **e))
                    .chain(&$($m)? self.inputs)
                    .chain(self.grade_versions.$iter().flat_map(|g| &$($m)? g.versions)
                        .flat_map(|v| &$($m)? v.effects))
            }
        }

        impl Layer {
            pub fn $name(&$($m)? self) -> impl Iterator<Item = &$($m)? EffectInstance> {
                let model = match &$($m)? self.kind {
                    LayerKind::Model { settings, .. } => Some(&$($m)? **settings),
                    _ => None,
                };
                self.effects.$iter()
                    .chain(&$($m)? self.styles)
                    .chain(&$($m)? self.graph.nodes)
                    .chain(&$($m)? self.graph_inputs)
                    .chain(self.grade_versions.$iter().flat_map(|g| &$($m)? g.versions)
                        .flat_map(|v| &$($m)? v.effects))
                    .chain(self.transform.material.geometry.$iter().flatten())
                    .chain(model.into_iter().flat_map(|settings| {
                        settings.materials.$iter().flatten()
                            .chain(&$($m)? settings.playback)
                            .chain(&$($m)? settings.parts)
                    }))
            }
        }
    };
}

stored_effects!(stored_effects, iter);
stored_effects!(stored_effects_mut, iter_mut, mut);

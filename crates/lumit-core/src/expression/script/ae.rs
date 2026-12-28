//! What After Effects adds to the language: the composition, its layers,
//! their effects and properties, and the helpers every expression reaches
//! for (`wiggle`, `linear`, `seedRandom`, `loopOut`).
//!
//! Each of them is looked up by name when the expression asks, against the
//! document the evaluation was handed. Nothing here is built ahead of time, so
//! an expression that reads one slider pays for one slider.

use std::rc::Rc;

use uuid::Uuid;

use super::ae_parts::{find_param, transform_name, Parts, Tr};
use super::interp::{fail, operations::parse_int, to_number, Interp, Res, Value};
mod methods;
use super::linked::LastRun;
use super::names::{CONVERSIONS, FUNCTIONS, PROPERTY_METHODS, VALUES};
use super::parse::Binary;
use super::Slot;
use crate::anim::{Animation, Property};
use crate::expression::budget;
use crate::expression::point_row::point_of;

use crate::expression::ExpressionContext;
use crate::fx::names::name_of as effect_name;
use crate::fx::noise;
use crate::group::retime::GroupClocks;
use crate::model::{Composition, EffectInstance, EffectValue, Layer, ProjectItem};
use crate::time::layer_time;

pub(super) fn knows(name: &str) -> bool {
    VALUES.contains(&name) || FUNCTIONS.contains(&name)
}

pub(super) enum PropRef {
    Own,
    Transform {
        comp: Uuid,
        layer: Uuid,
        which: Tr,
    },
    /// An effect's row. `partner` is the other half of a point that Lumit
    /// keeps as two rows, so `effect("Transform")("Position")` reads as the
    /// pair After Effects has there.
    Param {
        comp: Uuid,
        layer: Uuid,
        effect: Uuid,
        param: usize,
        partner: Option<usize>,
    },
}

#[derive(Clone)]
pub(super) enum Host {
    Global,
    Math,
    Comp(Uuid),
    Layer(Uuid, Uuid),
    Transform(Uuid, Uuid),
    Effect(Uuid, Uuid, Uuid),
    Prop(Rc<PropRef>),
}

pub(super) struct Ae<'a> {
    pub context: &'a ExpressionContext,
    pub slot: Slot,
    pub vars: &'a [(&'a str, f64)],
    /// The time the expression is reading at. `posterizeTime` moves it.
    pub time: f64,
    seed: u64,
    timeless: bool,
    draws: u64,
    point: std::cell::OnceCell<Option<Point<'a>>>,
    last: LastRun,
}

struct Point<'a> {
    layer: &'a Layer,
    rows: Vec<&'a Property>,
}

/// One round of SplitMix64: a number in, an unrelated number out, the same on
/// every machine.
fn mix(z: u64) -> u64 {
    let z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn fold(id: Uuid) -> u64 {
    let id = id.as_u128();
    (id as u64) ^ ((id >> 64) as u64)
}

impl<'a> Ae<'a> {
    pub(super) fn new(
        context: &'a ExpressionContext,
        slot: Slot,
        vars: &'a [(&'a str, f64)],
    ) -> Self {
        let mut ae = Ae {
            context,
            slot,
            vars,
            time: context.comp_time,
            seed: 0,
            timeless: false,
            draws: 0,
            point: std::cell::OnceCell::new(),
            last: LastRun::default(),
        };
        ae.seed = ae.own_seed();
        ae
    }

    /// The seed this property starts from: its layer and the number it was
    /// given when the expression was put on it. Two properties with the same
    /// text then wander differently, as they do in After Effects.
    fn own_seed(&self) -> u64 {
        mix(self.context.layer.map_or(0, fold) ^ u64::from(self.slot.seed))
    }

    /// The next random number in `0..1`.
    ///
    /// Nothing here reads a clock or keeps state between evaluations, so the
    /// same property at the same time draws the same numbers in the preview,
    /// in the export, and on the frame cache's key.
    pub(super) fn random(&mut self) -> f64 {
        let moment = if self.timeless {
            0
        } else {
            (self.time * 1e5).round() as i64 as u64
        };
        let r = mix(mix(self.seed ^ mix(moment)).wrapping_add(self.draws));
        self.draws += 1;
        (r >> 11) as f64 / (1u64 << 53) as f64
    }

    fn comp(&self, id: Uuid) -> Option<&'a Composition> {
        self.context.document.comp(id)
    }

    fn layer(&self, comp: Uuid, layer: Uuid) -> Option<&'a Layer> {
        self.comp(comp)?.layers.iter().find(|l| l.id == layer)
    }

    fn effect(&self, comp: Uuid, layer: Uuid, effect: Uuid) -> Option<&'a EffectInstance> {
        crate::model_material::instance(self.layer(comp, layer)?, effect)
    }

    fn point(&self) -> Option<&Point<'a>> {
        self.point
            .get_or_init(|| {
                let kept = super::own_keys();
                let keys = kept.as_deref().map(|kept| kept.keys.as_slice());
                let (layer, rows) = point_of(self.context, &self.slot, keys)?;
                Some(Point { layer, rows })
            })
            .as_ref()
    }

    fn is_half(&self, property: &Property) -> bool {
        let same = |row: &&Property| std::ptr::eq(*row, property);
        self.point()
            .is_some_and(|point| point.rows.iter().any(same))
    }

    fn wears(&self, property: &Property) -> bool {
        let seed = self.slot.seed;
        let seeded = |p: &Property| super::Slot::read(&p.extra).seed == seed;
        let lanes = match &property.animation {
            Animation::Layered(stack) => stack.lanes.as_slice(),
            _ => &[],
        };
        let on_lane = lanes.iter().any(|l| seeded(&l.value) || seeded(&l.weight));
        seed != 0 && (seeded(property) || on_lane)
    }

    fn same_text(&self, property: &Property) -> bool {
        super::FOR_ITS_HALF.get()
            || self.point().is_none_or(|point| {
                let own = point.rows.get(usize::from(self.slot.axis));
                own.is_none_or(|own| own.animation.base() == property.animation.base())
            })
    }

    fn sample(
        &self,
        last: &LastRun,
        comp: Uuid,
        layer: &Layer,
        property: &Property,
        t: f64,
    ) -> f64 {
        let local = layer_time(t, layer.start_offset.0);
        if !property.animation.has_expression() {
            return property.value_at(local);
        }
        // The property this expression is written on, or the other
        // half of its own point, reads as it was before the expression:
        // that is what `[position[0], 540]` on a position means in
        // After Effects. Running it again here instead would run it
        // twice for each of those two, a level deeper each time. A
        // property is told from the rest of its layer's by its seed,
        // which the two halves of a point share.
        let here = self.context.layer == Some(layer.id);
        let own =
            here && (self.wears(property) || self.is_half(property)) && self.same_text(property);
        if let Some(own) = own.then(|| property.underneath(local)).flatten() {
            return own;
        }
        // Only a property that is itself an expression needs a context
        // of its own, a level deeper so two that read each other stop.
        let context = ExpressionContext {
            comp: Some(comp),
            layer: Some(layer.id),
            comp_time: t,
            ..self.context.increase_depth()
        };
        let lanes = matches!(property.animation, Animation::Layered(_))
            .then(|| std::sync::Arc::new(context.clone()));
        let value = match property.animation.base() {
            Animation::Expression(text) => {
                let was = super::FOR_ITS_HALF.replace(here && self.is_half(property));
                let value = last.value(property, text, context, local);
                super::FOR_ITS_HALF.set(was);
                value
            }
            base => base.sample(local, &|_| 0.0),
        };
        lanes.map_or(value, |context| {
            property.under_lanes(value, &|lane| lane.value_in(local, &context))
        })
    }

    fn parts(&self, prop: &PropRef) -> Option<(Uuid, &'a Layer, Parts<'a>)> {
        match prop {
            PropRef::Own => None,
            PropRef::Transform { comp, layer, which } => {
                let found = self.layer(*comp, *layer)?;
                let tr = &found.transform;
                let three_d = found.is_3d();
                let three = |x, y, z| Parts {
                    props: [Some(x), Some(y), Some(z), None],
                    tail: [None; 3],
                    colour: None,
                };
                let parts = match which {
                    Tr::Position if three_d => {
                        three(&tr.position_x, &tr.position_y, &tr.position_z)
                    }
                    Tr::Position => Parts::two(&tr.position_x, &tr.position_y),
                    Tr::Anchor if three_d => three(&tr.anchor_x, &tr.anchor_y, &tr.anchor_z),
                    Tr::Anchor => Parts::two(&tr.anchor_x, &tr.anchor_y),
                    Tr::Scale if three_d => three(&tr.scale_x, &tr.scale_y, &tr.scale_z),
                    Tr::Scale => Parts::two(&tr.scale_x, &tr.scale_y),
                    Tr::Rotation => Parts::one(&tr.rotation),
                    Tr::RotationX => Parts::one(&tr.rotation_x),
                    Tr::RotationY => Parts::one(&tr.rotation_y),
                    Tr::Opacity => Parts::one(&tr.opacity),
                    Tr::Orientation => {
                        let [x, y, z] = &tr.orientation;
                        three(x, y, z)
                    }
                    Tr::Row(row) => Parts::one(found.prop(*row)?),
                    Tr::PointOfInterest => {
                        use crate::model::TransformProp as P;
                        three(
                            found.prop(P::PoiX)?,
                            found.prop(P::PoiY)?,
                            found.prop(P::PoiZ)?,
                        )
                    }
                    Tr::Colour | Tr::HazeColour => {
                        let crate::model::LayerKind::Light { light } = &found.kind else {
                            return None;
                        };
                        Parts::colour(if *which == Tr::Colour {
                            &light.colour
                        } else {
                            &light.haze.colour
                        })
                    }
                };
                Some((*comp, found, parts))
            }
            PropRef::Param {
                comp,
                layer,
                effect,
                param,
                partner,
            } => {
                let found = self.layer(*comp, *layer)?;
                let inst = crate::model_material::instance(found, *effect)?;
                let float = |i: usize| match inst.params.get(i).map(|p| &p.value) {
                    Some(EffectValue::Float(p)) => Some(p),
                    _ => None,
                };
                let row = inst.params.get(*param)?;
                let parts = match &row.value {
                    EffectValue::Float(p) => match partner.and_then(float) {
                        Some(other) => Parts::two(p, other),
                        None => Parts::one(p),
                    },
                    EffectValue::Point(x, y) => Parts::two(x, y),
                    EffectValue::Colour(c) => Parts::colour(c),
                    EffectValue::Bool(on) => Parts::fixed(f64::from(u8::from(*on))),
                    // A menu counts from one in After Effects, and an
                    // expression that reads one compares against that.
                    EffectValue::Choice(n) => Parts::fixed(f64::from(*n) + 1.0),
                    EffectValue::Seed(n) => row
                        .keyed_seed()
                        .map_or(Parts::fixed(f64::from(*n)), Parts::one),
                    _ => return None,
                };
                Some((*comp, found, parts))
            }
        }
    }

    pub(super) fn on_clock(&self, comp: Uuid, layer: Uuid, t: f64) -> f64 {
        self.comp(comp).map_or(t, |comp| {
            GroupClocks::new(comp).comp_time_from(self.context.layer, layer, t)
        })
    }

    fn own_time(&self, prop: &PropRef, t: f64) -> f64 {
        self.parts(prop)
            .map_or(t, |(comp, layer, _)| self.on_clock(comp, layer.id, t))
    }

    fn read(&self, prop: &PropRef, t: f64) -> Res<Vec<f64>> {
        self.read_on_clock(prop, self.own_time(prop, t))
    }

    fn read_on_clock(&self, prop: &PropRef, t: f64) -> Res<Vec<f64>> {
        if matches!(prop, PropRef::Own) {
            // Keys under the expression say what the property is at `t`.
            let kept = super::own_keys().and_then(|kept| kept.at(t));
            let slot = kept.map_or(self.slot, |v| self.slot.with_own(v));
            let mut own = slot.values().to_vec();
            if own.is_empty() {
                return fail("this property's own value is not known here");
            }
            if let Some(point) = self.point().filter(|p| p.rows.len() == own.len()) {
                let local = layer_time(t, point.layer.start_offset.0);
                for (axis, (own, row)) in own.iter_mut().zip(&point.rows).enumerate() {
                    if axis != usize::from(self.slot.axis) {
                        *own = row.underneath(local).unwrap_or(*own);
                    }
                }
            }
            return Ok(own);
        }
        let Some((comp, layer, parts)) = self.parts(prop) else {
            return fail("a property that is no longer there");
        };
        // Orientation turns from key to key as one, not number by number.
        if matches!(
            prop,
            PropRef::Transform {
                which: Tr::Orientation,
                ..
            }
        ) {
            let local = layer_time(t, layer.start_offset.0);
            let read = |p: &Property| self.sample(&self.last, comp, layer, p, t);
            let (x, y, z) = layer.transform.orientation_at(local, &read);
            return Ok(vec![x, y, z]);
        }
        let mut values: Vec<_> = parts
            .props
            .iter()
            .flatten()
            .map(|p| self.sample(&self.last, comp, layer, p, t))
            .chain(parts.tail.iter().flatten().copied())
            .collect();
        if let Some(channels) = parts.colour {
            let mode = if channels.len() == 3 {
                self.context.document.colour_mixing
            } else {
                crate::oklab::RGB
            };
            let local = layer_time(t, layer.start_offset.0);
            let read = |p: &Property| self.sample(&self.last, comp, layer, p, t);
            crate::oklab::mix_keys(channels, &mut values, local, mode, &read);
        }
        Ok(values)
    }

    /// When a property's keyframes fall, in comp time.
    fn keys(&self, prop: &PropRef) -> Vec<f64> {
        // The property this expression is written on: the keys kept under it.
        if matches!(prop, PropRef::Own) {
            return super::own_keys().map_or_else(Vec::new, |own| {
                own.keys
                    .iter()
                    .map(|k| k.time.to_f64() + own.offset)
                    .collect()
            });
        }
        let Some((_, layer, parts)) = self.parts(prop) else {
            return Vec::new();
        };
        let offset = layer.start_offset.0.to_f64();
        parts
            .props
            .iter()
            .flatten()
            .filter_map(|p| match p.animation.base() {
                Animation::Keyframed(keys) => Some(keys.clone()),
                _ => p.keys_under_expression(),
            })
            .max_by_key(Vec::len)
            .map(|keys| keys.iter().map(|k| k.time.to_f64() + offset).collect())
            .unwrap_or_default()
    }

    fn salt(&self, prop: &PropRef) -> u64 {
        match prop {
            PropRef::Own => 0,
            PropRef::Transform { layer, which, .. } => mix(fold(*layer) ^ (which.key() + 1)),
            PropRef::Param { effect, param, .. } => mix(fold(*effect) ^ (*param as u64 + 101)),
        }
    }
}

/// The transform property After Effects calls `name`, where `layer` has it.
fn smooth(u: f64) -> f64 {
    u * u * (3.0 - 2.0 * u)
}

/// Flat at the start, straight by the end.
fn ease_in(u: f64) -> f64 {
    1.5 * u * u - 0.5 * u * u * u
}

fn ease_out(u: f64) -> f64 {
    1.0 - ease_in(1.0 - u)
}

/// A wander through `-1..1` that passes a new random height at every whole
/// `x`. Worked in `f64` so an hour into a comp is as smooth as the first
/// second.
fn wander(seed: u32, channel: u32, x: f64) -> f64 {
    let cell = x.floor();
    let i = cell as i64 as i32;
    let a = f64::from(noise::hash01(seed, channel, i, 0, 0));
    let b = f64::from(noise::hash01(seed, channel, i.wrapping_add(1), 0, 0));
    (a + (b - a) * smooth(x - cell)) * 2.0 - 1.0
}

fn hue_to_rgb(p: f64, q: f64, t: f64) -> f64 {
    let t = t.rem_euclid(1.0);
    if t < 1.0 / 6.0 {
        p + (q - p) * 6.0 * t
    } else if t < 0.5 {
        q
    } else if t < 2.0 / 3.0 {
        p + (q - p) * (2.0 / 3.0 - t) * 6.0
    } else {
        p
    }
}

impl<'a> Interp<'a> {
    fn host_prop(prop: PropRef) -> Value {
        Value::Host(Host::Prop(Rc::new(prop)))
    }

    fn this_layer(&self) -> Res<(Uuid, Uuid)> {
        match self.ae.context.comp.zip(self.ae.context.layer) {
            Some(ids) => Ok(ids),
            None => fail("there is no layer here"),
        }
    }

    pub(super) fn global(&mut self, name: &str) -> Res<Option<Value>> {
        if let Some((_, value)) = self.ae.vars.iter().find(|(n, _)| *n == name) {
            return Ok(Some(Value::Num(*value)));
        }
        if FUNCTIONS.contains(&name) {
            return Ok(Some(Value::Bound(Rc::new((
                Value::Host(Host::Global),
                Rc::from(name),
            )))));
        }
        if !VALUES.contains(&name) {
            return Ok(None);
        }
        Ok(Some(match name {
            "time" => Value::Num(self.ae.time),
            "value" => self.prop_value(&PropRef::Own)?,
            "thisComp" => match self.ae.context.comp {
                Some(comp) => Value::Host(Host::Comp(comp)),
                None => return fail("there is no composition here"),
            },
            "thisLayer" => {
                let (comp, layer) = self.this_layer()?;
                Value::Host(Host::Layer(comp, layer))
            }
            "thisProperty" => Self::host_prop(PropRef::Own),
            "Math" => Value::Host(Host::Math),
            "undefined" => Value::Undefined,
            "NaN" => Value::Num(f64::NAN),
            "Infinity" => Value::Num(f64::INFINITY),
            "colorDepth" => Value::Num(32.0),
            "numKeys" | "velocity" | "speed" => {
                let own = Host::Prop(Rc::new(PropRef::Own));
                return self.host_member(&own, name);
            }
            _ => {
                let (comp, layer) = self.this_layer()?;
                return self.host_member(&Host::Layer(comp, layer), name);
            }
        }))
    }

    /// `host.name`, or `None` when the name is one of its functions.
    pub(super) fn host_member(&mut self, host: &Host, name: &str) -> Res<Option<Value>> {
        let ae = &self.ae;
        Ok(Some(match host {
            Host::Global => return Ok(None),
            Host::Math => Value::Num(match name {
                "PI" => std::f64::consts::PI,
                "E" => std::f64::consts::E,
                "LN2" => std::f64::consts::LN_2,
                "LN10" => std::f64::consts::LN_10,
                "LOG2E" => std::f64::consts::LOG2_E,
                "LOG10E" => std::f64::consts::LOG10_E,
                "SQRT2" => std::f64::consts::SQRT_2,
                "SQRT1_2" => std::f64::consts::FRAC_1_SQRT_2,
                _ => return Ok(None),
            }),
            Host::Comp(id) => {
                let Some(comp) = ae.comp(*id) else {
                    return fail("a composition that is no longer there");
                };
                match name {
                    "width" => Value::Num(f64::from(comp.width)),
                    "height" => Value::Num(f64::from(comp.height)),
                    "duration" => Value::Num(comp.duration.0.to_f64()),
                    "frameDuration" => Value::Num(1.0 / comp.frame_rate.fps()),
                    "name" => Value::Str(Rc::from(comp.name.as_str())),
                    "numLayers" => Value::Num(comp.layers.len() as f64),
                    "pixelAspect" => Value::Num(1.0),
                    "displayStartTime" => Value::Num(0.0),
                    "activeCamera" => match comp.active_camera(ae.time) {
                        Some(camera) => Value::Host(Host::Layer(*id, camera.id)),
                        None => return fail("this composition has no camera"),
                    },
                    _ => return Ok(None),
                }
            }
            Host::Layer(comp_id, layer_id) => {
                let (Some(comp), Some(layer)) = (ae.comp(*comp_id), ae.layer(*comp_id, *layer_id))
                else {
                    return fail("a layer that is no longer there");
                };
                let transform = |which| {
                    Self::host_prop(PropRef::Transform {
                        comp: *comp_id,
                        layer: *layer_id,
                        which,
                    })
                };
                match name {
                    "name" => Value::Str(Rc::from(layer.name.as_str())),
                    // After Effects counts layers from one, top first.
                    "index" => Value::Num(
                        comp.layers
                            .iter()
                            .position(|l| l.id == layer.id)
                            .map_or(0.0, |i| i as f64 + 1.0),
                    ),
                    "inPoint" => Value::Num(layer.in_point.0.to_f64()),
                    "outPoint" => Value::Num(layer.out_point.0.to_f64()),
                    "startTime" => Value::Num(layer.start_offset.0.to_f64()),
                    "width" | "height" => {
                        let doc = &ae.context.document;
                        budget::external();
                        let (w, h) = crate::fx::drivers::measure::source_frame(doc, comp, layer);
                        Value::Num(f64::from(if name == "width" { w } else { h }))
                    }
                    "hasParent" => Value::Bool(comp.parent_of(layer).is_some()),
                    "parent" => match comp.parent_of(layer) {
                        Some(parent) => Value::Host(Host::Layer(*comp_id, parent.id)),
                        None => Value::Null,
                    },
                    "enabled" => Value::Bool(layer.switches.visible),
                    "active" => {
                        let t = ae.on_clock(*comp_id, *layer_id, ae.time);
                        Value::Bool(
                            layer.switches.visible
                                && t >= layer.in_point.0.to_f64()
                                && t < layer.out_point.0.to_f64(),
                        )
                    }
                    // A camera's options are its own rows here, so the group
                    // After Effects keeps them in is the transform, which
                    // also lets `cameraOption.position` through.
                    "transform" | "cameraOption" | "lightOption" => {
                        Value::Host(Host::Transform(*comp_id, *layer_id))
                    }
                    _ => match transform_name(layer, name) {
                        Some(which) => transform(which),
                        None => return Ok(None),
                    },
                }
            }
            Host::Transform(comp, layer) => {
                let Some(which) = ae
                    .layer(*comp, *layer)
                    .and_then(|found| transform_name(found, name))
                else {
                    return Ok(None);
                };
                Self::host_prop(PropRef::Transform {
                    comp: *comp,
                    layer: *layer,
                    which,
                })
            }
            Host::Effect(comp, layer, effect) => {
                let Some(inst) = ae.effect(*comp, *layer, *effect) else {
                    return fail("an effect that is no longer there");
                };
                match name {
                    "name" => Value::Str(Rc::from(effect_name(inst).as_ref())),
                    "active" | "enabled" => Value::Bool(inst.enabled),
                    _ => return Ok(None),
                }
            }
            Host::Prop(prop) => match name {
                "value" => self.prop_value(prop)?,
                "numKeys" => Value::Num(ae.keys(prop).len() as f64),
                "velocity" | "speed" => {
                    let time = ae.time;
                    self.velocity(prop, time, name == "speed")?
                }
                _ if PROPERTY_METHODS.contains(&name) => return Ok(None),
                _ => {
                    let value = self.prop_value(prop)?;
                    if matches!(value, Value::Array(_)) && name == "length" {
                        Value::Num(self.vector(&value)?.len() as f64)
                    } else {
                        return Ok(None);
                    }
                }
            },
        }))
    }

    pub(super) fn prop_value(&mut self, prop: &PropRef) -> Res<Value> {
        let time = self.ae.time;
        self.prop_value_at(prop, time)
    }

    fn prop_value_at(&mut self, prop: &PropRef, t: f64) -> Res<Value> {
        let numbers = self.ae.read(prop, t)?;
        self.value_of(&numbers, false)
    }

    fn velocity(&mut self, prop: &PropRef, t: f64, speed: bool) -> Res<Value> {
        const STEP: f64 = 0.001;
        let before = self.ae.read(prop, t - STEP)?;
        let after = self.ae.read(prop, t + STEP)?;
        let rates: Vec<f64> = before
            .iter()
            .zip(&after)
            .map(|(a, b)| (b - a) / (2.0 * STEP))
            .collect();
        if speed {
            return Ok(Value::Num(rates.iter().map(|r| r * r).sum::<f64>().sqrt()));
        }
        self.value_of(&rates, false)
    }

    /// Calling one of the host's own things as a function: `effect("Shake")`
    /// answers an effect, and calling *that* with a row's name is how After
    /// Effects reads the row.
    pub(super) fn call_host(&mut self, host: Host, args: Vec<Value>) -> Res<Value> {
        match host {
            Host::Effect(..) => self.host_method(host, "param", args),
            Host::Layer(..) | Host::Comp(_) | Host::Transform(..) => {
                fail("reading a group by its internal name is not available yet")
            }
            _ => fail("this is not a function"),
        }
    }

    pub(super) fn host_method(&mut self, host: Host, name: &str, args: Vec<Value>) -> Res<Value> {
        let first = match args.first() {
            Some(first) => self.plain(first.clone())?,
            None => Value::Undefined,
        };
        match &host {
            Host::Global => self.global_function(name, &args),
            Host::Math => self.math(name, &args),
            Host::Comp(id) => {
                let Some(comp) = self.ae.comp(*id) else {
                    return fail("a composition that is no longer there");
                };
                if name != "layer" {
                    return fail(format!("a composition has no '{name}'"));
                }
                let found = match &first {
                    Value::Num(n) if *n >= 1.0 => comp.layers.get(*n as usize - 1),
                    other => {
                        let wanted = self.text(other);
                        comp.layers.iter().find(|l| l.name == wanted)
                    }
                };
                match found {
                    Some(layer) => Ok(Value::Host(Host::Layer(*id, layer.id))),
                    None => fail(format!("no layer called '{}'", self.text(&first))),
                }
            }
            Host::Layer(comp, layer) => {
                if name == "sourceRectAtTime" {
                    return self.source_rect(*comp, *layer, &args);
                }
                if CONVERSIONS.contains(&name) {
                    return self.convert(*comp, *layer, name, &args);
                }
                // Older projects call an Essential Property a master property.
                if matches!(name, "essentialProperty" | "masterProperty") {
                    let wanted = self.text(&first);
                    return self.essential_property(*comp, *layer, &wanted);
                }
                if name != "effect" {
                    return fail(format!("'{name}' is not available on a layer yet"));
                }
                let Some(found) = self.ae.layer(*comp, *layer) else {
                    return fail("a layer that is no longer there");
                };
                let effect = match &first {
                    Value::Num(n) if *n >= 1.0 => found.effects.get(*n as usize - 1),
                    other => {
                        let wanted = self.text(other);
                        let mut all = crate::model_material::and_effects(found);
                        all.find(|e| effect_name(e).as_ref() == wanted).or_else(|| {
                            crate::model_material::and_effects(found).find(|e| {
                                effect_name(e).eq_ignore_ascii_case(&wanted)
                                    || e.effect.match_name == wanted
                            })
                        })
                    }
                };
                match effect {
                    Some(effect) => Ok(Value::Host(Host::Effect(*comp, *layer, effect.id))),
                    None => fail(format!("no effect called '{}'", self.text(&first))),
                }
            }
            Host::Effect(comp, layer, effect) => {
                if name != "param" {
                    return fail(format!("an effect has no '{name}'"));
                }
                let Some(inst) = self.ae.effect(*comp, *layer, *effect) else {
                    return fail("an effect that is no longer there");
                };
                let found = match &first {
                    Value::Num(n) if *n >= 1.0 && (*n as usize) <= inst.params.len() => {
                        Some((*n as usize - 1, None))
                    }
                    other => find_param(inst, &self.text(other)),
                };
                match found {
                    Some((param, partner)) => Ok(Self::host_prop(PropRef::Param {
                        comp: *comp,
                        layer: *layer,
                        effect: *effect,
                        param,
                        partner,
                    })),
                    None => fail(format!(
                        "'{}' has no row called '{}'",
                        effect_name(inst),
                        self.text(&first)
                    )),
                }
            }
            Host::Transform(..) => fail(format!("a transform has no '{name}'")),
            Host::Prop(prop) => {
                let prop = prop.clone();
                self.prop_method(&prop, name, &args)
            }
        }
    }
}

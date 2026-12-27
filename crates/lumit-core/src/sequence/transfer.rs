use super::Clip;
use crate::anim::{remapped, Animation, Property};
use crate::group::LayerGroup;
use crate::model::{Composition, EffectInstance, Layer, LayerKind, TransformProp};
use crate::time::{CompTime, Rational};

mod artwork;
pub mod placement;

#[derive(Clone, Copy)]
pub struct Clock {
    origin: Rational,
    target: Rational,
    scale: Rational,
}

impl Clock {
    pub fn translation(origin: Rational, target: Rational) -> Self {
        Self {
            origin,
            target,
            scale: Rational::ONE,
        }
    }

    pub fn of(clip: &Clip) -> Option<Self> {
        let speed = clip.constant_speed()?;
        let start = clip.source_in;
        let span = clip.source_out.checked_sub(start).ok()?;
        let scale = span.checked_div(clip.place_duration).ok()?;
        if clip.place_duration <= Rational::ZERO
            || scale <= Rational::ZERO
            || !speed.is_finite()
            || (speed - scale.to_f64()).abs() > 1e-8
        {
            return None;
        }
        let tick = Rational::new(1, Rational::FLICK_DEN).ok()?;
        let agrees = |a: Rational, b: Rational| {
            a.max(b)
                .checked_sub(a.min(b))
                .is_ok_and(|delta| delta <= tick)
        };
        if !agrees(clip.source_at(clip.place_start)?, start)
            || !agrees(clip.source_at(clip.place_end())?, clip.source_out)
        {
            return None;
        }
        Some(Self {
            origin: clip.place_start,
            target: start,
            scale,
        })
    }

    pub fn inverse(self) -> Option<Self> {
        Some(Self {
            origin: self.target,
            target: self.origin,
            scale: Rational::ONE.checked_div(self.scale).ok()?,
        })
    }

    pub fn same_mapping(self, other: Self) -> bool {
        self.scale == other.scale && self.map(other.origin) == Some(other.target)
    }

    fn duration(self, value: Rational) -> Option<Rational> {
        value.checked_mul(self.scale).ok()
    }

    pub fn map(self, value: Rational) -> Option<Rational> {
        self.target
            .checked_add(self.duration(value.checked_sub(self.origin).ok()?)?)
            .ok()
    }

    fn property(self, property: &mut Property) -> Option<()> {
        if self.scale == Rational::ONE {
            return crate::preset::shift_property(property, self.target);
        }
        if matches!(property.animation.base(), Animation::Expression(_)) {
            return None;
        }
        property.animation.map_clock(&mut |keys| {
            *keys = crate::retime::stretch_keys(keys, Rational::ZERO, self.scale)?;
            Some(())
        })?;
        Some(())
    }

    fn effect(self, effect: &mut EffectInstance) -> Option<()> {
        let mut result = Some(());
        for param in &mut effect.params {
            param.for_each_property_mut(|p| result = result.and_then(|_| self.property(p)));
            result?;
        }
        Some(())
    }

    fn clip(self, clip: &mut Clip) -> Option<()> {
        let start = self.duration(clip.place_start)?;
        let end = self.duration(clip.place_end())?;
        let mut next = clip.stretched(start, end)?;
        next.fade_in.seconds = self.duration(clip.fade_in.seconds)?;
        next.fade_out.seconds = self.duration(clip.fade_out.seconds)?;
        for effect in next.stored_effects_mut() {
            self.effect(effect)?;
        }
        *clip = next;
        Some(())
    }

    pub fn layer(self, mut layer: Layer) -> Option<Layer> {
        if self.scale != Rational::ONE
            && matches!(
                layer.kind,
                LayerKind::Precomp { .. } | LayerKind::Footage { .. }
            )
            && layer.retime.is_none()
        {
            let from = layer.in_point.delta(layer.start_offset).ok()?.0;
            let to = layer.out_point.delta(layer.start_offset).ok()?.0;
            layer.retime = Some(Layer::identity_retime(from, to));
        }
        layer.in_point = CompTime(self.map(layer.in_point.0)?);
        layer.out_point = CompTime(self.map(layer.out_point.0)?);
        layer.start_offset = CompTime(self.map(layer.start_offset.0)?);
        if self.scale == Rational::ONE {
            return Some(layer);
        }
        let local = Self {
            origin: Rational::ZERO,
            target: Rational::ZERO,
            scale: self.scale,
        };
        match &mut layer.kind {
            LayerKind::Sequence { clips } => {
                for clip in clips {
                    local.clip(clip)?;
                }
            }
            LayerKind::Text { document } => local.text(document)?,
            LayerKind::Shape { contents } => local.shapes(contents)?,
            LayerKind::Null
            | LayerKind::Solid { .. }
            | LayerKind::Precomp { .. }
            | LayerKind::Footage { .. } => {}
            _ => return None,
        }
        local.attributes(&mut layer)?;
        Some(layer)
    }

    pub fn group(self, mut group: LayerGroup) -> Option<LayerGroup> {
        let by = self.map(Rational::ZERO)?;
        let still = Self::translation(Rational::ZERO, Rational::ZERO);
        let scaled = Self {
            scale: self.scale,
            ..still
        };
        for clock in [
            scaled,
            Self {
                target: by,
                ..still
            },
        ] {
            for effect in &mut group.effects {
                clock.effect(effect)?;
            }
            if let Some(retime) = &mut group.retime {
                clock.property(retime)?;
            }
        }
        if let Some(retime) = &mut group.retime {
            retime.animation = remapped(&retime.animation, self.scale.to_f64(), by.to_f64())?;
        }
        Some(group)
    }

    pub fn composition(self, comp: &mut Composition) -> Option<()> {
        for layer in &mut comp.layers {
            *layer = self.layer(layer.clone())?;
        }
        for group in &mut comp.groups {
            *group = self.group(group.clone())?;
        }
        if let Some(keys) = &mut comp.master_keys {
            let mut level = Property {
                animation: keys.clone(),
                ..Property::zero()
            };
            Self::translation(Rational::ZERO, self.map(Rational::ZERO)?).property(&mut level)?;
            *keys = level.animation;
        }
        if let Some(grid) = &mut comp.beat_grid {
            grid.phase = self.map(grid.phase)?;
        }
        Some(())
    }

    pub(crate) fn keep_attribute_times(layer: &mut Layer, previous: CompTime) -> Option<()> {
        let shift = previous.0.checked_sub(layer.start_offset.0).ok()?;
        if shift.is_zero() {
            return Some(());
        }
        Self {
            origin: Rational::ZERO,
            target: shift,
            scale: Rational::ONE,
        }
        .attributes(layer)
    }

    fn attributes(self, layer: &mut Layer) -> Option<()> {
        for marker in &mut layer.markers {
            marker.time = CompTime(self.map(marker.time.0)?);
            if let Some(d) = &mut marker.duration {
                *d = self.duration(*d)?;
            }
        }
        if let Some(retime) = &mut layer.retime {
            self.property(retime)?;
        }
        if let Some(block) = &mut layer.puppet {
            block.reference_time = self.map(block.reference_time)?;
        }
        visit_attributes(self, layer)
    }
}

pub(super) fn channels() -> impl Iterator<Item = TransformProp> {
    crate::preset_parts::ROWS.into_iter().chain([
        TransformProp::Ambient,
        TransformProp::Diffuse,
        TransformProp::Specular,
        TransformProp::Shininess,
        TransformProp::Metal,
        TransformProp::LightTransmission,
        TransformProp::Reflection,
    ])
}

pub(super) fn visit_attributes(
    visitor: impl crate::shape::animation::Visitor,
    layer: &mut Layer,
) -> Option<()> {
    for prop in channels() {
        visitor.property(layer.transform.get_mut(prop)?)?;
    }

    visitor.property(&mut layer.volume_db)?;
    visitor.property(&mut layer.pan)?;
    for send in &mut layer.audio_routes.sends {
        visitor.property(&mut send.level_db)?;
    }
    for effect in layer.stored_effects_mut() {
        for param in &mut effect.params {
            let mut result = Some(());
            param.for_each_property_mut(|p| result = result.and_then(|_| visitor.property(p)));
            result?;
        }
    }
    for mask in &mut layer.masks {
        visitor.path_keys(&mut mask.path, &mut mask.path_keys)?;
        visitor.property(&mut mask.opacity)?;
        visitor.property(&mut mask.feather)?;
        visitor.property(&mut mask.expansion)?;
        for vertex in &mut mask.vertex_feather {
            visitor.property(vertex)?;
        }
    }
    for stroke in &mut layer.paint {
        visitor.property(&mut stroke.start)?;
        visitor.property(&mut stroke.end)?;
    }
    if let Some(block) = &mut layer.puppet {
        for pin in &mut block.pins {
            for p in [
                &mut pin.x,
                &mut pin.y,
                &mut pin.rotation,
                &mut pin.scale,
                &mut pin.amount,
            ] {
                visitor.property(p)?;
            }
        }
    }
    Some(())
}

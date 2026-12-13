use super::Clip;
use crate::anim::{Animation, Property};
use crate::model::{EffectInstance, Layer, LayerKind};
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
        let agrees = |a: Rational, b: Rational| {
            (a.to_f64() - b.to_f64()).abs() <= 1.0 / Rational::FLICK_DEN as f64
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
        match &mut property.animation {
            Animation::Keyframed(keys) => {
                *keys = crate::retime::stretch_keys(keys, Rational::ZERO, self.scale)?;
            }
            Animation::Expression(_) => return None,
            Animation::Static(_) => {}
        }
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
        for effect in next.instances_mut() {
            self.effect(effect)?;
        }
        if let Some(transition) = &mut next.transition {
            self.effect(transition)?;
        }
        self.grades(&mut next.grade_versions)?;
        *clip = next;
        Some(())
    }

    fn grades(self, grades: &mut Option<crate::grade::versions::GradeVersions>) -> Option<()> {
        for version in grades.iter_mut().flat_map(|g| &mut g.versions) {
            for effect in &mut version.effects {
                self.effect(effect)?;
            }
        }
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
        for marker in &mut layer.markers {
            marker.time = CompTime(self.map(marker.time.0)?);
            if let Some(d) = &mut marker.duration {
                *d = self.duration(*d)?;
            }
        }
        if self.scale == Rational::ONE {
            return Some(layer);
        }
        match &mut layer.kind {
            LayerKind::Sequence { clips } => {
                for clip in clips {
                    self.clip(clip)?;
                }
            }
            LayerKind::Text { document } => self.text(document)?,
            LayerKind::Shape { contents } => self.shapes(contents)?,
            LayerKind::Null
            | LayerKind::Solid { .. }
            | LayerKind::Precomp { .. }
            | LayerKind::Footage { .. } => {}
            _ => return None,
        }
        if let Some(retime) = &mut layer.retime {
            self.property(retime)?;
        }
        for prop in crate::preset_parts::ROWS {
            self.property(layer.transform.get_mut(prop)?)?;
        }
        self.property(&mut layer.volume_db)?;
        self.property(&mut layer.pan)?;
        for send in &mut layer.audio_routes.sends {
            self.property(&mut send.level_db)?;
        }
        for effect in layer
            .effects
            .iter_mut()
            .chain(&mut layer.styles)
            .chain(&mut layer.graph.nodes)
            .chain(&mut layer.graph_inputs)
        {
            self.effect(effect)?;
        }
        self.grades(&mut layer.grade_versions)?;
        for mask in &mut layer.masks {
            self.paths(&mut mask.path_keys)?;
            self.property(&mut mask.opacity)?;
            self.property(&mut mask.feather)?;
            self.property(&mut mask.expansion)?;
            for vertex in &mut mask.vertex_feather {
                self.property(vertex)?;
            }
        }
        for stroke in &mut layer.paint {
            self.property(&mut stroke.start)?;
            self.property(&mut stroke.end)?;
        }
        if let Some(block) = &mut layer.puppet {
            block.reference_time = self.duration(block.reference_time)?;
            for pin in &mut block.pins {
                for p in [
                    &mut pin.x,
                    &mut pin.y,
                    &mut pin.rotation,
                    &mut pin.scale,
                    &mut pin.amount,
                ] {
                    self.property(p)?;
                }
            }
        }
        Some(layer)
    }
}

use super::{
    effect_stack::{is_intrinsic, PLACEMENT},
    Clip, ClipData,
};
use crate::model::{AxisMode, EffectInstance, EffectValue, TransformGroup, TransformProp};
use crate::time::Rational;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Sizing {
    Fit,
    Fill,
    #[default]
    Original,
    Stretch,
}

pub type Size = (f64, f64);
impl Sizing {
    pub fn factors(self, source: Size, canvas: Size) -> Size {
        let (x, y) = (canvas.0 / source.0, canvas.1 / source.1);
        if !x.is_finite() || !y.is_finite() || x <= 0. || y <= 0. {
            return (1., 1.);
        }
        match self {
            Self::Fit => (x.min(y), x.min(y)),
            Self::Fill => (x.max(y), x.max(y)),
            Self::Original => (1., 1.),
            Self::Stretch => (x, y),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PicturePlacement {
    pub transform: TransformGroup,
    pub sizing: Sizing,
    pub source: Size,
    pub canvas: Size,
}
impl PicturePlacement {
    pub fn new(source: Size, canvas: Size, sizing: Sizing) -> Self {
        Self {
            transform: crate::edits::centred_transform(
                source.0,
                source.1,
                canvas.0 as u32,
                canvas.1 as u32,
            ),
            source,
            canvas,
            sizing,
        }
    }
    pub fn factors(&self) -> Size {
        self.sizing.factors(self.source, self.canvas)
    }
    pub fn resize(&mut self, source: Size, canvas: Size) {
        for (prop, old, new) in [
            (&mut self.transform.anchor_x, self.source.0, source.0),
            (&mut self.transform.anchor_y, self.source.1, source.1),
            (&mut self.transform.position_x, self.canvas.0, canvas.0),
            (&mut self.transform.position_y, self.canvas.1, canvas.1),
        ] {
            if old > 0. && new > 0. && old != new {
                prop.animation.scale_values(new / old);
            }
        }
        self.source = source;
        self.canvas = canvas;
    }
    fn channels(&self, id: uuid::Uuid) -> Option<EffectInstance> {
        static TEMPLATE: std::sync::OnceLock<Option<EffectInstance>> = std::sync::OnceLock::new();
        let mut fx = TEMPLATE
            .get_or_init(|| crate::fx::builtins::instantiate("transform"))
            .clone()?;
        fx.id = id;
        fx.extra.insert(PLACEMENT.to_owned(), true.into());
        write_group(&mut fx, &self.transform)?;
        Some(fx)
    }
}
const AXES: &str = "clip_transform_axes";
const FIELDS: [(TransformProp, &str); 8] = {
    use TransformProp as P;
    [
        (P::AnchorX, "anchor_x"),
        (P::AnchorY, "anchor_y"),
        (P::PositionX, "position_x"),
        (P::PositionY, "position_y"),
        (P::ScaleX, "scale_x"),
        (P::ScaleY, "scale_y"),
        (P::Rotation, "rotation"),
        (P::Opacity, "opacity"),
    ]
};

pub fn read_group(effect: &EffectInstance) -> TransformGroup {
    let mut group = TransformGroup::default();
    for (prop, name) in FIELDS {
        let value = effect
            .params
            .iter()
            .find(|p| p.id == name)
            .map(|p| &p.value);
        if let (Some(dest), Some(EffectValue::Float(value))) = (group.get_mut(prop), value) {
            dest.clone_from(value);
        }
    }
    group.axis_modes = effect
        .extra
        .get(AXES)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();
    if group.axis_modes.scale != AxisMode::Separated {
        group.axis_modes.scale = if effect.pair_linked("scale") {
            AxisMode::Linked
        } else {
            AxisMode::Combined
        };
    }
    group
}

pub fn write_group(effect: &mut EffectInstance, group: &TransformGroup) -> Option<()> {
    for (prop, name) in FIELDS {
        let value = effect
            .params
            .iter_mut()
            .find(|p| p.id == name)
            .map(|p| &mut p.value);
        let (Some(source), Some(EffectValue::Float(dest))) = (group.get(prop), value) else {
            return None;
        };
        dest.clone_from(source);
    }
    effect.set_pair_linked("scale", group.axis_modes.scale == AxisMode::Linked);
    if group.axis_modes.is_default() {
        effect.extra.remove(AXES);
    } else {
        effect.extra.insert(
            AXES.to_owned(),
            serde_json::to_value(group.axis_modes).ok()?,
        );
    }
    Some(())
}

impl ClipData {
    pub(super) fn migrate_placement(&mut self) {
        if let Some(index) = self.effects.iter().position(is_intrinsic) {
            let old = self.effects.remove(index);
            if self.placement.is_none() {
                self.placement = Some(Box::new(PicturePlacement {
                    transform: read_group(&old),
                    sizing: Sizing::Original,
                    source: (0., 0.),
                    canvas: (0., 0.),
                }));
            }
        }
    }
    pub fn sizing_factors(&self) -> Size {
        self.placement
            .as_deref()
            .map_or((1., 1.), PicturePlacement::factors)
    }
    pub fn control_stack(&self) -> Cow<'_, [EffectInstance]> {
        self.stack(true)
    }
    pub fn render_stack(&self, enabled: bool) -> Cow<'_, [EffectInstance]> {
        self.stack(enabled && self.fx)
    }
    fn stack(&self, enabled: bool) -> Cow<'_, [EffectInstance]> {
        let effects = if enabled {
            self.effects.as_slice()
        } else {
            self.effects
                .first()
                .filter(|fx| super::effect_stack::is_transform_crop(fx))
                .map_or(&[][..], std::slice::from_ref)
        };
        let Some(fx) = self.placement.as_ref().and_then(|p| p.channels(self.id)) else {
            return Cow::Borrowed(effects);
        };
        let mut stack = Vec::with_capacity(1 + effects.len());
        stack.push(fx);
        stack.extend_from_slice(effects);
        Cow::Owned(stack)
    }
    pub(crate) fn sized_stack(&self) -> Vec<EffectInstance> {
        let mut stack = self.control_stack().into_owned();
        let place = stack.first_mut().filter(|fx| is_intrinsic(fx));
        if let (Some(p), Some(fx)) = (&self.placement, place) {
            let (mut sized, (x, y)) = (p.transform.clone(), p.factors());
            sized.scale_x.animation.scale_values(x);
            sized.scale_y.animation.scale_values(y);
            write_group(fx, &sized);
        }
        stack
    }
    pub fn set_control_stack(&mut self, mut list: Vec<EffectInstance>) {
        if let Some(index) = list.iter().position(is_intrinsic) {
            let transform = read_group(&list.remove(index));
            if let Some(p) = &mut self.placement {
                p.transform = transform;
            } else {
                self.placement = Some(Box::new(PicturePlacement {
                    transform,
                    sizing: Sizing::Original,
                    source: (0., 0.),
                    canvas: (0., 0.),
                }));
            }
        }
        self.effects = list;
    }
    pub(super) fn shift_geometry(&mut self, delta: Rational) {
        if let Some(p) = &mut self.placement {
            for (field, _) in FIELDS {
                if let Some(prop) = p.transform.get_mut(field) {
                    crate::preset::shift_property(prop, delta);
                }
            }
        }
        for mask in &mut self.masks {
            shift_mask(mask, delta);
        }
        for stroke in &mut self.paint {
            shift_stroke(stroke, delta);
        }
        if let Some(block) = &mut self.puppet {
            if let Ok(time) = block.reference_time.checked_add(delta) {
                block.reference_time = time;
            }
            for pin in &mut block.pins {
                for p in [
                    &mut pin.x,
                    &mut pin.y,
                    &mut pin.rotation,
                    &mut pin.scale,
                    &mut pin.amount,
                ] {
                    crate::preset::shift_property(p, delta);
                }
            }
        }
    }
}
pub(super) fn shift_stroke(stroke: &mut crate::paint::PaintStroke, delta: Rational) -> Option<()> {
    crate::preset::shift_property(&mut stroke.start, delta)?;
    crate::preset::shift_property(&mut stroke.end, delta)
}

pub(crate) fn shift_mask(mask: &mut crate::mask::Mask, delta: Rational) -> Option<()> {
    for key in &mut mask.path_keys {
        key.time = key.time.checked_add(delta).ok()?;
    }
    for p in [&mut mask.opacity, &mut mask.feather, &mut mask.expansion]
        .into_iter()
        .chain(&mut mask.vertex_feather)
    {
        crate::preset::shift_property(p, delta)?;
    }
    Some(())
}
impl<'de> Deserialize<'de> for Clip {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let mut data = ClipData::deserialize(d)?;
        data.migrate_placement();
        Ok(data.into())
    }
}

impl ClipData {
    pub fn resize_picture(&mut self, source: Size, canvas: Size) {
        let Some(p) = &mut self.placement else { return };
        let old = p.source;
        p.resize(source, canvas);
        if old == source || old.0 <= 0. || old.1 <= 0. {
            return;
        }
        crate::fx::spatial::retarget(&mut self.effects, old, source);
        map_masks(
            &mut self.masks,
            (source.0 / old.0, source.1 / old.1),
            (0., 0.),
        );
    }
}

pub fn map_masks(masks: &mut [crate::mask::Mask], gain: Size, shift: Size) {
    for mask in masks {
        for path in
            std::iter::once(&mut mask.path).chain(mask.path_keys.iter_mut().map(|k| &mut k.path))
        {
            for v in &mut path.vertices {
                for point in [&mut v.pos, &mut v.tan_in, &mut v.tan_out] {
                    point.0 *= gain.0;
                    point.1 *= gain.1;
                }
                v.pos.0 += shift.0;
                v.pos.1 += shift.1;
            }
        }
    }
}

pub(crate) fn resize_source(
    doc: &mut crate::model::Document,
    source: super::ClipSource,
    old: Size,
    next: Size,
) {
    use crate::model::{LayerKind, ProjectItem};
    if old == next {
        return;
    }
    for item in &mut doc.items {
        let ProjectItem::Composition(host) = item else {
            continue;
        };
        let uses = |layer: &crate::model::Layer| {
            !layer.audio_only
                && matches!(&layer.kind,LayerKind::Sequence{clips} if clips.iter().any(|clip|clip.source==source))
        };
        if !host.layers.iter().any(uses) {
            continue;
        }
        let canvas = (f64::from(host.width), f64::from(host.height));
        for layer in std::sync::Arc::make_mut(host)
            .layers
            .iter_mut()
            .filter(|l| uses(l))
        {
            if let LayerKind::Sequence { clips } = &mut layer.kind {
                for clip in clips.iter_mut().filter(|clip| clip.source == source) {
                    if let Some(p) = &mut clip.placement {
                        if p.source.0 <= 0. {
                            p.source = old;
                            p.canvas = canvas;
                        }
                        clip.resize_picture(next, canvas);
                    } else if old == canvas {
                        clip.placement = Some(Box::new(PicturePlacement::new(
                            old,
                            canvas,
                            Sizing::Original,
                        )));
                        clip.resize_picture(next, canvas);
                    }
                }
            }
        }
    }
}

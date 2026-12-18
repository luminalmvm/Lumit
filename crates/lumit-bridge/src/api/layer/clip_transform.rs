use super::*;
use lumit_core::sequence::ClipSource;

pub(crate) fn is_intrinsic(effect: &EffectInstance) -> bool {
    lumit_core::sequence::effect_stack::is_intrinsic(effect)
}

use lumit_core::anim::Property;
use lumit_core::model::{AxisMode, Document, EffectValue, TransformGroup};
use lumit_core::sequence::Clip;

const AXES: &str = "clip_transform_axes";
const FIELDS: [(BridgeTransformProp, &str); 8] = {
    use BridgeTransformProp as P;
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

#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgePlacementTransform {
    pub width: f64,
    pub height: f64,
    pub centre: (f64, f64),
    pub fit: f64,
    pub transform: BridgeTransform,
    pub modes: BridgeAxisModes,
    pub bindings: Vec<(BridgeTransformProp, String)>,
}

fn read_group(effect: &EffectInstance) -> TransformGroup {
    let mut group = TransformGroup::default();
    for (prop, name) in FIELDS {
        let value = effect
            .params
            .iter()
            .find(|p| p.id == name)
            .map(|p| &p.value);
        if let (Some(dest), Some(EffectValue::Float(value))) = (group.get_mut(prop.core()), value) {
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

fn write_group(effect: &mut EffectInstance, group: &TransformGroup) -> Result<(), BridgeError> {
    for (prop, name) in FIELDS {
        let value = effect
            .params
            .iter_mut()
            .find(|p| p.id == name)
            .map(|p| &mut p.value);
        let (Some(source), Some(EffectValue::Float(dest))) = (group.get(prop.core()), value) else {
            return Err(BridgeError::InvalidEffect);
        };
        dest.clone_from(source);
    }
    effect.set_pair_linked("scale", group.axis_modes.scale == AxisMode::Linked);
    if group.axis_modes.is_default() {
        effect.extra.remove(AXES);
    } else {
        effect.extra.insert(
            AXES.to_owned(),
            serde_json::to_value(group.axis_modes).map_err(|_| BridgeError::WriteFailed)?,
        );
    }
    Ok(())
}

fn fit_scale(size: (f64, f64), canvas: (f64, f64)) -> f64 {
    (canvas.0 / size.0).min(canvas.1 / size.1) * 100.0
}

pub(crate) fn picture_fit(
    clip: Uuid,
    source: (f64, f64),
    canvas: (f64, f64),
    row_anchor: (f64, f64),
) -> Option<EffectInstance> {
    let centre = (source.0 * 0.5, source.1 * 0.5);
    let scale = fit_scale(source, canvas);
    if (scale - 100.0).abs() < f64::EPSILON && centre == row_anchor {
        return None;
    }
    let mut effect = new_intrinsic(clip, source.0, source.1)?;
    for (id, value) in [
        ("anchor_x", centre.0),
        ("anchor_y", centre.1),
        ("position_x", row_anchor.0),
        ("position_y", row_anchor.1),
        ("scale_x", scale),
        ("scale_y", scale),
    ] {
        if let Some(param) = effect.params.iter_mut().find(|param| param.id == id) {
            param.value = EffectValue::Float(Property::fixed(value));
        }
    }
    Some(effect)
}

pub(super) fn placement(
    doc: &Document,
    comp: &lumit_core::model::Composition,
    layer: &Layer,
    clip: &Clip,
    source: &Source<'_>,
    controls: bool,
) -> Option<BridgePlacementTransform> {
    if layer.audio_only || clip.source == ClipSource::Adjustment {
        return None;
    }
    let intrinsic = clip.effects.iter().find(|fx| is_intrinsic(fx));
    if !controls && intrinsic.is_none() && !matches!(clip.source, ClipSource::Solid(_)) {
        return None;
    }
    let size = |w: u32, h: u32| (f64::from(w), f64::from(h));
    let (width, height) = match clip.source {
        ClipSource::Solid(id) => doc.solid(id).map(|d| size(d.width, d.height))?,
        ClipSource::Comp(id) => {
            let nested = doc.comp(id)?;
            size(nested.width, nested.height)
        }
        _ => {
            let (_, w, h) = source.span_and_size(comp);
            (w, h)
        }
    };
    let group = intrinsic.map_or_else(
        || lumit_core::edits::centred_transform(width, height, width as u32, height as u32),
        read_group,
    );
    let offset = layer.start_offset.0.checked_add(clip.place_start).ok()?;
    let t = clip.place_start.to_f64();
    let (centre, fit) = if matches!(clip.source, ClipSource::Solid(_)) {
        ((width * 0.5, height * 0.5), 100.0)
    } else {
        (
            (
                layer.transform.anchor_x.value_at(t),
                layer.transform.anchor_y.value_at(t),
            ),
            fit_scale((width, height), size(comp.width, comp.height)),
        )
    };
    Some(BridgePlacementTransform {
        width,
        height,
        centre,
        fit,
        transform: BridgeTransform::read_at(&group, offset),
        modes: BridgeAxisModes::of(group.axis_modes),
        bindings: FIELDS
            .iter()
            .map(|(p, key)| (*p, (*key).to_owned()))
            .collect(),
    })
}

pub(crate) fn new_intrinsic(clip: Uuid, width: f64, height: f64) -> Option<EffectInstance> {
    let mut effect = lumit_core::fx::builtins::instantiate_for_raster("transform", width, height)?;
    effect.id = clip;
    effect.extra.insert(
        lumit_core::sequence::effect_stack::PLACEMENT.to_owned(),
        true.into(),
    );
    Some(effect)
}

fn for_edit(
    stack: &mut Vec<EffectInstance>,
    initial: impl FnOnce() -> Result<Option<EffectInstance>, BridgeError>,
) -> Result<&mut EffectInstance, BridgeError> {
    let at = if let Some(i) = stack.iter().position(is_intrinsic) {
        i
    } else {
        let effect = initial()?.ok_or(BridgeError::InvalidEffect)?;
        stack.insert(0, effect);
        0
    };
    stack.get_mut(at).ok_or(BridgeError::InvalidEffect)
}

impl LayerReference {
    #[frb(ignore)]
    pub(crate) fn clip_picture_size(&self, clip: Uuid) -> Result<(f64, f64), BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidComp)?;
        let own = (f64::from(comp.width), f64::from(comp.height));
        Ok(match self.clip_in(&doc, clip)?.source {
            ClipSource::Footage(item) => match doc.item(item) {
                Some(lumit_core::model::ProjectItem::Footage(f)) => {
                    let project =
                        crate::api::project::ProjectReference::new(self.project_id).state()?;
                    let file = project
                        .read()
                        .map_err(|_| BridgeError::ReadFailed)?
                        .path
                        .clone();
                    let (_, w, h) = Source::footage(file.as_deref(), f).span_and_size(comp);
                    (w, h)
                }
                _ => own,
            },
            ClipSource::Comp(id) => doc
                .comp(id)
                .map_or(own, |c| (f64::from(c.width), f64::from(c.height))),
            ClipSource::Solid(id) => doc
                .solid(id)
                .map_or(own, |s| (f64::from(s.width), f64::from(s.height))),
            ClipSource::Adjustment => own,
        })
    }

    #[frb(ignore)]
    pub(super) fn default_clip_transform(
        &self,
        clip: Uuid,
    ) -> Result<Option<EffectInstance>, BridgeError> {
        let layer = self.item()?;
        let source = self.clip_in(self.document()?.as_ref(), clip)?.source;
        if layer.audio_only || source == ClipSource::Adjustment {
            return Ok(None);
        }
        let (width, height) = self.clip_picture_size(clip)?;
        Ok(new_intrinsic(clip, width, height))
    }

    #[frb(ignore)]
    fn placed_picture<'a>(
        &self,
        doc: &'a Document,
        id: Uuid,
    ) -> Result<(std::borrow::Cow<'a, Clip>, Rational), BridgeError> {
        let row = doc
            .comp(self.comp_id)
            .and_then(|comp| comp.layers.iter().find(|item| item.id == self.layer_id))
            .ok_or(BridgeError::InvalidLayer)?;
        let clip = self.clip_in(doc, id)?;
        if row.audio_only || clip.source == ClipSource::Adjustment {
            return Err(BridgeError::InvalidItem);
        }
        let offset = row
            .start_offset
            .0
            .checked_add(clip.place_start)
            .map_err(|_| BridgeError::InvalidTime)?;
        Ok((clip, offset))
    }

    #[frb(ignore)]
    pub(super) fn edit_placement_transform(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut TransformGroup, Rational) -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let (_, offset) = self.placed_picture(&doc, id)?;
        let op = self.stack_op(&doc, InstanceHome::Clip(id), |stack| {
            let fx = for_edit(stack, || self.default_clip_transform(id))?;
            let mut group = read_group(fx);
            edit(&mut group, offset)?;
            write_group(fx, &group)
        })?;
        if let Some((change, _)) = op {
            self.commit_stack(&doc, change)?;
        }
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn placement_preview(
        &self,
        id: Uuid,
        value: &BridgeTransform,
    ) -> Result<Vec<BridgeEffectInstance>, BridgeError> {
        let doc = self.document()?;
        let (clip, offset) = self.placed_picture(&doc, id)?;
        let mut stack = clip.effects.clone();
        let effect = for_edit(&mut stack, || self.default_clip_transform(id))?;
        let mut group = read_group(effect);
        value.write_at(&mut group, offset)?;
        write_group(effect, &group)?;
        Ok(stack
            .into_iter()
            .map(|fx| BridgeEffectInstance::new(fx, offset))
            .collect())
    }

    #[frb(ignore)]
    pub(super) fn write_placement_values(
        &self,
        id: Uuid,
        props: Vec<BridgeTransformProp>,
        values: Vec<BridgeScalar>,
    ) -> Result<(), BridgeError> {
        self.edit_placement_transform(id, |group, offset| {
            for (prop, value) in props.into_iter().zip(values) {
                if !FIELDS.iter().any(|(channel, _)| *channel == prop) {
                    return Err(BridgeError::MismatchedTransforms);
                }
                let dest = group
                    .get_mut(prop.core())
                    .ok_or(BridgeError::MismatchedTransforms)?;
                value.put(dest, value.animation_at(offset)?, offset);
            }
            Ok(())
        })
    }

    #[frb(ignore)]
    pub(super) fn write_placement_axes(
        &self,
        id: Uuid,
        pair: BridgeTransformPair,
        mode: BridgeAxisMode,
    ) -> Result<(), BridgeError> {
        self.edit_placement_transform(id, |group, _| {
            let pair = pair.core();
            if mode != BridgeAxisMode::Separated
                && group.axis_modes.get(pair) == AxisMode::Separated
            {
                for (prop, animation) in group.unified_axes(pair) {
                    if let Some(axis) = group.get_mut(prop) {
                        axis.animation = animation;
                    }
                }
            }
            group.axis_modes.set(pair, mode.core());
            Ok(())
        })
    }

    #[frb(sync)]
    pub fn set_transforms(
        &self,
        props: Vec<BridgeTransformProp>,
        values: Vec<BridgeScalar>,
        clip: Option<Uuid>,
    ) -> Result<(), BridgeError> {
        if props.len() != values.len() {
            return Err(BridgeError::MismatchedTransforms);
        }
        if props.is_empty() {
            return Ok(());
        }
        if let Some(id) = clip {
            return self.write_placement_values(id, props, values);
        }
        let layer = self.item()?;

        let mut ops = Vec::with_capacity(props.len());
        for (prop, value) in props.into_iter().zip(values) {
            ops.extend(self.transform_ops(&layer, prop, &value)?);
        }

        let op = if ops.len() == 1 {
            ops.into_iter().next().ok_or(BridgeError::InvalidLayer)?
        } else {
            lumit_core::ops::Op::Batch { ops }
        };
        self.commit(op)
    }

    #[frb(sync)]
    pub fn set_axis_mode(
        &self,
        pair: BridgeTransformPair,
        mode: BridgeAxisMode,
        clip: Option<Uuid>,
    ) -> Result<(), BridgeError> {
        if let Some(id) = clip {
            return self.write_placement_axes(id, pair, mode);
        }
        let core_pair = pair.core();
        let mut ops = vec![lumit_core::ops::Op::SetTransformAxisMode {
            comp: self.comp_id,
            layer: self.layer_id,
            pair: core_pair,
            mode: mode.core(),
        }];
        if mode != BridgeAxisMode::Separated {
            let layer = self.item()?;
            if layer.transform.axis_modes.get(core_pair) == lumit_core::model::AxisMode::Separated {
                for (prop, animation) in layer.transform.unified_axes(core_pair) {
                    ops.push(lumit_core::ops::Op::SetTransformProperty {
                        comp: self.comp_id,
                        layer: self.layer_id,
                        prop,
                        animation,
                    });
                }
            }
        }
        let op = if ops.len() == 1 {
            ops.into_iter().next().ok_or(BridgeError::InvalidLayer)?
        } else {
            lumit_core::ops::Op::Batch { ops }
        };
        self.commit(op)
    }
}

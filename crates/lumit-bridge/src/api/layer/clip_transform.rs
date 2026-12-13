use super::*;
use lumit_core::sequence::ClipSource;

const INTRINSIC: &str = "clip_transform";

pub(crate) fn is_intrinsic(effect: &EffectInstance) -> bool {
    effect.effect.match_name == "transform"
        && effect
            .extra
            .get(INTRINSIC)
            .and_then(serde_json::Value::as_bool)
            == Some(true)
}

use crate::api::assets::BridgeSolidDef;
use lumit_core::model::{AxisMode, Document, EffectValue, LayerKind, SolidDef, TransformGroup};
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
pub struct BridgePlacedSolid {
    pub definition: BridgeSolidDef,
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

pub(super) fn solid(doc: &Document, layer: &Layer, clip: &Clip) -> Option<BridgePlacedSolid> {
    let ClipSource::Solid(id) = clip.source else {
        return None;
    };
    let d = doc.solid(id)?;
    let group = clip.effects.iter().find(|fx| is_intrinsic(fx)).map_or_else(
        || {
            lumit_core::edits::centred_transform(
                f64::from(d.width),
                f64::from(d.height),
                d.width,
                d.height,
            )
        },
        read_group,
    );
    let offset = layer.start_offset.0.checked_add(clip.place_start).ok()?;
    Some(BridgePlacedSolid {
        definition: BridgeSolidDef::read(d),
        transform: BridgeTransform::read_at(&group, offset),
        modes: BridgeAxisModes::of(group.axis_modes),
        bindings: FIELDS
            .iter()
            .map(|(p, key)| (*p, (*key).to_owned()))
            .collect(),
    })
}

fn new_intrinsic(clip: Uuid, width: f64, height: f64) -> Option<EffectInstance> {
    let mut effect = lumit_core::fx::builtins::instantiate_for_raster("transform", width, height)?;
    effect.id = clip;
    effect.extra.insert(INTRINSIC.to_owned(), true.into());
    Some(effect)
}

fn for_edit<'a>(
    stack: &'a mut Vec<EffectInstance>,
    id: Uuid,
    d: &SolidDef,
) -> Result<&'a mut EffectInstance, BridgeError> {
    let at = if let Some(i) = stack.iter().position(is_intrinsic) {
        i
    } else {
        let effect = new_intrinsic(id, f64::from(d.width), f64::from(d.height))
            .ok_or(BridgeError::InvalidEffect)?;
        stack.insert(0, effect);
        0
    };
    stack.get_mut(at).ok_or(BridgeError::InvalidEffect)
}

impl LayerReference {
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
    fn placed_solid<'a>(
        &self,
        doc: &'a Document,
        id: Uuid,
    ) -> Result<(&'a Clip, &'a SolidDef, Rational), BridgeError> {
        let row = doc
            .comp(self.comp_id)
            .and_then(|comp| comp.layers.iter().find(|item| item.id == self.layer_id))
            .ok_or(BridgeError::InvalidLayer)?;
        let LayerKind::Sequence { clips } = &row.kind else {
            return Err(BridgeError::NotSequence);
        };
        let clip = clips
            .iter()
            .find(|c| c.id == id)
            .ok_or(BridgeError::InvalidLayer)?;
        let ClipSource::Solid(source) = clip.source else {
            return Err(BridgeError::InvalidItem);
        };
        let solid = doc.solid(source).ok_or(BridgeError::InvalidItem)?;
        let offset = row
            .start_offset
            .0
            .checked_add(clip.place_start)
            .map_err(|_| BridgeError::InvalidTime)?;
        Ok((clip, solid, offset))
    }

    #[frb(ignore)]
    pub(super) fn edit_placement_transform(
        &self,
        id: Uuid,
        edit: impl FnOnce(&mut TransformGroup, Rational) -> Result<(), BridgeError>,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let (_, d, offset) = self.placed_solid(&doc, id)?;
        let op = self.stack_op(&doc, InstanceHome::Clip(id), |stack| {
            let fx = for_edit(stack, id, d)?;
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
        let (clip, d, offset) = self.placed_solid(&doc, id)?;
        let mut stack = clip.effects.clone();
        let effect = for_edit(&mut stack, id, d)?;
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

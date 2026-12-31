use crate::api::layer::{InstanceHome, LayerReference};
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use lumit_core::model::{Document, EffectInstance, LayerKind};
use lumit_core::ops::{sequence::Splice, Op};
use std::sync::Arc;

mod crop;

impl LayerReference {
    #[frb(sync)]
    pub fn stage_transform_crop(
        &self,
        clip: Option<uuid::Uuid>,
    ) -> Result<crate::api::effect::BridgeEffectInstance, BridgeError> {
        let mut offset = self.item()?.start_offset.0;
        if let Some(id) = clip {
            let (clips, at) = self.clips_and_index(id)?;
            offset = offset
                .checked_add(clips[at].place_start)
                .map_err(|_| BridgeError::InvalidTime)?;
        }
        let mut fx =
            lumit_core::fx::builtins::instantiate("crop").ok_or(BridgeError::InvalidEffect)?;
        fx.extra.insert(
            lumit_core::sequence::effect_stack::TRANSFORM_CROP.to_owned(),
            true.into(),
        );
        Ok(crate::api::effect::BridgeEffectInstance::new(fx, offset))
    }

    #[frb(sync)]
    pub fn adopt_transform_crop(
        &self,
        clip: Option<uuid::Uuid>,
        crop: &crate::api::effect::BridgeEffectInstance,
    ) -> Result<(), BridgeError> {
        use lumit_core::sequence::effect_stack::is_transform_crop;
        let home = clip.map_or(InstanceHome::Effects, InstanceHome::Clip);
        let fx = crop.get_effects();
        self.with_instances(home, move |list| {
            if !is_transform_crop(&fx) || list.iter().any(is_transform_crop) {
                return Err(BridgeError::StaleEffectStack);
            }
            list.push(fx);
            Ok(())
        })
    }

    #[frb(ignore)]
    pub(crate) fn check_stack_additions(
        layer: &lumit_core::model::Layer,
        before: &[EffectInstance],
        effects: &[EffectInstance],
    ) -> Result<(), BridgeError> {
        if (layer.audio_only || layer.is_bus())
            && effects.iter().any(|fx| {
                !lumit_core::fx::builtins::is_audio_effect(&fx.effect.match_name)
                    && !before
                        .iter()
                        .any(|old| old.id == fx.id && old.effect == fx.effect)
            })
        {
            return Err(BridgeError::NotAStackEffect);
        }
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn stack_op(
        &self,
        doc: &Arc<Document>,
        home: InstanceHome,
        edit: impl FnOnce(&mut Vec<EffectInstance>) -> Result<(), BridgeError>,
    ) -> Result<Option<(Op, bool)>, BridgeError> {
        self.stack_change(doc, home, None, edit)
    }

    #[frb(ignore)]
    pub(crate) fn commit_clip_graph(
        &self,
        id: uuid::Uuid,
        graph: lumit_core::graph::LayerGraph,
        effects: Option<Vec<EffectInstance>>,
    ) -> Result<(), BridgeError> {
        let doc = self.document()?;
        let change = self.stack_change(&doc, InstanceHome::Clip(id), Some(graph), |stack| {
            if let Some(effects) = effects {
                *stack = effects;
            }
            Ok(())
        })?;
        if let Some((op, audio)) = change {
            self.commit_stack(&doc, op)?;
            self.refresh_edited_audio(audio);
        }
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn stack_change(
        &self,
        doc: &Arc<Document>,
        home: InstanceHome,
        graph: Option<lumit_core::graph::LayerGraph>,
        edit: impl FnOnce(&mut Vec<EffectInstance>) -> Result<(), BridgeError>,
    ) -> Result<Option<(Op, bool)>, BridgeError> {
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|item| item.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let mut projection = None;
        let sequence = match home {
            InstanceHome::Effects => None,
            InstanceHome::Clip(id) => {
                let clips = if let LayerKind::Sequence { clips } = &layer.kind {
                    clips
                } else {
                    projection = crate::editorial_placement::layer(layer)?;
                    let Some(LayerKind::Sequence { clips }) = projection.as_ref().map(|l| &l.kind)
                    else {
                        return Err(BridgeError::NotSequence);
                    };
                    clips
                };
                let index = clips
                    .iter()
                    .position(|c| c.id == id)
                    .ok_or(BridgeError::InvalidEffect)?;
                Some((clips, index))
            }
            _ => return Err(BridgeError::InvalidEffect),
        };
        let stack = sequence.map(|(clips, index)| clips[index].control_stack());
        let before = stack.as_deref().unwrap_or(&layer.effects);
        let mut list = before.to_vec();
        edit(&mut list)?;
        Self::check_stack_additions(layer, before, &list)?;
        if sequence.is_some() {
            use lumit_core::sequence::effect_stack::is_intrinsic;
            if let Some(built_in) = before.iter().find(|fx| is_intrinsic(fx)) {
                if !list
                    .iter()
                    .any(|fx| fx.id == built_in.id && is_intrinsic(fx) && fx.enabled)
                {
                    return Err(BridgeError::InvalidEffect);
                }
            }
            if let Some(index) = list.iter().position(is_intrinsic) {
                if index != 0 {
                    let transform = list.remove(index);
                    list.insert(0, transform);
                }
            }
        }
        use lumit_core::sequence::effect_stack::{is_intrinsic, is_transform_crop};
        if let Some(index) = list.iter().position(is_transform_crop) {
            let crop = list.remove(index);
            if list.iter().any(is_transform_crop) {
                return Err(BridgeError::InvalidEffect);
            }
            let at = usize::from(sequence.is_some() && list.first().is_some_and(is_intrinsic));
            list.insert(at, crop);
        }
        crate::plugin_answers::settle(before, &mut list);
        lumit_core::fx::settle::fit(before, &mut list, &|| {
            let (w, h) = lumit_text::seed::seed_size(doc, comp, layer);
            (f64::from(w), f64::from(h))
        });
        if graph.is_none() && list == before {
            return Ok(None);
        }
        let sounds =
            |e: &&EffectInstance| lumit_core::fx::builtins::is_audio_effect(&e.effect.match_name);
        let audio = before.iter().filter(sounds).ne(list.iter().filter(sounds));
        let op = if let Some((clips, index)) = sequence {
            let mut next = clips[index].clone();
            if let Some(graph) = graph {
                graph
                    .validate(&list)
                    .map_err(|_| BridgeError::InvalidEffect)?;
                next.graph = (!graph.is_empty()).then(|| Box::new(graph));
            } else if let Some(graph) = &mut next.graph {
                graph.prune_to(&list);
            }
            next.set_control_stack(list);
            crop::follow_clip(&clips[index], &mut next);
            if next == clips[index] {
                return Ok(None);
            }
            if projection.is_some() {
                let ops = self.clip_ops(vec![next], layer.start_offset)?;
                Op::Batch { ops }
            } else {
                let edit = Splice::one(clips, index, next).ok_or(BridgeError::InvalidEffect)?;
                Op::SpliceSequence {
                    comp: comp.id,
                    layer: layer.id,
                    edit,
                }
            }
        } else {
            crop::set_layer_effects(doc, comp, layer, list)
        };
        Ok(Some((op, audio)))
    }

    #[frb(ignore)]
    pub(crate) fn commit_stack(&self, doc: &Arc<Document>, op: Op) -> Result<(), BridgeError> {
        if let Some(edit) = &self.edit {
            return edit.stage(self.project_id, Some(doc), op, true);
        }
        let project = self.project()?;
        let state = project.write().map_err(|_| BridgeError::WriteFailed)?;
        if !state
            .store
            .commit_if_current(doc, op)
            .map_err(BridgeError::OpError)?
        {
            return Err(BridgeError::StaleEffectStack);
        }
        Ok(())
    }
}

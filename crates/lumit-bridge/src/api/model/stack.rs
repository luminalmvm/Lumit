use crate::api::layer::{InstanceHome, LayerReference};
use crate::api::BridgeError;
use flutter_rust_bridge::frb;
use lumit_core::model::{Document, EffectInstance, LayerKind};
use lumit_core::ops::{sequence::Splice, Op};
use std::sync::Arc;

impl LayerReference {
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
        let before = sequence.map_or(&layer.effects, |(clips, index)| &clips[index].effects);
        let mut list = before.clone();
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
        lumit_core::fx::settle::settle(before, &mut list);
        if graph.is_none() && &list == before {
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
            next.effects = list;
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
            lumit_core::fx::effects::depth_points::set_effects(doc, comp, layer, list)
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

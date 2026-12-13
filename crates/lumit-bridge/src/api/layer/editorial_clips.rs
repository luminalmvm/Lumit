use super::*;

impl LayerReference {
    #[frb(ignore)]
    pub(super) fn clip_in<'a>(
        &self,
        doc: &'a lumit_core::model::Document,
        id: Uuid,
    ) -> Result<std::borrow::Cow<'a, lumit_core::sequence::Clip>, BridgeError> {
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        crate::editorial_placement::find(layer, id)
    }

    #[frb(ignore)]
    pub(super) fn editorial_layer(&self) -> Result<Layer, BridgeError> {
        let native = self.item()?;
        Ok(crate::editorial_placement::layer(&native)?.unwrap_or(native))
    }

    #[frb(ignore)]
    pub(crate) fn clips_and_index(
        &self,
        clip: Uuid,
    ) -> Result<(Vec<lumit_core::sequence::Clip>, usize), BridgeError> {
        let layer = self.editorial_layer()?;
        let lumit_core::model::LayerKind::Sequence { clips } = layer.kind else {
            return Err(BridgeError::NotSequence);
        };
        let index = clips
            .iter()
            .position(|c| c.id == clip)
            .ok_or(BridgeError::InvalidLayer)?;
        Ok((clips, index))
    }

    #[frb(ignore)]
    pub(crate) fn clip_ops(
        &self,
        clips: Vec<lumit_core::sequence::Clip>,
        start_offset: lumit_core::time::CompTime,
    ) -> Result<Vec<lumit_core::ops::Op>, BridgeError> {
        let doc = self.document()?;
        let comp = doc.comp(self.comp_id).ok_or(BridgeError::InvalidItem)?;
        let layer = comp
            .layers
            .iter()
            .find(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;
        let was = (layer.in_point.0, layer.out_point.0, layer.start_offset);
        let span = lumit_core::sequence::clips_span(&clips);
        use lumit_core::model::LayerKind;
        use lumit_core::ops::Op;
        let mut ops = Vec::new();
        if !matches!(layer.kind, LayerKind::Sequence { .. }) {
            if lumit_core::sequence::placement::from_layer(layer)
                .map_err(|_| BridgeError::InvalidTime)?
                .is_none()
            {
                return Err(BridgeError::NotSequence);
            }
            if layer.audio_streams != Default::default() {
                ops.push(Op::SetLayerAudioStreams {
                    comp: comp.id,
                    layer: layer.id,
                    streams: Default::default(),
                });
            }
            if layer.retime.is_some() {
                ops.push(Op::SetRetimeProperty {
                    comp: comp.id,
                    layer: layer.id,
                    retime: None,
                });
            }
            if layer.graph_inputs.is_some() {
                ops.push(Op::SetLayerGraphInputs {
                    comp: comp.id,
                    layer: layer.id,
                    inputs: None,
                });
            }
            ops.push(Op::SetLayerKind {
                comp: comp.id,
                layer: layer.id,
                kind: Box::new(LayerKind::Sequence { clips }),
            });
        } else {
            ops.push(Op::SetSequenceClips {
                comp: comp.id,
                layer: layer.id,
                clips,
            });
        }
        if let Some((start, end)) = span {
            let at = |t| {
                start_offset
                    .0
                    .checked_add(t)
                    .map_err(|_| BridgeError::InvalidTime)
            };
            let (start, end) = (at(start)?, at(end)?);
            if (start, end, start_offset) != was {
                ops.push(Op::SetLayerSpan {
                    comp: comp.id,
                    layer: layer.id,
                    in_point: lumit_core::time::CompTime(start),
                    out_point: lumit_core::time::CompTime(end),
                    start_offset,
                });
            }
        }
        Ok(ops)
    }

    #[frb(ignore)]
    pub(super) fn detach_layer_audio(&self) -> Result<LayerReference, BridgeError> {
        let mut sound = self.item()?;
        if sound.audio_only {
            return Err(BridgeError::NoAudio);
        }
        let comp = self.composition()?;
        let index = comp
            .layers
            .iter()
            .position(|l| l.id == self.layer_id)
            .ok_or(BridgeError::InvalidLayer)?;

        let snapshot = {
            let proj = self.project()?;
            let proj = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            proj.store.snapshot()
        };
        if !lumit_render::headless::AudioJobsBuilder::new().layer_has_audio(&snapshot, &sound) {
            return Err(BridgeError::NoAudio);
        }

        sound.id = Uuid::now_v7();
        sound.audio_only = true;
        if let lumit_core::model::LayerKind::Sequence { clips } = &mut sound.kind {
            for clip in clips {
                clip.id = Uuid::now_v7();
                clip.link = None;
                clip.group = None;
            }
        }
        let new_id = sound.id;

        self.commit(lumit_core::ops::Op::Batch {
            ops: vec![
                lumit_core::ops::Op::AddLayer {
                    comp: self.comp_id,
                    index: index + 1,
                    layer: Box::new(sound),
                },
                lumit_core::ops::Op::SetLayerAudible {
                    comp: self.comp_id,
                    layer: self.layer_id,
                    audible: false,
                },
            ],
        })?;
        Ok(LayerReference::new(self.project_id, self.comp_id, new_id))
    }
}

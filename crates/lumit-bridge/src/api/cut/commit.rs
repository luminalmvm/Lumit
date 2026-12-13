use super::*;

#[frb(ignore)]
pub(super) enum Stop {
    Locked(Uuid),
    Refused(BridgeCutResult),
    Failed(BridgeError),
}

impl From<BridgeCutResult> for Stop {
    fn from(why: BridgeCutResult) -> Self {
        Stop::Refused(why)
    }
}

impl From<BridgeError> for Stop {
    fn from(error: BridgeError) -> Self {
        match error {
            BridgeError::OpError(lumit_core::ops::OpError::NestingLoop) => {
                Stop::Refused(BridgeCutResult::NestingLoop)
            }
            other => Stop::Failed(other),
        }
    }
}

impl From<TimeError> for Stop {
    fn from(_: TimeError) -> Self {
        Stop::Failed(BridgeError::InvalidTime)
    }
}

impl Edit<'_> {
    pub(super) fn commit(self) -> Cut {
        let of = self.of;
        let base = self.base.clone().ok_or(BridgeError::WriteFailed)?;
        if let Some(op) = self.batch(&base)? {
            let proj = of.project()?;
            let proj = proj.write().map_err(|_| BridgeError::WriteFailed)?;
            if !proj
                .store
                .commit_if_current(&base, op)
                .map_err(BridgeError::OpError)?
            {
                return Err(BridgeCutResult::Stale.into());
            }
        }
        Ok(())
    }

    pub(super) fn batch(mut self, doc: &lumit_core::model::Document) -> Cut<Option<Op>> {
        place::adjustment::validate(&self.rows)?;
        self.settle_transitions()?;
        let (project, comp) = (self.of.project_id(), self.comp.id);
        let ends = self.rows.iter().flat_map(|row| &row.clips);
        let last = ends.map(Clip::place_end).max();
        let grown = match last.filter(|last| *last > self.comp.duration.0) {
            Some(last) => Some(self.time(self.frame_up(last)?)?),
            None => None,
        };
        let original = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
        let mut ops = self.first;
        let mut added: Vec<(usize, Layer)> = Vec::new();
        for row in self.rows {
            if self.gone.contains(&row.id) {
                continue;
            }
            let mut clips = row.clips;
            if !row.offset.is_zero() {
                for clip in &mut clips {
                    clip.place_start = clip.place_start.checked_sub(row.offset)?;
                }
            }
            if let Some(original) = self.comp.layers.iter().find(|layer| layer.id == row.id) {
                if row.audible && !original.switches.audible {
                    ops.push(Op::SetLayerAudible {
                        comp,
                        layer: row.id,
                        audible: true,
                    });
                }
                if matches!(&original.kind, LayerKind::Sequence { clips: was } if *was == clips) {
                    continue;
                }
            }
            if let [clip] = &clips[..] {
                if let Some(native) = original
                    .layers
                    .iter()
                    .find(|l| l.id == row.id && !matches!(l.kind, LayerKind::Sequence { .. }))
                {
                    if let Some(next) =
                        sequence::placement::native_timing(native, clip, row.offset)?
                    {
                        if next.retime != native.retime {
                            ops.push(Op::SetRetimeProperty {
                                comp,
                                layer: row.id,
                                retime: next.retime,
                            });
                        }
                        if (native.in_point, native.out_point, native.start_offset)
                            != (next.in_point, next.out_point, next.start_offset)
                        {
                            ops.push(Op::SetLayerSpan {
                                comp,
                                layer: row.id,
                                in_point: next.in_point,
                                out_point: next.out_point,
                                start_offset: next.start_offset,
                            });
                        }
                        continue;
                    }
                }
            }
            let mut offset = row.offset;
            if let Some(first) = clips
                .iter()
                .map(|clip| clip.place_start)
                .min()
                .filter(|t| t.is_negative())
            {
                offset = offset.checked_add(first)?;
                for clip in &mut clips {
                    clip.place_start = clip.place_start.checked_sub(first)?;
                }
            }
            if let Some(mut layer) = row.fresh {
                if let Some((start, end)) = sequence::clips_span(&clips) {
                    layer.in_point = CompTime(start);
                    layer.out_point = CompTime(end);
                }
                layer.kind = LayerKind::Sequence { clips };
                added.push((row.at, layer));
                continue;
            }
            let layer = LayerReference::new(project, comp, row.id);
            let clips = clips.into_vec();
            ops.extend(layer.clip_ops_in(doc, clips, CompTime(offset))?);
        }
        for layer in &self.comp.layers {
            if self.carried.contains(&layer.id) {
                ops.push(Op::SetLayerSpan {
                    comp,
                    layer: layer.id,
                    in_point: layer.in_point,
                    out_point: layer.out_point,
                    start_offset: layer.start_offset,
                });
            }
        }

        added.sort_by_key(|(_, layer)| !layer.audio_only);
        for (index, layer) in added {
            ops.push(Op::AddLayer {
                comp,
                index,
                layer: Box::new(layer),
            });
        }
        for layer in self.gone {
            ops.push(Op::RemoveLayer { comp, layer });
        }
        if ops.is_empty() {
            return Ok(None);
        }

        if let Some(end) = grown {
            ops.push(Op::SetCompSettings {
                comp,
                name: self.comp.name.clone(),
                width: self.comp.width,
                height: self.comp.height,
                frame_rate: self.comp.frame_rate,
                duration: Duration(end),
                background: self.comp.background,
            });
        }
        Ok(Some(Op::Batch { ops }))
    }
}

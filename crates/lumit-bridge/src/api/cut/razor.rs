//! The razor in the Cut workspace. A plain footage layer it falls inside is
//! made a Sequence layer first, in the same undo step.

use super::*;

impl Edit<'_> {
    pub(super) fn razor_at(
        mut self,
        layers: &[LayerReference],
        at_frame: i64,
        linked: bool,
    ) -> Cut {
        let at = self.time(at_frame)?;
        let rows: Vec<usize> = if layers.is_empty() {
            (0..self.rows.len()).collect()
        } else {
            let mut rows = Vec::new();
            for layer in layers {
                match self.row_of(layer.id()) {
                    Some(r) => rows.push(r),
                    None => rows.extend(self.sequence_row(layer.id(), at)?),
                }
            }
            rows
        };
        if self.razor(&rows, at, linked)? == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    /// A plain footage layer that `at` falls inside, as a row of the one clip
    /// [`crate::api::layer::sequenced`] makes of it. The layer becomes a
    /// Sequence layer ahead of the rows when the edit commits. `None` for a
    /// retimed layer, a layer of any other kind, and a time on or outside the
    /// clip's edges. Refused when the time falls inside a locked layer.
    fn sequence_row(&mut self, id: Uuid, at: Rational) -> Cut<Option<usize>> {
        let Some(index) = self.comp.layers.iter().position(|l| l.id == id) else {
            return Ok(None);
        };
        let layer = &self.comp.layers[index];
        // A layer that is not footage, or is retimed, is refused here and the
        // razor leaves it alone.
        let Ok(made) = crate::api::layer::sequenced(layer) else {
            return Ok(None);
        };
        let Some(row) = Row::of(&made)? else {
            return Ok(None);
        };
        if !row
            .clips
            .iter()
            .any(|c| c.place_start < at && at < c.place_end())
        {
            return Ok(None);
        }
        if made.switches.locked {
            return Err(BridgeCutResult::Locked.into());
        }
        let comp = self.comp.id;
        self.first.push(Op::RemoveLayer { comp, layer: id });
        self.first.push(Op::AddLayer {
            comp,
            index,
            layer: Box::new(made),
        });
        self.rows.push(row);
        Ok(Some(self.rows.len() - 1))
    }
}

impl CompositionReference {
    #[frb(ignore)]
    pub(crate) fn split_layer_ops(
        &self,
        doc: &lumit_core::model::Document,
        index: usize,
        layer: &Layer,
        t: CompTime,
    ) -> Result<(LayerReference, Vec<Op>), BridgeError> {
        if layer.switches.locked || t.0 <= layer.in_point.0 || t.0 >= layer.out_point.0 {
            return Err(BridgeError::NothingToSplit);
        }
        let retimed = layer
            .retime
            .as_ref()
            .is_some_and(|r| !lumit_core::model::Layer::is_identity_retime(r));
        let mut head = layer.clone();
        if let Some(retime) = head.retime.as_mut().filter(|_| retimed) {
            if let Ok(local) = t.0.checked_sub(head.start_offset.0) {
                retime.insert_key_preserving_shape(local);
            }
        }

        let mut tail = lumit_core::edits::identity::layer(&head).ok_or(BridgeError::WriteFailed)?;
        let tail_id = tail.id;
        tail.in_point = t;
        lumit_render::passes::follow_copy(doc, layer, &mut tail);

        let mut ops = vec![lumit_core::ops::Op::SetLayerSpan {
            comp: self.id(),
            layer: layer.id,
            in_point: layer.in_point,
            out_point: t,

            start_offset: layer.start_offset,
        }];

        if head.retime != layer.retime {
            ops.push(lumit_core::ops::Op::SetRetimeProperty {
                comp: self.id(),
                layer: layer.id,
                retime: head.retime.clone(),
            });
        }
        ops.push(lumit_core::ops::Op::AddLayer {
            comp: self.id(),
            index,
            layer: Box::new(tail),
        });

        Ok((
            LayerReference::new(self.project_id(), self.id(), tail_id),
            ops,
        ))
    }

    #[frb(ignore)]
    pub(crate) fn cut_one_clip(
        &self,
        layer: LayerReference,
        frame: i64,
    ) -> Result<(), BridgeError> {
        match self.cut_razor(vec![layer], frame, false)? {
            BridgeCutResult::Done => Ok(()),
            BridgeCutResult::Nothing => Err(BridgeError::NoClipThere),
            _ => Err(BridgeError::UncuttableClip),
        }
    }

    #[frb(sync)]
    pub fn split_timeline_layers(
        &self,
        layers: Vec<LayerReference>,
        frame: i64,
    ) -> Result<Vec<LayerReference>, BridgeError> {
        let mut made = Vec::new();
        let result = cut(self, |mut edit| {
            let at = edit.time(frame)?;
            let doc = edit.base.as_deref().ok_or(BridgeError::InvalidComp)?;
            let comp = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
            let mut ids = std::collections::BTreeSet::new();
            for layer in &layers {
                if layer.project_id() != self.project_id()
                    || layer.comp_id() != self.id()
                    || !ids.insert(layer.id())
                {
                    return Err(BridgeError::InvalidLayer.into());
                }
            }
            let mut rows = Vec::new();
            for (index, layer) in comp.layers.iter().enumerate().rev() {
                if !ids.remove(&layer.id) {
                    continue;
                }
                if layer.switches.locked {
                    return Err(BridgeCutResult::Locked.into());
                }
                if matches!(layer.kind, LayerKind::Sequence { .. }) {
                    rows.push(edit.row_of(layer.id).ok_or(BridgeError::NotSequence)?);
                } else {
                    let (tail, ops) = self.split_layer_ops(doc, index, layer, CompTime(at))?;
                    made.push(tail);
                    edit.first.extend(ops);
                }
            }
            if !ids.is_empty() {
                return Err(BridgeError::InvalidLayer.into());
            }
            let cuts = if rows.is_empty() {
                0
            } else {
                edit.razor(&rows, at, false)?
            };
            if made.is_empty() && cuts == 0 {
                return Err(BridgeCutResult::Nothing.into());
            }
            edit.commit()
        })?;
        if result != BridgeCutResult::Done {
            return Err(BridgeError::UncuttableClip);
        }
        made.reverse();
        Ok(made)
    }
}

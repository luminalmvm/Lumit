//! The razor in the Cut workspace. A plain footage layer it falls inside is
//! made a Sequence layer first, in the same undo step.

use super::*;
use crate::captioning;
use lumit_core::captions::titles;
use lumit_core::group::order::GroupOrder;
use std::collections::{HashMap, HashSet};

#[frb(ignore)]
pub(crate) enum Boundary {
    Time(Rational),
    Word { cue: u32, word: u32 },
}

impl Edit<'_> {
    fn split_rows(&mut self, rows: &[usize], at_frame: i64, linked: bool) -> Cut<usize> {
        let at = self.time(at_frame)?;
        let times = self.row_times(None, at)?;
        let mut clips = Vec::new();
        for &r in rows {
            clips.extend(self.under_razor(&[r], times[r]));
        }
        self.split_clips(&clips, Boundary::Time(at), linked, Some(&times))
    }

    fn split_clips(
        &mut self,
        clips: &[Uuid],
        original: Boundary,
        linked: bool,
        shown: Option<&[Rational]>,
    ) -> Cut<usize> {
        let picked: HashSet<_> = self.chosen(clips, linked)?.into_iter().collect();
        let mut captions = HashMap::new();
        let mut times = HashMap::new();
        for (r, row) in self.rows.iter().enumerate() {
            let boundary = shown.map(|times| Boundary::Time(times[r]));
            let boundary = boundary.as_ref().unwrap_or(&original);
            for clip in row.clips.iter().filter(|c| picked.contains(&c.id)) {
                if let Boundary::Time(t) = *boundary {
                    if t <= clip.place_start || t >= clip.place_end() {
                        continue;
                    }
                    if !titles::is_caption(clip) {
                        times.insert(clip.id, t);
                        continue;
                    }
                }
                let doc = self.base.as_deref().ok_or(BridgeError::InvalidComp)?;
                let (_, text) = doc
                    .comp(clip.source.id())
                    .and_then(titles::source)
                    .ok_or(BridgeError::NotText)?;
                let cue = text
                    .captions
                    .as_ref()
                    .and_then(|c| c.cues.first())
                    .ok_or(BridgeError::NotCaptions)?;
                if let Some((at, word)) = self.word_boundary(clip, cue, boundary)? {
                    times.insert(clip.id, at);
                    captions.insert(clip.id, word);
                }
            }
        }
        let edge = match original {
            Boundary::Time(at) => shown.map(|times| (at, times)),
            Boundary::Word { .. } => None,
        };
        let pieces = self
            .divisions
            .split_on(&mut self.rows, edge, |_, clip| times.get(&clip.id).copied())
            .ok_or(BridgeCutResult::Uncuttable)?;
        if !captions.is_empty() {
            let doc = self.base.as_deref().ok_or(BridgeError::InvalidComp)?;
            let mut writer = captioning::titles_edit::SplitWriter::new(doc);
            for piece in &pieces {
                if let Some(&word) = captions.get(&piece.source) {
                    let (r, i) = self.find(piece.left)?;
                    let row = &mut self.rows[r];
                    let pair = row
                        .clips
                        .get_mut(i..i + 2)
                        .ok_or(BridgeError::InvalidItem)?;
                    let [left, right] = pair else {
                        return Err(BridgeError::InvalidItem.into());
                    };
                    if right.id != piece.right {
                        return Err(BridgeError::InvalidItem.into());
                    }
                    writer.divide(left, right, word, &mut self.first)?;
                }
            }
        }
        Ok(pieces.len())
    }

    fn word_boundary(
        &self,
        clip: &Clip,
        cue: &lumit_core::captions::cues::Cue,
        boundary: &Boundary,
    ) -> Cut<Option<(Rational, usize)>> {
        if clip.retime.is_some() {
            return Err(BridgeCutResult::Uncuttable.into());
        }
        let mut best = None;
        let count = cue.words.len();
        for k in 1..count {
            if matches!(boundary, Boundary::Word { word, .. } if *word as usize != k) {
                continue;
            }
            let offset = if cue.extra.contains_key("untimed") {
                clip.place_duration
                    .checked_mul(Rational::from_i128(k as i128, count as i128)?)?
            } else {
                cue.words[k].start.checked_sub(clip.source_in)?
            };
            let at = self.time(self.frame_up(clip.place_start.checked_add(offset)?)?)?;
            if at <= clip.place_start || at >= clip.place_end() {
                continue;
            }
            let distance = match *boundary {
                Boundary::Word { .. } => Rational::ZERO,
                Boundary::Time(t) => at.max(t).checked_sub(at.min(t))?,
            };
            best = Some(best.map_or((distance, at, k), |prior| (distance, at, k).min(prior)));
        }
        Ok(best.map(|(_, at, k)| (at, k)))
    }
}

#[frb(ignore)]
pub(crate) fn split_caption(layer: &LayerReference, boundary: Boundary) -> Result<(), BridgeError> {
    let host = CompositionReference::new(layer.project_id(), layer.comp_id());
    let result = cut(&host, |mut edit| {
        let row = edit.row_of(layer.id()).ok_or(BridgeError::NotCaptions)?;
        let clip = match boundary {
            Boundary::Word { cue, .. } => {
                let doc = edit.base.as_deref().ok_or(BridgeError::InvalidComp)?;
                let layer = edit
                    .comp
                    .layers
                    .iter()
                    .find(|l| l.id == layer.id())
                    .ok_or(BridgeError::InvalidLayer)?;
                let list = captioning::ordered(doc, layer).ok_or(BridgeError::NotCaptions)?;
                list.cues.get(cue as usize).and_then(titles::clip_id)
            }
            Boundary::Time(t) => edit.rows[row]
                .clips
                .iter()
                .find(|c| titles::is_caption(c) && c.place_start < t && t < c.place_end())
                .map(|c| c.id),
        }
        .ok_or(BridgeError::NothingToSplit)?;
        if edit.split_clips(&[clip], boundary, false, None)? == 0 {
            return Err(BridgeError::NothingToSplit.into());
        }
        edit.commit()
    })?;
    match result {
        BridgeCutResult::Done => Ok(()),
        BridgeCutResult::Locked => Err(BridgeError::OpError(lumit_core::ops::OpError::LayerLocked)),
        _ => Err(BridgeError::NothingToSplit),
    }
}

impl Edit<'_> {
    pub(super) fn razor_at(
        &mut self,
        layers: &[LayerReference],
        at_frame: i64,
        linked: bool,
    ) -> Cut {
        let rows: Vec<usize> = if layers.is_empty() {
            (0..self.rows.len()).collect()
        } else {
            layers
                .iter()
                .filter_map(|layer| self.row_of(layer.id()))
                .collect()
        };
        if self.split_rows(&rows, at_frame, linked)? == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        Ok(())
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

        let mut tail = head.clone();
        lumit_core::edits::identity::renew_layer(&mut tail);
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
        ops.push(Op::AddLayer {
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
            let mut tails = Vec::new();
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
                    let at = edit.time_on(Some(layer.id), frame)?;
                    let (tail, ops) = self.split_layer_ops(doc, index, layer, CompTime(at))?;
                    tails.push((layer.id, tail.id()));
                    made.push(tail);
                    edit.first.extend(ops);
                }
            }
            let order = GroupOrder::copies_above(comp, &tails).map_err(BridgeError::OpError)?;
            edit.first.extend(order.filter(|_| !tails.is_empty()));
            if !ids.is_empty() {
                return Err(BridgeError::InvalidLayer.into());
            }
            let cuts = if rows.is_empty() {
                0
            } else {
                edit.split_rows(&rows, frame, false)?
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

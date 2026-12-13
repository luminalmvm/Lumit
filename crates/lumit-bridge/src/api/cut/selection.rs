use super::*;
use crate::api::effect::BridgeScalar;

impl Edit<'_> {
    pub(super) fn stretch_in_place(
        &mut self,
        clip: Uuid,
        start_frame: i64,
        end_frame: i64,
        ripple: bool,
        linked: bool,
    ) -> Cut {
        let (r, c) = self.find(clip)?;
        let was = self.rows[r].clips[c].clone();
        let by_start = self.time(start_frame)?.checked_sub(was.place_start)?;
        let by_end = self.time(end_frame)?.checked_sub(was.place_end())?;
        for id in self.chosen(&[clip], linked)? {
            let (r, c) = self.find(id)?;
            self.rows[r].exclude_from_ripple = false;
            let row = &self.rows[r];
            let old = &row.clips[c];
            let (start, end) = (
                old.place_start.checked_add(by_start)?,
                old.place_end().checked_add(by_end)?,
            );
            let next = old.stretched(start, end).ok_or(BridgeCutResult::Limit)?;

            let picture = !ripple && !row.audio_only;
            if picture
                && row.clips.iter().any(|o| {
                    o.id != id
                        && covers(o, start, end)
                        && !covers(o, old.place_start, old.place_end())
                })
            {
                return Err(BridgeCutResult::Overlap.into());
            }
            self.rows[r].clips[c] = next;
        }
        if ripple {
            self.ripple(was.place_end(), by_end.checked_sub(by_start)?)?;
        }
        Ok(())
    }
}

#[frb(non_opaque)]
pub struct BridgeClipCurve {
    pub clip: Uuid,
    pub value: BridgeScalar,
}

#[frb(non_opaque)]
pub enum BridgeSelectionEdit {
    Group {
        clips: Vec<Uuid>,
        join: bool,
    },
    Blend {
        clips: Vec<Uuid>,
        index: Option<u32>,
    },
    Speed {
        clips: Vec<Uuid>,
        percent: f64,
        keep_direction: bool,
        linked: bool,
    },
    Curves {
        curves: Vec<BridgeClipCurve>,
        linked: bool,
    },
    Stretch {
        clips: Vec<Uuid>,
        frames: i64,
        ripple: bool,
        linked: bool,
    },
}

impl CompositionReference {
    #[frb(sync)]
    pub fn edit_selection(
        &self,
        action: BridgeSelectionEdit,
        revision: Option<u64>,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |mut edit| {
            if revision.is_some_and(|r| r != edit.revision) {
                return Err(BridgeCutResult::Stale.into());
            }
            edit.apply_selection(action)?;
            edit.commit()
        })
    }
}

impl Edit<'_> {
    fn apply_selection(&mut self, action: BridgeSelectionEdit) -> Cut {
        use BridgeSelectionEdit::*;
        let requested = match &action {
            Group { clips, .. }
            | Blend { clips, .. }
            | Speed { clips, .. }
            | Stretch { clips, .. } => clips.clone(),
            Curves { curves, .. } => curves.iter().map(|curve| curve.clip).collect(),
        };
        if requested.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let linked = matches!(
            action,
            Curves { linked: true, .. } | Speed { linked: true, .. }
        );
        let targets = if linked {
            sequence::selection::components(self.rows.iter().flat_map(|row| &row.clips), &requested)
                .ok_or(BridgeCutResult::Stale)?
        } else {
            requested.iter().map(|&id| (id, Vec::new())).collect()
        };
        let ids: std::collections::HashSet<_> = targets
            .iter()
            .flat_map(|(id, peers)| std::iter::once(id).chain(peers))
            .copied()
            .collect();
        let mut locations = std::collections::HashMap::with_capacity(ids.len());
        for (r, row) in self.rows.iter().enumerate() {
            for (i, clip) in row
                .clips
                .iter()
                .enumerate()
                .filter(|(_, clip)| ids.contains(&clip.id))
            {
                if row.locked {
                    return Err(BridgeCutResult::Locked.into());
                }
                locations.insert(clip.id, (r, i));
            }
        }
        if locations.len() != ids.len()
            || requested
                .iter()
                .copied()
                .collect::<std::collections::HashSet<_>>()
                .len()
                != requested.len()
        {
            return Err(BridgeCutResult::Stale.into());
        }
        let locate = |id: &Uuid| locations.get(id).copied().ok_or(BridgeCutResult::Stale);
        match action {
            Group { join, .. } => {
                if join && requested.len() < 2 {
                    return Err(BridgeCutResult::Nothing.into());
                }
                let group = join.then(Uuid::now_v7);
                for (r, i) in locations.into_values() {
                    self.rows[r].clips[i].group = group;
                }
            }
            Blend { index, .. } => {
                let mode = index
                    .map(|index| {
                        lumit_core::model::BlendMode::ALL
                            .get(index as usize)
                            .copied()
                            .ok_or(BridgeError::InvalidBlendMode)
                    })
                    .transpose()?;
                for (r, i) in locations.into_values() {
                    if self.rows[r].audio_only {
                        return Err(BridgeCutResult::WrongLayer.into());
                    }
                    self.rows[r].clips[i].blend = mode;
                }
            }
            Speed {
                percent,
                keep_direction,
                ..
            } => {
                let rate =
                    |percent: f64| Rational::from_f64_on_grid(percent / 100., Rational::FLICK_DEN);
                let (forward, reverse) = (rate(percent)?, rate(-percent.abs())?);
                for (id, peers) in targets {
                    self.retime_selected(locate(&id)?, peers, &locate, |clip| {
                        let rate = if keep_direction && clip.source_out < clip.source_in {
                            reverse
                        } else {
                            forward
                        };
                        clip.set_speed(rate, rate).ok_or(BridgeCutResult::Limit)?;
                        Ok(())
                    })?;
                }
            }
            Curves { curves, .. } => {
                let mut values: std::collections::HashMap<_, _> = curves
                    .into_iter()
                    .map(|curve| (curve.clip, curve.value))
                    .collect();
                for (id, peers) in targets {
                    let value = values.remove(&id).ok_or(BridgeCutResult::Stale)?;
                    self.retime_selected(locate(&id)?, peers, &locate, |clip| {
                        crate::editorial_placement::edit_retime(clip, value)?;
                        Ok(())
                    })?;
                }
            }
            Stretch {
                frames,
                ripple,
                linked,
                ..
            } => {
                if frames <= 0 {
                    return Err(BridgeCutResult::Limit.into());
                }
                let (r, i) = locate(requested.first().ok_or(BridgeCutResult::Nothing)?)?;
                let factor = self
                    .time(frames)?
                    .checked_div(self.rows[r].clips[i].place_duration)?;
                let mut covered = std::collections::HashSet::new();
                let mut spans = Vec::new();
                for id in requested {
                    if covered.contains(&id) {
                        continue;
                    }
                    covered.extend(self.chosen(&[id], linked)?);
                    let (r, i) = locate(&id)?;
                    let clip = &self.rows[r].clips[i];
                    let rate = self.comp.frame_rate;
                    let begin = rate.nearest_frame_at(CompTime(clip.place_start));
                    let length =
                        rate.nearest_frame_at(CompTime(clip.place_duration.checked_mul(factor)?));
                    let end = begin.checked_add(length).ok_or(BridgeCutResult::Limit)?;
                    spans.push((begin, end, id));
                }
                spans.sort();
                for (start, end, id) in spans.into_iter().rev() {
                    self.stretch_in_place(id, start, end, ripple, linked)?;
                }
            }
        }
        Ok(())
    }

    fn retime_selected(
        &mut self,
        (r, i): (usize, usize),
        peers: Vec<Uuid>,
        locate: &impl Fn(&Uuid) -> Result<(usize, usize), BridgeCutResult>,
        change: impl FnOnce(&mut Clip) -> Cut,
    ) -> Cut {
        let row = &mut self.rows[r];
        let original = self
            .base
            .as_ref()
            .and_then(|d| d.comp(self.comp.id))
            .and_then(|c| c.layers.iter().find(|l| l.id == row.id))
            .ok_or(BridgeError::InvalidLayer)?;
        if matches!(original.kind, LayerKind::Sequence { .. }) {
            let before = row.clips[i].clone();
            change(&mut row.clips[i])?;
            let after = row.clips[i].clone();
            for id in peers {
                let (r, i) = locate(&id)?;
                self.rows[r].clips[i]
                    .follow_timing(&before, &after)
                    .ok_or(BridgeCutResult::Limit)?;
            }
            return Ok(());
        }
        let mut clip = row.clips[i].clone();
        change(&mut clip)?;
        let local = original.in_point.delta(original.start_offset)?.0;
        let retime = clip
            .retime
            .clone()
            .map(|map| sequence::placement::layer_map(map, local))
            .transpose()?;
        if original.retime != retime {
            let remove = retime.is_none();
            let op = Op::SetRetimeProperty {
                comp: self.comp.id,
                layer: row.id,
                retime,
            };
            self.first.push(if remove {
                LayerReference::new(self.of.project_id(), self.comp.id, row.id)
                    .unretime_op(original, op)
            } else {
                op
            });
        }
        Ok(())
    }
}

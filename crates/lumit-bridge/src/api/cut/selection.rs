use super::*;
use crate::api::effect::BridgeScalar;

#[frb(non_opaque)]
pub struct BridgeClipCurve {
    pub clip: Uuid,
    pub value: BridgeScalar,
}

#[frb(non_opaque)]
pub enum BridgeSelectionEdit {
    Replace {
        clip: Uuid,
        footage: Uuid,
        source_in: BridgeRational,
        linked: bool,
    },
    MakeIndependent {
        clip: Uuid,
    },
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
        from_start: bool,
        ripple: bool,
        linked: bool,
    },
}

#[frb(non_opaque)]
#[derive(Debug, PartialEq)]
pub struct BridgeSelectionOutcome {
    pub result: BridgeCutResult,
    pub locked_layer: Option<Uuid>,
}

#[frb(ignore)]
pub(super) fn outcome(applied: Cut) -> Result<BridgeSelectionOutcome, BridgeError> {
    let (result, locked_layer) = match applied {
        Ok(()) => (BridgeCutResult::Done, None),
        Err(Stop::Refused(why)) => (why, None),
        Err(Stop::Locked(id)) => (BridgeCutResult::Locked, Some(id)),
        Err(Stop::Failed(error)) => return Err(error),
    };
    Ok(BridgeSelectionOutcome {
        result,
        locked_layer,
    })
}

impl CompositionReference {
    #[frb(sync)]
    pub fn edit_selection(
        &self,
        action: BridgeSelectionEdit,
        revision: Option<u64>,
    ) -> Result<BridgeSelectionOutcome, BridgeError> {
        outcome(Edit::open(self).and_then(|mut edit| {
            if revision.is_some_and(|r| r != edit.revision) {
                return Err(BridgeCutResult::Stale.into());
            }
            edit.apply_selection(action)?;
            edit.commit()
        }))
    }
}

impl crate::api::layer::property_edit::PropertyEdit {
    #[frb(sync)]
    pub fn stage_clip_curves(
        &self,
        host: &CompositionReference,
        curves: Vec<BridgeClipCurve>,
        linked: bool,
    ) -> Result<BridgeSelectionOutcome, BridgeError> {
        let doc = self.snapshot(host.project_id())?;
        let plan = Edit::over(host, doc.clone(), 0).and_then(|mut edit| {
            edit.apply_selection(BridgeSelectionEdit::Curves { curves, linked })?;
            edit.batch(&doc)
        });
        match plan {
            Ok(op) => {
                if let Some(op) = op {
                    self.stage(host.project_id(), Some(&doc), op, true)?;
                }
                outcome(Ok(()))
            }
            Err(stop) => {
                self.cancel();
                outcome(Err(stop))
            }
        }
    }
}

impl Edit<'_> {
    fn apply_selection(&mut self, action: BridgeSelectionEdit) -> Cut {
        use BridgeSelectionEdit::*;
        let requested = match &action {
            MakeIndependent { clip } | Replace { clip, .. } => vec![*clip],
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
            Replace { linked: true, .. }
                | Curves { linked: true, .. }
                | Speed { linked: true, .. }
                | Stretch { linked: true, .. }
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
                    return Err(Stop::Locked(row.id));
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
            Replace {
                clip,
                footage,
                source_in,
                ..
            } => {
                let focus = locate(&clip)?;
                let mut ordered: Vec<_> = locations.into_values().collect();
                ordered.sort_unstable();
                self.replace(
                    focus,
                    &ordered,
                    footage,
                    super::place::Arrival::Replace(Rational::new(source_in.num, source_in.den)?),
                )?;
            }
            MakeIndependent { clip } => {
                self.copy_placement(clip)?;
            }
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
                from_start,
                ripple,
                ..
            } => {
                if frames <= 0 {
                    return Err(BridgeCutResult::Limit.into());
                }
                let (r, i) = locate(requested.first().ok_or(BridgeCutResult::Nothing)?)?;
                let factor = self
                    .time(frames)?
                    .checked_div(self.rows[r].clips[i].place_duration)?;
                let rate = self.comp.frame_rate;
                let mut spans = Vec::new();
                for (id, peers) in targets {
                    let (r, i) = locate(&id)?;
                    let clip = &self.rows[r].clips[i];
                    let frames =
                        rate.nearest_frame_at(CompTime(clip.place_duration.checked_mul(factor)?));
                    let length = self.time(frames)?;
                    let begin = if from_start && !ripple {
                        clip.place_end().checked_sub(length)?
                    } else {
                        clip.place_start
                    };
                    spans.push((begin, begin.checked_add(length)?, id, peers));
                }
                spans.sort();
                for (start, end, id, peers) in spans.into_iter().rev() {
                    let (r, i) = locate(&id)?;
                    let before = self.rows[r].clips[i].clone();
                    let after = before.stretched(start, end).ok_or(BridgeCutResult::Limit)?;
                    self.place_stretch((r, i), after.clone(), ripple)?;
                    for peer in peers {
                        let (r, i) = locate(&peer)?;
                        let mut mate = self.rows[r].clips[i].clone();
                        mate.follow_timing(&before, &after)
                            .ok_or(BridgeCutResult::Limit)?;
                        self.place_stretch((r, i), mate, ripple)?;
                    }
                    if ripple {
                        self.ripple(before.place_end(), end.checked_sub(before.place_end())?)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn place_stretch(&mut self, (r, i): (usize, usize), next: Clip, ripple: bool) -> Cut {
        let row = &mut self.rows[r];
        let old = &row.clips[i];
        if next.place_start.is_negative() {
            return Err(BridgeCutResult::BeforeStart.into());
        }
        if !ripple
            && !row.audio_only
            && row.clips.iter().any(|o| {
                o.id != old.id
                    && covers(o, next.place_start, next.place_end())
                    && !covers(o, old.place_start, old.place_end())
            })
        {
            return Err(BridgeCutResult::Overlap.into());
        }
        row.exclude_from_ripple = false;
        row.clips[i] = next;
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

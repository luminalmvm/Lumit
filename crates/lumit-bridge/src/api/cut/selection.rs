use super::*;
use crate::api::effect::BridgeScalar;

#[frb(non_opaque)]
pub struct BridgeClipCurve {
    pub clip: Uuid,
    pub value: BridgeScalar,
}

#[frb(non_opaque)]
pub enum BridgeSelectionEdit {
    Label {
        clips: Vec<Uuid>,
        label: Option<u8>,
    },
    AudioEffect {
        clips: Vec<Uuid>,
        name: String,
    },
    Takes {
        clip: Uuid,
        footage: Vec<FootageReference>,
    },
    Place {
        footage: Vec<FootageReference>,
        target: Option<LayerReference>,
        at_frame: i64,
        across: bool,
        sound_only: bool,
        linked: bool,
        arrival: BridgeStreamsArrival,
    },
    Fade {
        clips: Vec<Uuid>,
        end_edge: bool,
        frames: i64,
    },
    Transition {
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        linked: bool,
    },
    TransitionAt {
        layers: Vec<Uuid>,
        frame: i64,
        frames: i64,
        kind: Option<String>,
        linked: bool,
    },
    TransitionKind {
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        kind: Option<String>,
        look: Option<u32>,
        linked: bool,
    },
    FadeCurve {
        clip: Uuid,
        into: bool,
        linked: bool,
        outgoing: Option<crate::api::layer::BridgeClipFadeShape>,
        incoming: Option<crate::api::layer::BridgeClipFadeShape>,
    },
    Move {
        clips: Vec<Uuid>,
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        linked: bool,
        copy: bool,
        how: BridgeCutMove,
    },
    Trim {
        clip: Uuid,
        start_frame: i64,
        end_frame: i64,
        ripple: bool,
        linked: bool,
        overlap: bool,
        transition: Option<String>,
    },
    Roll {
        clip: Uuid,
        end_edge: bool,
        to_frame: i64,
        linked: bool,
    },
    Slip {
        clip: Uuid,
        by_frames: i64,
        linked: bool,
    },
    Slide {
        clip: Uuid,
        by_frames: i64,
        linked: bool,
    },
    Link {
        clips: Vec<Uuid>,
        linked: bool,
    },
    Delete {
        clips: Vec<Uuid>,
        ripple: bool,
        linked: bool,
    },
    Razor {
        layers: Vec<LayerReference>,
        at_frame: i64,
        linked: bool,
    },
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
        #[cfg(feature = "media")]
        let audio = matches!(&action, BridgeSelectionEdit::AudioEffect { .. });
        let result =
            outcome(Edit::open(self).and_then(|edit| edit.propose(action, revision)?.commit()))?;
        #[cfg(feature = "media")]
        if audio && result.result == BridgeCutResult::Done {
            if let Ok(doc) = self.document() {
                crate::audio::refresh_effect_mix(doc);
            }
        }
        Ok(result)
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

struct Resolved {
    targets: Vec<(Uuid, Vec<Uuid>)>,
    locations: std::collections::HashMap<Uuid, (usize, usize)>,
}

impl Resolved {
    fn locate(&self, id: &Uuid) -> Result<(usize, usize), BridgeCutResult> {
        self.locations
            .get(id)
            .copied()
            .ok_or(BridgeCutResult::Stale)
    }
}

impl Edit<'_> {
    pub(super) fn propose(
        mut self,
        action: BridgeSelectionEdit,
        revision: Option<u64>,
    ) -> Cut<Self> {
        if revision.is_some_and(|r| r != self.revision) {
            return Err(BridgeCutResult::Stale.into());
        }
        self.apply_selection(action)?;
        Ok(self)
    }

    fn resolve(&self, requested: &[Uuid], linked: bool) -> Cut<Resolved> {
        if requested.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let targets = if linked {
            sequence::selection::components(self.rows.iter().flat_map(|row| &row.clips), requested)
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
        Ok(Resolved { targets, locations })
    }

    fn apply_selection(&mut self, action: BridgeSelectionEdit) -> Cut {
        use BridgeSelectionEdit::*;
        match action {
            Label { clips, label } => {
                let selected = self.resolve(&clips, false)?;
                for (r, c) in selected.locations.into_values() {
                    self.rows[r].clips[c].label = label;
                }
            }
            AudioEffect { clips, name } => {
                let selected = self.resolve(&clips, false)?;
                if !lumit_core::fx::builtins::is_audio_effect(&name) {
                    return Err(BridgeCutResult::WrongLayer.into());
                }
                let doc = self.base.as_ref().ok_or(BridgeError::ReadFailed)?;
                for clip in clips {
                    let (r, _) = selected.locate(&clip)?;
                    if !self.rows[r].audio_only {
                        return Err(BridgeCutResult::WrongLayer.into());
                    }
                    let layer =
                        LayerReference::new(self.of.project_id(), self.comp.id, self.rows[r].id);
                    let instance = layer.fresh_clip_effect(clip, &name)?;
                    let home = crate::api::layer::InstanceHome::Clip(clip);
                    if let Some((op, _)) = layer.stack_op(doc, home, |list| {
                        list.push(instance);
                        Ok(())
                    })? {
                        self.first.push(op);
                    }
                }
            }
            Takes { clip, footage } => {
                if footage.is_empty() {
                    return Err(BridgeCutResult::Nothing.into());
                }
                for item in footage {
                    self.add_take(clip, &item)?;
                }
            }
            Place {
                footage,
                target,
                at_frame,
                across,
                sound_only,
                linked,
                arrival,
            } => {
                self.place_selection(
                    &footage, target, at_frame, across, sound_only, linked, arrival,
                )?;
            }
            Fade {
                clips,
                end_edge,
                frames,
            } => self.fade_ends(&clips, end_edge, frames)?,
            Transition {
                clip,
                end_edge,
                frames,
                linked,
            } => self.transition(clip, end_edge, frames, linked)?,
            TransitionAt {
                layers,
                frame,
                frames,
                kind,
                linked,
            } => self.transition_at(&layers, frame, frames, kind.as_deref(), linked)?,
            TransitionKind {
                clip,
                end_edge,
                frames,
                kind,
                look,
                linked,
            } => self.set_transition(clip, end_edge, frames, kind.as_deref(), look, linked)?,
            FadeCurve {
                clip,
                into,
                linked,
                outgoing,
                incoming,
            } => self.curve(
                clip,
                into,
                linked,
                outgoing.map(Into::into),
                incoming.map(Into::into),
            )?,
            Move {
                clips,
                grabbed,
                by_frames,
                target,
                linked,
                copy,
                how,
            } => self.move_by(&clips, grabbed, by_frames, target, linked, copy, how)?,
            Trim {
                clip,
                start_frame,
                end_frame,
                ripple,
                linked,
                overlap,
                transition,
            } => self.trim(
                clip,
                start_frame,
                end_frame,
                ripple,
                linked,
                overlap,
                transition,
            )?,
            Roll {
                clip,
                end_edge,
                to_frame,
                linked,
            } => self.roll(clip, end_edge, to_frame, linked)?,
            Slip {
                clip,
                by_frames,
                linked,
            } => self.slip(clip, by_frames, linked)?,
            Slide {
                clip,
                by_frames,
                linked,
            } => self.slide(clip, by_frames, linked)?,
            Delete {
                clips,
                ripple,
                linked,
            } => self.delete(&clips, ripple, linked)?,
            Link { clips, linked } => self.set_link(&clips, linked)?,
            Razor {
                layers,
                at_frame,
                linked,
            } => self.razor_at(&layers, at_frame, linked)?,
            Replace {
                clip,
                footage,
                source_in,
                linked,
            } => {
                let selected = self.resolve(&[clip], linked)?;
                let focus = selected.locate(&clip)?;
                let mut ordered: Vec<_> = selected.locations.into_values().collect();
                ordered.sort_unstable();
                self.replace(
                    focus,
                    &ordered,
                    footage,
                    super::place::Arrival::Replace(Rational::new(source_in.num, source_in.den)?),
                )?;
            }
            MakeIndependent { clip } => {
                self.resolve(&[clip], false)?;
                self.copy_placement(clip)?;
            }
            Group { join, clips } => {
                let locations = self.resolve(&clips, false)?.locations;
                if join && clips.len() < 2 {
                    return Err(BridgeCutResult::Nothing.into());
                }
                let group = join.then(Uuid::now_v7);
                for (r, i) in locations.into_values() {
                    self.rows[r].clips[i].group = group;
                }
            }
            Blend { index, clips } => {
                let locations = self.resolve(&clips, false)?.locations;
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
                clips,
                percent,
                keep_direction,
                linked,
            } => {
                let selected = self.resolve(&clips, linked)?;
                let rate =
                    |percent: f64| Rational::from_f64_on_grid(percent / 100., Rational::FLICK_DEN);
                let (forward, reverse) = (rate(percent)?, rate(-percent.abs())?);
                for (id, peers) in &selected.targets {
                    self.retime_selected(selected.locate(id)?, peers, &selected, |clip| {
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
            Curves { curves, linked } => {
                let ids: Vec<_> = curves.iter().map(|c| c.clip).collect();
                let selected = self.resolve(&ids, linked)?;
                let mut values: std::collections::HashMap<_, _> = curves
                    .into_iter()
                    .map(|curve| (curve.clip, curve.value))
                    .collect();
                for (id, peers) in &selected.targets {
                    let value = values.remove(id).ok_or(BridgeCutResult::Stale)?;
                    self.retime_selected(selected.locate(id)?, peers, &selected, |clip| {
                        crate::editorial_placement::edit_retime(clip, value)?;
                        Ok(())
                    })?;
                }
            }
            Stretch {
                clips,
                frames,
                from_start,
                ripple,
                linked,
            } => {
                let selected = self.resolve(&clips, linked)?;
                if frames <= 0 {
                    return Err(BridgeCutResult::Limit.into());
                }
                let (r, i) = selected.locate(clips.first().ok_or(BridgeCutResult::Nothing)?)?;
                let factor = self
                    .time(frames)?
                    .checked_div(self.rows[r].clips[i].place_duration)?;
                let rate = self.comp.frame_rate;
                let mut spans = Vec::new();
                for (id, peers) in &selected.targets {
                    let (r, i) = selected.locate(id)?;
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
                    let (r, i) = selected.locate(id)?;
                    let before = self.rows[r].clips[i].clone();
                    let after = before.stretched(start, end).ok_or(BridgeCutResult::Limit)?;
                    self.place_stretch((r, i), after.clone(), ripple)?;
                    for peer in peers {
                        let (r, i) = selected.locate(peer)?;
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
        peers: &[Uuid],
        selected: &Resolved,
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
                let (r, i) = selected.locate(id)?;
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

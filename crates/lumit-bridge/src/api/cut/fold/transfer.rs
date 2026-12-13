use super::*;
use lumit_core::model::Document;
use lumit_core::sequence::ownership::{contains_source, count_uses};

type Steps = Result<Vec<Op>, BridgeFoldIssue>;

fn transparent_placement(wrapper: &Clip) -> bool {
    wrapper.retime.is_none()
        && wrapper.angle.is_none()
        && wrapper.takes.is_empty()
        && wrapper.inputs.is_none()
        && wrapper.effects.is_empty()
        && wrapper.transition.is_none()
        && wrapper.opacity == 1.0
        && wrapper.gain_db == 0.0
        && wrapper.blend.is_none()
        && !wrapper.linked_by_user
        && wrapper.group.is_none()
}

fn silent_source(doc: &Document, clip: &Clip) -> bool {
    if !clip.audible {
        return true;
    }
    if clip
        .effects
        .iter()
        .any(|fx| crate::api::effect::is_audio_effect(&fx.effect.match_name))
    {
        return false;
    }
    match clip.source {
        ClipSource::Solid(_) => true,
        ClipSource::Adjustment => false,
        ClipSource::Footage(_) => false,
        ClipSource::Comp(id) => doc.comp(id).is_some_and(|c| {
            c.graph.is_none()
                && c.groups.iter().all(|g| g.effects.is_empty())
                && c.layers.iter().all(|l| {
                    matches!(
                        l.kind,
                        LayerKind::Solid { .. } | LayerKind::Text { .. } | LayerKind::Shape { .. }
                    ) && l.effects.is_empty()
                        && l.graph.is_empty()
                })
        }),
    }
}

fn visible_during(
    edit: &Edit<'_>,
    layer: &Layer,
    from: Rational,
    to: Rational,
    clips: &HashSet<Uuid>,
) -> bool {
    if layer.audio_only
        || !layer.switches.visible
        || layer.in_point.0 >= to
        || layer.out_point.0 <= from
    {
        return false;
    }
    match edit.rows.iter().find(|r| r.id == layer.id) {
        Some(r) => r
            .clips
            .iter()
            .any(|c| !clips.contains(&c.id) && covers(c, from, to)),
        None => true,
    }
}

struct Crossing<'a> {
    doc: &'a Document,
    source: &'a Edit<'a>,
    target: &'a Composition,
    selected: HashSet<Uuid>,
    native: HashSet<Uuid>,
    into: bool,
    wrap_row: usize,
    wrapper: &'a Clip,
    sound: Option<&'a Clip>,
    delta: Rational,
}

fn contains(wrapper: &Clip, from: Rational, to: Rational) -> Result<(), BridgeFoldIssue> {
    use BridgeFoldIssue::{OccurrenceTiming, PlacementEffects};
    if from < wrapper.place_start || to > wrapper.place_end() {
        return Err(OccurrenceTiming);
    }
    let head = wrapper
        .place_start
        .checked_add(wrapper.fade_in.seconds)
        .map_err(|_| OccurrenceTiming)?;
    let tail = wrapper
        .place_end()
        .checked_sub(wrapper.fade_out.seconds)
        .map_err(|_| OccurrenceTiming)?;
    if from < head || to > tail {
        return Err(PlacementEffects);
    }
    Ok(())
}

fn sound_placement<'a>(
    parent: &'a Edit<'_>,
    wrapper: &'a Clip,
    owner: &Layer,
) -> Result<Option<&'a Clip>, BridgeFoldIssue> {
    use BridgeFoldIssue::{OccurrenceTiming, PlacementEffects, SoundRouting};
    if wrapper.audible && owner.switches.audible {
        return Ok(Some(wrapper));
    }
    let mut matched = parent
        .rows
        .iter()
        .filter(|row| row.audio_only)
        .flat_map(|row| {
            row.clips
                .iter()
                .filter(|c| wrapper.shares_placement(c))
                .map(move |clip| (row, clip))
        });
    let Some((row, sound)) = matched.next() else {
        return Ok(None);
    };
    let layer = parent
        .comp
        .layers
        .iter()
        .find(|l| l.id == row.id)
        .ok_or(SoundRouting)?;
    if matched.next().is_some()
        || !sound.audible
        || !layer.switches.audible
        || !unprocessed_sound(layer)
    {
        return Err(SoundRouting);
    }
    if !transparent_placement(sound)
        || row.clips.iter().any(|c| {
            c.id != sound.id && c.audible && covers(c, sound.place_start, sound.place_end())
        })
    {
        return Err(PlacementEffects);
    }
    if sound
        .source_out
        .checked_sub(sound.source_in)
        .map_err(|_| OccurrenceTiming)?
        != sound.place_duration
        || sound
            .source_in
            .checked_sub(sound.place_start)
            .map_err(|_| OccurrenceTiming)?
            != wrapper
                .source_in
                .checked_sub(wrapper.place_start)
                .map_err(|_| OccurrenceTiming)?
    {
        return Err(OccurrenceTiming);
    }
    Ok(Some(sound))
}

impl Crossing<'_> {
    fn parent(&self, t: Rational) -> Result<Rational, BridgeFoldIssue> {
        if self.into {
            Ok(t)
        } else {
            self.shift(t)
        }
    }

    fn shift(&self, t: Rational) -> Result<Rational, BridgeFoldIssue> {
        t.checked_add(self.delta)
            .map_err(|_| BridgeFoldIssue::OccurrenceTiming)
    }

    fn move_layer(&self, layer: &Layer) -> Result<Layer, BridgeFoldIssue> {
        let mut out = layer.clone();
        out.in_point = CompTime(self.shift(layer.in_point.0)?);
        out.out_point = CompTime(self.shift(layer.out_point.0)?);
        out.start_offset = CompTime(self.shift(layer.start_offset.0)?);
        Ok(out)
    }

    fn ops(&self) -> Steps {
        use BridgeFoldIssue::{LayerLink, LayerOrder, OccurrenceTiming, PlacementEffects};
        let edit = self.source;
        let comp = &edit.comp;
        let rows: HashSet<_> = edit
            .rows
            .iter()
            .filter(|r| r.clips.iter().any(|c| self.selected.contains(&c.id)))
            .map(|r| r.id)
            .chain(self.native.iter().copied())
            .collect();
        let mut span: Option<(Rational, Rational)> = None;
        let mut include = |start: Rational, end: Rational| {
            span = Some(span.map_or((start, end), |(lo, hi)| (lo.min(start), hi.max(end))));
        };
        for layer in comp.layers.iter().filter(|l| self.native.contains(&l.id)) {
            let (start, end) = (layer.in_point.0, layer.out_point.0);
            contains(self.wrapper, self.parent(start)?, self.parent(end)?)?;
            include(start, end);
        }
        for row in &edit.rows {
            for c in row.clips.iter().filter(|c| self.selected.contains(&c.id)) {
                let (start, end) = (c.place_start, c.place_end());
                include(start, end);
                if !row.audio_only {
                    contains(self.wrapper, self.parent(start)?, self.parent(end)?)?;
                }
                if !silent_source(self.doc, c) {
                    let sound = self.sound.ok_or(BridgeFoldIssue::SoundRouting)?;
                    contains(sound, self.parent(start)?, self.parent(end)?)?;
                }
            }
        }
        let (from, to) = span.ok_or(OccurrenceTiming)?;
        if let Some(issue) =
            boundary::issue(edit, self.doc, &self.selected, &rows, from..to, false, None)
        {
            return Err(issue);
        }
        let bindings: HashSet<_> = edit
            .rows
            .iter()
            .flat_map(|r| &r.clips)
            .filter(|c| self.selected.contains(&c.id))
            .flat_map(|c| c.link.into_iter().chain(c.group))
            .collect();
        if edit
            .rows
            .iter()
            .flat_map(|r| &r.clips)
            .filter(|c| !self.selected.contains(&c.id))
            .any(|c| {
                c.link
                    .into_iter()
                    .chain(c.group)
                    .any(|id| bindings.contains(&id))
            })
        {
            return Err(LayerLink);
        }
        let mut ops = Vec::new();
        let mut moved = Vec::new();
        for (index, layer) in comp.layers.iter().enumerate() {
            if !rows.contains(&layer.id) {
                continue;
            }
            if !layer.audio_only {
                let between = if self.into {
                    if index >= self.wrap_row {
                        return Err(LayerOrder);
                    }
                    &comp.layers[index + 1..self.wrap_row]
                } else {
                    &comp.layers[..index]
                };
                if between.iter().any(|l| {
                    !self.native.contains(&l.id)
                        && visible_during(edit, l, from, to, &self.selected)
                }) {
                    return Err(LayerOrder);
                }
            }
            let native = self
                .doc
                .comp(comp.id)
                .and_then(|c| c.layers.get(index))
                .filter(|l| l.id == layer.id)
                .ok_or(LayerLink)?;
            if !matches!(native.kind, LayerKind::Sequence { .. }) {
                if matches!(native.kind,LayerKind::Precomp {comp: id} if contains_source(self.doc,id,self.target.id))
                {
                    return Err(LayerLink);
                }
                moved.push(self.move_layer(native)?);
                ops.push(Op::RemoveLayer {
                    comp: comp.id,
                    layer: layer.id,
                });
                continue;
            }
            let LayerKind::Sequence { clips } = &layer.kind else {
                return Err(LayerLink);
            };
            let (take, stay): (Vec<_>, Vec<_>) = clips
                .iter()
                .cloned()
                .partition(|c| self.selected.contains(&c.id));
            if take.iter().any(|c| matches!(c.source, ClipSource::Comp(id) if contains_source(self.doc, id, self.target.id))) {return Err(LayerLink);}
            if take.iter().any(|c| {
                c.blend
                    .is_some_and(|b| b != lumit_core::model::BlendMode::Normal)
            }) {
                return Err(LayerOrder);
            }
            let mut out = layer.clone();
            if stay.is_empty() {
                ops.push(Op::RemoveLayer {
                    comp: comp.id,
                    layer: layer.id,
                });
            } else {
                if !plain_row(layer, comp)
                    || !layer.markers.is_empty()
                    || layer.grade_versions.is_some()
                    || !layer.extra.is_empty()
                {
                    return Err(PlacementEffects);
                }
                out.id = Uuid::now_v7();
                let layer_ref = LayerReference::new(edit.of.project_id(), comp.id, layer.id);
                ops.extend(
                    layer_ref
                        .clip_ops(stay, layer.start_offset)
                        .map_err(|_| OccurrenceTiming)?,
                );
            }
            let offset = self.shift(layer.start_offset.0)?;
            let (lo, hi) = sequence::clips_span(&take).ok_or(OccurrenceTiming)?;
            out.in_point = CompTime(lo.checked_add(offset).map_err(|_| OccurrenceTiming)?);
            out.out_point = CompTime(hi.checked_add(offset).map_err(|_| OccurrenceTiming)?);
            out.start_offset = CompTime(offset);
            out.kind = LayerKind::Sequence { clips: take.into() };
            moved.push(out);
        }
        let at = if self.into { 0 } else { self.wrap_row };
        let carried: HashSet<_> = moved.iter().map(|l| l.id).collect();
        let mut groups = Vec::new();
        for group in comp
            .groups
            .iter()
            .filter(|g| g.members.iter().any(|id| carried.contains(id)))
        {
            if !group.members.iter().all(|id| carried.contains(id)) {
                return Err(BridgeFoldIssue::Group);
            }
            groups.push(Op::UngroupLayers {
                comp: comp.id,
                group: group.id,
            });
        }
        if at > 0
            && self.target.groups.iter().any(|g| {
                g.members.contains(&self.target.layers[at - 1].id)
                    && g.members.contains(&self.target.layers[at].id)
            })
        {
            return Err(BridgeFoldIssue::Group);
        }
        groups.append(&mut ops);
        let mut ops = groups;
        for (i, layer) in moved.into_iter().enumerate() {
            ops.push(Op::AddLayer {
                comp: self.target.id,
                index: at + i,
                layer: Box::new(layer),
            });
        }
        for (i, group) in comp
            .groups
            .iter()
            .filter(|g| g.members.iter().any(|id| carried.contains(id)))
            .enumerate()
        {
            ops.push(Op::GroupLayers {
                comp: self.target.id,
                index: self.target.groups.len() + i,
                group: Box::new(group.clone()),
            });
        }
        Ok(ops)
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn composition_use_count(&self) -> Result<u32, BridgeError> {
        Ok(count_uses(
            self.document()?.as_ref(),
            self.id(),
            false,
            u32::MAX,
        ))
    }

    #[frb(sync)]
    pub fn cut_move_across_composition(
        &self,
        occurrence: Uuid,
        clips: Vec<Uuid>,
        layers: Option<Vec<Uuid>>,
        into: bool,
        linked: bool,
        frame: i64,
    ) -> Result<BridgeCompositionEdit, BridgeError> {
        let mut outcome = BridgeCompositionEdit {
            composition: None,
            issue: None,
            frame: None,
            result: BridgeCutResult::Nothing,
        };
        let doc = self.document()?;
        let source = doc.comp(self.id()).ok_or(BridgeError::InvalidComp)?;
        let edit = Edit::from_comp(self, source.clone());
        let result = edit.and_then(|parent| {
            let (r, c) = parent.find(occurrence)?;
            let focus = &parent.rows[r].clips[c];
            let (r, wrapper) = if parent.rows[r].audio_only {
                parent
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| !r.audio_only)
                    .find_map(|(i, row)| {
                        row.clips
                            .iter()
                            .find(|clip| focus.shares_placement(clip))
                            .map(|clip| (i, clip))
                    })
                    .ok_or(BridgeCutResult::WrongLayer)?
            } else {
                (r, focus)
            };
            let ClipSource::Comp(id) = wrapper.source else {
                return Err(BridgeCutResult::WrongLayer.into());
            };
            let inner = doc.comp(id).ok_or(BridgeError::InvalidComp)?;
            let rank = parent
                .comp
                .layers
                .iter()
                .position(|l| l.id == parent.rows[r].id)
                .ok_or(BridgeError::InvalidLayer)?;
            let layer = &parent.comp.layers[rank];
            if layer.switches.locked {
                return Err(BridgeCutResult::Locked.into());
            }
            let length = wrapper.source_out.checked_sub(wrapper.source_in)?;
            let issue = if !transparent_placement(wrapper)
                || !unprocessed_row(layer, &parent.comp)
                || inner.graph.is_some()
                || inner.is_multicam()
                || inner.is_template()
                || inner.width != parent.comp.width
                || inner.height != parent.comp.height
                || parent
                    .comp
                    .layers
                    .iter()
                    .chain(&inner.layers)
                    .any(|l| l.switches.solo)
                || parent
                    .comp
                    .groups
                    .iter()
                    .any(|g| g.members.contains(&layer.id) && !g.effects.is_empty())
                || parent.rows[r].clips.iter().any(|c| {
                    c.id != wrapper.id && covers(c, wrapper.place_start, wrapper.place_end())
                }) {
                Some(BridgeFoldIssue::PlacementEffects)
            } else if length != wrapper.place_duration || inner.frame_rate != parent.comp.frame_rate
            {
                Some(BridgeFoldIssue::OccurrenceTiming)
            } else if count_uses(&doc, id, true, 2) >= 2 {
                Some(BridgeFoldIssue::SharedSource)
            } else {
                None
            };
            if let Some(why) = issue {
                outcome.issue = Some(why);
                return Err(BridgeCutResult::Nothing.into());
            }
            let child_ref = CompositionReference::new(self.project_id(), id);
            let child = Edit::from_comp(&child_ref, inner.clone())?;
            let (source, target, from, to, delta) = if into {
                (
                    &parent,
                    &child,
                    wrapper.place_start,
                    wrapper.place_end(),
                    wrapper.source_in.checked_sub(wrapper.place_start)?,
                )
            } else {
                (
                    &child,
                    &parent,
                    wrapper.source_in,
                    wrapper.source_out,
                    wrapper.place_start.checked_sub(wrapper.source_in)?,
                )
            };
            let mut picked = clips;
            let mut native = HashSet::new();
            for id in layers.into_iter().flatten() {
                let row = source
                    .comp
                    .layers
                    .iter()
                    .find(|l| l.id == id)
                    .ok_or(BridgeCutResult::Stale)?;
                if row.switches.locked {
                    return Err(BridgeCutResult::Locked.into());
                }
                match &row.kind {
                    LayerKind::Text { .. } | LayerKind::Shape { .. } | LayerKind::Null
                        if !row.audio_only =>
                    {
                        native.insert(id);
                    }
                    LayerKind::Sequence { clips } if !clips.is_empty() => {
                        picked.extend(clips.iter().map(|c| c.id))
                    }
                    _ => return Err(BridgeCutResult::WrongLayer.into()),
                }
            }
            let selected: HashSet<_> = source.chosen(&picked, linked)?.into_iter().collect();
            let mut needs_sound = false;
            for row in &source.rows {
                for clip in row.clips.iter().filter(|c| selected.contains(&c.id)) {
                    if wrapper.shares_placement(clip) {
                        return Err(BridgeCutResult::WrongLayer.into());
                    }
                    needs_sound |= !silent_source(&doc, clip);
                }
            }
            let sound = if needs_sound {
                let sound = match sound_placement(&parent, wrapper, layer) {
                    Ok(found) => found,
                    Err(why) => {
                        outcome.issue = Some(why);
                        return Err(BridgeCutResult::Nothing.into());
                    }
                };
                if let Some(component) = sound {
                    let (i, _) = parent.find(component.id)?;
                    if parent.rows[i].locked {
                        return Err(BridgeCutResult::Locked.into());
                    }
                }
                sound
            } else {
                None
            };
            let cross = Crossing {
                doc: &doc,
                source,
                target: &target.comp,
                selected,
                native,
                into,
                wrap_row: rank,
                wrapper,
                sound,
                delta,
            };
            let ops = match cross.ops() {
                Ok(ops) => ops,
                Err(why) => {
                    outcome.issue = Some(why);
                    return Err(BridgeCutResult::Nothing.into());
                }
            };
            let current = source.comp.frame_rate.time_of_frame(frame)?.0;
            let at = current.max(from).min(to).checked_add(delta)?;
            let rate = target.comp.frame_rate;
            let last = rate
                .frame_at(CompTime(target.comp.duration.0))
                .saturating_sub(1)
                .max(0);
            let frame = rate.frame_at(CompTime(at)).clamp(0, last);
            let handle = self.project()?;
            let project = handle.write().map_err(|_| BridgeError::WriteFailed)?;
            if !project
                .store
                .commit_if_current(&doc, Op::Batch { ops })
                .map_err(BridgeError::OpError)?
            {
                return Err(BridgeCutResult::Stale.into());
            }
            drop(project);
            outcome.frame = Some(frame);
            outcome.composition =
                Some(CompositionReference::new(self.project_id(), target.comp.id));
            Ok(())
        });
        outcome.result = match result {
            Ok(()) => BridgeCutResult::Done,
            Err(Stop::Refused(result)) => result,
            Err(Stop::Locked(_)) => BridgeCutResult::Locked,
            Err(Stop::Failed(error)) => return Err(error),
        };
        Ok(outcome)
    }
}

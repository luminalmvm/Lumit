use super::*;

impl<'a> Edit<'a> {
    pub(super) fn time(&self, frame: i64) -> Cut<Rational> {
        Ok(self.comp.frame_rate.time_of_frame(frame)?.0)
    }

    fn carried_to(&self, edge: Rational, frame: i64) -> Cut<Rational> {
        if self.comp.frame_rate.frame_at(CompTime(edge)) == frame {
            return Ok(Rational::ZERO);
        }
        Ok(self.time(frame)?.checked_sub(edge)?)
    }

    pub(super) fn frame_up(&self, time: Rational) -> Cut<i64> {
        let frame = self.comp.frame_rate.frame_at(CompTime(time));
        Ok(frame + i64::from(self.time(frame)? < time))
    }

    fn source_span(&self, clip: &Clip) -> Cut<sequence::placement::SourceSpan> {
        let project = self.of.project()?;
        Ok(crate::editorial_placement::sources::edit_span(
            &project,
            self.base.as_ref(),
            clip.source,
        )?)
    }

    pub(super) fn room(&self, clip: &Clip, at_start: bool) -> Cut<Option<Rational>> {
        Ok(self.source_span(clip)?.room(clip, at_start))
    }

    fn check_trim(&self, clip: &Clip, start: Rational, end: Rational) -> Cut {
        if (start.is_negative() || end > Rational::ZERO)
            && !self.source_span(clip)?.permits_trim(clip, start, end)
        {
            return Err(BridgeCutResult::Limit.into());
        }
        Ok(())
    }

    pub(super) fn row_of(&self, layer: Uuid) -> Option<usize> {
        self.rows.iter().position(|r| r.id == layer)
    }

    pub(super) fn find(&self, clip: Uuid) -> Cut<(usize, usize)> {
        self.rows
            .iter()
            .enumerate()
            .find_map(|(r, row)| Some((r, row.clips.iter().position(|c| c.id == clip)?)))
            .ok_or(Stop::Failed(BridgeError::InvalidLayer))
    }

    pub(super) fn with_linked(&self, clips: &[Uuid], linked: bool) -> Cut<Vec<Uuid>> {
        sequence::selection::resolve(self.rows.iter().flat_map(|r| &r.clips), clips, linked)
            .ok_or(Stop::Refused(BridgeCutResult::Stale))
    }

    pub(super) fn chosen(&self, clips: &[Uuid], linked: bool) -> Cut<Vec<Uuid>> {
        let ids = self.with_linked(clips, linked)?;
        let mut locked = self.rows.iter().filter(|row| row.locked);
        let picked: std::collections::HashSet<_> = ids.iter().copied().collect();
        if let Some(row) = locked.find(|row| row.clips.iter().any(|c| picked.contains(&c.id))) {
            return Err(Stop::Locked(row.id));
        }
        Ok(ids)
    }

    pub(super) fn add_row(
        &mut self,
        name: Option<String>,
        audio_only: bool,
        w: f64,
        h: f64,
    ) -> usize {
        let mut layer = crate::edits::base_layer(
            name.unwrap_or_else(|| self.row_name(audio_only)),
            LayerKind::Sequence {
                clips: Default::default(),
            },
            self.comp.duration.0,
            crate::edits::centred_transform(w, h, self.comp.width, self.comp.height),
        );
        layer.audio_only = audio_only;

        if audio_only {
            layer.label = 1;
        }

        crate::edits::solo_on_arrival(&mut layer, self.comp.layers.iter());
        self.rows.push(Row {
            id: layer.id,
            audio_only,
            locked: false,
            exclude_from_ripple: false,
            audible: true,
            offset: Rational::ZERO,
            clips: Default::default(),
            fresh: Some(layer),

            at: if audio_only {
                self.comp.layers.len()
            } else {
                0
            },
            under: None,
        });
        self.rows.len() - 1
    }

    pub(super) fn land(&mut self, clips: Vec<(usize, Clip)>, overlap: bool) -> Cut {
        for (landing, clip) in &clips {
            let row = &mut self.rows[*landing];
            if overlap && row.audio_only {
                continue;
            }
            if overlap {
                let (start, end) = (clip.place_start, clip.place_end());
                let met: Vec<&Clip> = row.clips.iter().filter(|o| covers(o, start, end)).collect();
                let crossing = |o: &&Clip| {
                    (o.place_start < start && o.place_end() < end)
                        || (start < o.place_start && end < o.place_end())
                };
                let crowded = met.iter().enumerate().any(|(i, a)| {
                    met[i + 1..]
                        .iter()
                        .any(|b| covers(a, b.place_start, b.place_end()))
                });

                if (met.is_empty()
                    || (clip.source != ClipSource::Adjustment
                        && met
                            .iter()
                            .all(|other| other.source != ClipSource::Adjustment)))
                    && met.iter().all(crossing)
                    && met.len() <= 2
                    && !crowded
                {
                    continue;
                }
            }
            row.clips.push(clip.clone());
            row.clips = self.divisions.overwrite(&row.clips, clip.id).into();
            row.clips.retain(|c| c.id != clip.id);
        }
        for (landing, clip) in clips {
            self.rows[landing].clips.push(clip);
        }
        Ok(())
    }

    pub(super) fn under_razor(&self, rows: &[usize], at: Rational) -> Vec<Uuid> {
        let inside = |c: &Clip| c.place_start < at && at < c.place_end();
        let under = rows
            .iter()
            .flat_map(|r| &self.rows[*r].clips)
            .filter(|c| inside(c));
        under.map(|c| c.id).collect()
    }

    pub(super) fn razor(&mut self, rows: &[usize], at: Rational, linked: bool) -> Cut<usize> {
        let cut = self.chosen(&self.under_razor(rows, at), linked)?;
        let cut: std::collections::HashSet<_> = cut.into_iter().collect();
        Ok(self.cut_picked(at, |_, clip| cut.contains(&clip.id))?.len())
    }

    pub(super) fn cut_picked(
        &mut self,
        at: Rational,
        picks: impl Fn(usize, &Clip) -> bool,
    ) -> Cut<Vec<sequence::ownership::Division>> {
        self.divisions
            .split_at(&mut self.rows, |r, c| picks(r, c).then_some(at))
            .ok_or(BridgeCutResult::Uncuttable.into())
    }

    pub(super) fn hear(&mut self, r: usize) {
        let row = &mut self.rows[r];
        if row.audio_only || row.audible {
            return;
        }
        row.audible = true;
        for clip in &mut row.clips {
            clip.audible = false;
        }
    }

    pub(super) fn kinds_of(&self, item: Uuid) -> Cut<(bool, bool)> {
        let proj = self.of.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = self.base.clone().unwrap_or_else(|| state.store.snapshot());
        let file = state.path.clone();
        drop(state);
        Ok(match doc.item(item) {
            Some(ProjectItem::Footage(f)) => {
                let source = Source::footage(file.as_deref(), f);
                (source.picture(), source.sound())
            }
            _ => (false, false),
        })
    }

    pub(super) fn detach(mut self, clips: &[Uuid]) -> Cut {
        let mut detached = false;
        for id in clips {
            let (r, c) = self.find(*id)?;
            let row = &self.rows[r];
            let clip = row.clips[c].clone();
            if row.audio_only || !row.audible || !clip.audible || clip.retime.is_some() {
                continue;
            }
            let ClipSource::Footage(item) = clip.source else {
                continue;
            };
            if self.kinds_of(item)? != (true, true) {
                continue;
            }
            if row.locked {
                return Err(BridgeCutResult::Locked.into());
            }
            let source = self
                .comp
                .layers
                .iter()
                .find(|l| l.id == row.id)
                .ok_or(BridgeError::InvalidLayer)?;
            let name = self.row_name(true);
            let sound = self.rows[r].clips[c].detach_audio();
            sequence::edit::streams::land(&self.comp, &mut self.rows, source, sound, &name)?;
            detached = true;
        }
        if !detached {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    pub(super) fn attach(mut self, clips: &[Uuid]) -> Cut {
        let mut attached = false;
        let protected = sequence::edit::streams::referenced(&self.comp);
        for id in clips {
            let (r, c) = self.find(*id)?;
            let picture = self.rows[r].clips[c].clone();
            if self.rows[r].audio_only || (self.rows[r].audible && picture.audible) {
                continue;
            }
            let beside = |other: &&Clip| picture.same_stretch(other);
            let mut places: Vec<u32> = Vec::new();
            let mut effects = Vec::new();
            let mut gain: Option<lumit_core::anim::Property> = None;
            let mut gone: Vec<Uuid> = Vec::new();
            for row in self.rows.iter().filter(|row| row.audio_only && !row.locked) {
                for other in row.clips.iter().filter(beside) {
                    if protected.contains(&row.id) || protected.contains(&other.id) {
                        return Err(BridgeCutResult::Nothing.into());
                    }
                    places.extend_from_slice(other.audio_streams.places());
                    effects.extend(other.effects.iter().cloned());
                    gain.get_or_insert_with(|| other.gain_db.clone());
                    gone.push(other.id);
                }
            }
            if gone.is_empty() {
                continue;
            }
            if self.rows[r].locked {
                return Err(BridgeCutResult::Locked.into());
            }
            self.hear(r);
            let kept = &mut self.rows[r].clips[c];
            kept.audible = true;
            kept.audio_streams = AudioStreams::of(&places);
            kept.effects.extend(effects);
            kept.gain_db = gain.unwrap_or_else(lumit_core::anim::Property::zero);
            for row in &mut self.rows {
                if !row.clips.iter().any(|c| gone.contains(&c.id)) {
                    continue;
                }
                row.clips.retain(|c| !gone.contains(&c.id));
                if row.clips.is_empty() && row.audio_only && row.fresh.is_none() {
                    self.gone.push(row.id);
                }
            }
            attached = true;
        }
        if !attached {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    pub(super) fn delete(&mut self, clips: &[Uuid], ripple: bool, linked: bool) -> Cut {
        let gone: std::collections::HashSet<_> = self.chosen(clips, linked)?.into_iter().collect();
        let holds = |row: &&Row| row.clips.iter().any(|c| gone.contains(&c.id));
        let first = self.rows.iter().find(holds).map(|row| row.id);
        let clocks = GroupClocks::new(&self.comp);
        let mut spans: Vec<(Rational, Rational)> = Vec::new();
        for row in self.rows.iter().filter(|_| ripple) {
            for c in row.clips.iter().filter(|c| gone.contains(&c.id)) {
                let on = |at| match first {
                    Some(first) => self.on_clock(&clocks, Some(row.id), first, at),
                    None => Ok(at),
                };
                let (a, b) = (on(c.place_start)?, on(c.place_end())?);
                spans.push((a.min(b), a.max(b)));
            }
        }
        for row in &mut self.rows {
            if row.clips.iter().any(|c| gone.contains(&c.id)) {
                row.clips.retain(|c| !gone.contains(&c.id));
                row.exclude_from_ripple = false;
            }
        }
        if ripple {
            // Spans that touch close as one, and the latest closes first so
            // an earlier one is still where it was read.
            for (start, end) in sequence::spoken::merged(spans).into_iter().rev() {
                self.splice_around(&[], first, end, start.checked_sub(end)?, end)?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_by(
        &mut self,
        clips: &[Uuid],
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        new_layer: bool,
        linked: bool,
        copy: bool,
        how: BridgeCutMove,
    ) -> Cut {
        self.arriving = how.overlap.then(|| how.transition.clone());
        let mut delta = self.time(by_frames)?;
        let mut named = clips.to_vec();
        named.push(grabbed);
        let moving: std::collections::HashSet<_> =
            self.chosen(&named, linked)?.into_iter().collect();

        let all_sound = self
            .rows
            .iter()
            .filter(|row| row.clips.iter().any(|c| moving.contains(&c.id)))
            .all(|row| row.audio_only);
        if all_sound && how.nudge_ticks != 0 {
            delta = delta.checked_add(Rational::new(how.nudge_ticks, NUDGE_TICKS)?)?;
        }

        let (origin, index) = self.find(grabbed)?;
        let source = self.rows[origin].id;
        let anchor = self.rows[origin].clips[index].place_start;
        let mut from_time = anchor;
        let sound = self.rows[origin].audio_only;
        let mut lane: Vec<usize> = (0..self.rows.len())
            .filter(|r| self.rows[*r].audio_only == sound)
            .collect();
        let (from, to) = if new_layer {
            if target.is_some() {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            let mut selected = lane.iter().copied().filter(|&r| {
                self.rows[r]
                    .clips
                    .iter()
                    .any(|clip| moving.contains(&clip.id))
            });
            let outer = if sound {
                selected.next_back()
            } else {
                selected.next()
            }
            .ok_or(BridgeCutResult::Stale)?;
            let fresh = self.add_row(
                None,
                sound,
                f64::from(self.comp.width),
                f64::from(self.comp.height),
            );
            if sound {
                lane.push(fresh);
            } else {
                lane.insert(0, fresh);
            }
            (outer, fresh)
        } else {
            let to = match target {
                Some(layer) => self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?,
                None => origin,
            };
            if self.rows[to].audio_only != sound {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            (origin, to)
        };
        let place = |r: usize| lane.iter().position(|l| *l == r);

        let mut lifted: Vec<(usize, Clip)> = Vec::new();

        let mut sounding: Vec<bool> = Vec::new();
        let clocks = GroupClocks::new(&self.comp);
        for r in 0..self.rows.len() {
            if !self.rows[r].clips.iter().any(|c| moving.contains(&c.id)) {
                continue;
            }
            let landing = match (place(r), place(from), place(to)) {
                (Some(here), Some(from), Some(to)) => (here + to)
                    .checked_sub(from)
                    .and_then(|i| lane.get(i).copied())
                    .ok_or(BridgeCutResult::Limit)?,
                _ => r,
            };
            let heard = self.rows[r].audible;
            self.rows[r].exclude_from_ripple = false;
            self.rows[landing].exclude_from_ripple = false;
            if self.rows[landing].locked {
                return Err(Stop::Locked(self.rows[landing].id));
            }
            let (go, stay): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut self.rows[r].clips)
                .into_iter()
                .partition(|c| moving.contains(&c.id));
            self.rows[r].clips = stay.into();
            if copy {
                self.rows[r].clips.extend(go.iter().cloned());
            }
            let (on, dest) = (self.rows[r].id, self.rows[landing].id);
            let by = self.drag_on(&clocks, source, dest, anchor, delta)?;
            for mut clip in go {
                if how.ripple && !copy {
                    let start = self.on_clock(&clocks, Some(on), source, clip.place_start)?;
                    from_time = from_time.min(start);
                }
                let start = self.on_clock(&clocks, Some(on), dest, clip.place_start)?;
                clip.place_start = start.checked_add(by)?;
                if clip.place_start.is_negative() {
                    return Err(BridgeCutResult::BeforeStart.into());
                }
                sounding.push(heard && clip.audible);
                lifted.push((landing, clip));
            }
        }
        if copy {
            let mut redirects = std::collections::BTreeSet::new();
            for (landing, clip) in &lifted {
                let row = &self.rows[*landing];
                if !row.clips.iter().any(|original| {
                    moving.contains(&original.id)
                        && covers(original, clip.place_start, clip.place_end())
                }) {
                    continue;
                }
                if from == to || row.audio_only == sound {
                    return Err(BridgeCutResult::Overlap.into());
                }
                redirects.insert(*landing);
            }
            for source in &redirects {
                let free = self
                    .rows
                    .iter()
                    .enumerate()
                    .find(|(index, row)| {
                        row.audio_only != sound
                            && !row.locked
                            && row.fresh.is_none()
                            && !lifted.iter().any(|(i, _)| i == index)
                            && !row.clips.iter().any(|existing| {
                                lifted.iter().any(|(i, clip)| {
                                    i == source
                                        && covers(existing, clip.place_start, clip.place_end())
                                })
                            })
                    })
                    .map(|(index, _)| index);
                let destination = free.unwrap_or_else(|| {
                    self.add_row(
                        None,
                        !sound,
                        f64::from(self.comp.width),
                        f64::from(self.comp.height),
                    )
                });
                for (landing, _) in &mut lifted {
                    if *landing == *source {
                        *landing = destination;
                    }
                }
            }
            self.divisions
                .duplicate(lifted.iter_mut().map(|(_, clip)| clip));
        }

        for ((landing, clip), heard) in lifted.iter_mut().zip(sounding) {
            if self.rows[*landing].audio_only {
                continue;
            }
            if heard {
                self.hear(*landing);
            }
            if self.rows[*landing].audible {
                clip.audible = heard;
            }
        }
        if how.ripple && !copy {
            // What followed the clips goes with them, by as much.
            let by = self.time(self.frame_up(delta)?)?;
            self.ripple_from(Some(source), from_time, by)?;
        }
        if sound && from != to {
            let targets = sequence::edit::cues::Destinations::place(&self.rows, &mut lifted);
            if !copy {
                targets.follow_existing(&self.comp, &mut self.rows, &mut self.first)?;
            }
        }
        self.land(lifted, how.overlap)?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn trim(
        &mut self,
        clip: Uuid,
        start_frame: i64,
        end_frame: i64,
        ripple: bool,
        linked: bool,
        overlap: bool,
        transition: Option<String>,
    ) -> Cut {
        self.arriving = overlap.then_some(transition);
        let (r, c) = self.find(clip)?;
        let was = self.rows[r].clips[c].clone();
        let by_start = self.carried_to(was.place_start, start_frame)?;
        let by_end = self.carried_to(was.place_end(), end_frame)?;
        let mut primary = Vec::new();
        let chosen = self.chosen(&[clip], linked)?;
        let met = self.picture_overlaps(&chosen);
        let clocks = GroupClocks::new(&self.comp);
        let on = Some(self.rows[r].id);
        for id in chosen.iter().copied() {
            let (r, c) = self.find(id)?;
            self.rows[r].exclude_from_ripple = false;
            primary.push(r);
            let row = &self.rows[r];
            let old = &row.clips[c];
            let shift = |at, by: Rational| -> Cut<Rational> {
                if by.is_zero() || clocks::share_clock(&clocks, on, row.id) {
                    return Ok(by);
                }
                Ok(self.moved_on(&clocks, on, row.id, at, by)?.1)
            };
            let by_start = shift(was.place_start, by_start)?;
            let by_end = shift(was.place_end(), by_end)?;
            self.check_trim(old, by_start, by_end)?;
            let next = retrimmed(old, by_start, by_end, ripple).ok_or(BridgeCutResult::Limit)?;

            let (start, end) = (next.place_start, next.place_end());
            let over = |o: &&Clip| o.id != id && covers(o, start, end);
            let picture = !ripple && !row.audio_only;
            for o in row.clips.iter().filter(over).filter(|_| picture) {
                let was = overlap || covers(o, old.place_start, old.place_end());
                if !was
                    || !(follows(old, o) && follows(&next, o)
                        || follows(o, old) && follows(o, &next))
                {
                    return Err(BridgeCutResult::Overlap.into());
                }
            }
            self.rows[r].clips[c] = next;
        }
        if ripple {
            let edge = if by_end == Rational::ZERO {
                was.place_start.checked_add(by_start.max(Rational::ZERO))?
            } else {
                was.place_end()
            };
            self.splice_around(
                &primary,
                Some(self.rows[r].id),
                edge,
                by_end.checked_sub(by_start)?,
                was.place_end(),
            )?;
            self.stay_beside(&chosen, &met)?;
        }
        Ok(())
    }

    pub(super) fn roll(&mut self, clip: Uuid, end_edge: bool, to_frame: i64, linked: bool) -> Cut {
        let to = self.time(to_frame)?;
        let (r, c) = self.find(clip)?;
        let row = &self.rows[r];
        let point = if end_edge {
            row.clips[c].place_end()
        } else {
            row.clips[c].place_start
        };

        let meets = |o: &&Clip| {
            o.id != clip
                && if end_edge {
                    o.place_start == point
                } else {
                    o.place_end() == point
                }
        };
        let other = row.clips.iter().find(meets);
        let other = other.ok_or(BridgeCutResult::Nothing)?;
        let (left, right) = if end_edge {
            (&row.clips[c], other)
        } else {
            (other, &row.clips[c])
        };
        let delta = to.checked_sub(point)?;
        self.check_trim(left, Rational::ZERO, delta)?;
        self.check_trim(right, delta, Rational::ZERO)?;
        let (left, left_link, right, right_link) = (left.id, left.link, right.id, right.link);

        let partners = self.chosen(&[left, right], linked)?;
        let met = self.picture_overlaps(&partners);
        let clocks = GroupClocks::new(&self.comp);
        let on = Some(self.rows[r].id);
        self.rows[r].clips = sequence::roll(&self.rows[r].clips, left, right, to)
            .ok_or(BridgeCutResult::Limit)?
            .into();

        for id in partners
            .iter()
            .copied()
            .filter(|id| *id != left && *id != right)
        {
            let (r, c) = self.find(id)?;
            let row = &self.rows[r];
            let p = &row.clips[c];
            let point = self.on_clock(&clocks, on, row.id, point)?;
            let to = self.on_clock(&clocks, on, row.id, to)?;
            let delta = to.checked_sub(point)?;
            let next = if p.link == left_link && p.place_end() == point {
                self.check_trim(p, Rational::ZERO, delta)?;
                trimmed(p, p.place_start, to)
            } else if p.link == right_link && p.place_start == point {
                self.check_trim(p, delta, Rational::ZERO)?;
                trimmed(p, to, p.place_end())
            } else {
                continue;
            };
            self.rows[r].clips[c] = next.ok_or(BridgeCutResult::Limit)?;
        }
        self.stay_beside(&partners, &met)
    }

    pub(super) fn slip(&mut self, clip: Uuid, by_frames: i64, linked: bool) -> Cut {
        let delta = self.time(by_frames)?;
        for id in self.chosen(&[clip], linked)? {
            let (r, c) = self.find(id)?;
            let span = self.source_span(&self.rows[r].clips[c])?;
            let slot = &mut self.rows[r].clips[c];
            *slot = slot
                .slip_with_span(delta, span)
                .ok_or(BridgeCutResult::Limit)?;
        }
        Ok(())
    }

    pub(super) fn slide(&mut self, clip: Uuid, by_frames: i64, linked: bool) -> Cut {
        let delta = self.time(by_frames)?;
        let chosen = self.chosen(&[clip], linked)?;
        let (origin, index) = self.find(clip)?;
        let anchor = self.rows[origin].clips[index].place_start;
        let clocks = GroupClocks::new(&self.comp);
        for r in 0..self.rows.len() {
            let clips = &self.rows[r].clips;
            let moves = |c: &&Clip| chosen.contains(&c.id);
            if !clips.iter().any(|c| moves(&c)) {
                continue;
            }
            let delta = self.drag_on(
                &clocks,
                self.rows[origin].id,
                self.rows[r].id,
                anchor,
                delta,
            )?;
            for moving in clips.iter().filter(moves) {
                let mut beside = clips.iter().filter(|other| !moves(other));
                if delta.is_negative() {
                    if let Some(after) = beside.find(|o| o.place_start == moving.place_end()) {
                        self.check_trim(after, delta, Rational::ZERO)?;
                    }
                } else if let Some(before) = beside.find(|o| o.place_end() == moving.place_start) {
                    self.check_trim(before, Rational::ZERO, delta)?;
                }
            }
            self.rows[r].clips = sequence::slide_between(clips, &chosen, delta)
                .ok_or(BridgeCutResult::Limit)?
                .into();
        }
        Ok(())
    }

    pub(super) fn close_gap(mut self, layer: &LayerReference, at_frame: i64) -> Cut {
        let at = self.time(at_frame)?;
        let r = self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?;
        let row = &self.rows[r];
        if row.locked {
            return Err(BridgeCutResult::Locked.into());
        }
        if row
            .clips
            .iter()
            .any(|c| c.place_start <= at && at < c.place_end())
        {
            return Err(BridgeCutResult::Nothing.into());
        }

        let ends = row.clips.iter().map(Clip::place_end);
        let start = ends.filter(|e| *e <= at).max().unwrap_or(Rational::ZERO);
        let starts = row.clips.iter().map(|c| c.place_start);
        let end = starts.filter(|s| *s > at).min();
        let end = end.ok_or(BridgeCutResult::Nothing)?;
        self.rows[r].exclude_from_ripple = false;
        let by = start.checked_sub(end)?;
        self.splice_around(&[], Some(layer.id()), end, by, end)?;
        self.commit()
    }

    pub(super) fn remove_span(
        mut self,
        start: Rational,
        end: Rational,
        layers: &[LayerReference],
        ripple: bool,
    ) -> Cut {
        if end <= start {
            return Err(BridgeCutResult::Nothing.into());
        }
        let rows: Vec<usize> = if layers.is_empty() {
            let open = |r: &usize| !self.rows[*r].locked && (!ripple || self.rows[*r].ripples());
            (0..self.rows.len()).filter(open).collect()
        } else {
            layers.iter().filter_map(|l| self.row_of(l.id())).collect()
        };
        if rows.iter().any(|r| self.rows[*r].locked) {
            return Err(BridgeCutResult::Locked.into());
        }
        let gone = self.take_interval(start, end, &rows)?;
        if ripple {
            self.ripple_from(None, end, start.checked_sub(end)?)?;
        } else if gone == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    pub(super) fn take_interval(
        &mut self,
        start: Rational,
        end: Rational,
        rows: &[usize],
    ) -> Cut<usize> {
        let mut spans: Vec<(Rational, Rational, usize)> = Vec::new();
        let clocks = lumit_core::group::retime::GroupClocks::new(&self.comp);
        for &r in rows {
            let id = self.rows[r].id;
            let from = self.on_clock(&clocks, None, id, start)?;
            let to = self.on_clock(&clocks, None, id, end)?;
            if from != to {
                spans.push((from.min(to), from.max(to), r));
            }
        }
        spans.sort_unstable();
        let mut gone = 0;
        for same in spans.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let rows: Vec<usize> = same.iter().map(|(_, _, r)| *r).collect();
            gone += self.take_span(same[0].0, same[0].1, &rows, false)?;
        }
        Ok(gone)
    }

    /// Cut `rows` at both ends of a span and delete what lies between, and
    /// with `ripple` close it. Answers how many clips went.
    pub(super) fn take_span(
        &mut self,
        start: Rational,
        end: Rational,
        rows: &[usize],
        ripple: bool,
    ) -> Cut<usize> {
        for r in rows {
            self.rows[*r].exclude_from_ripple = false;
        }
        self.razor(rows, start, false)?;
        self.razor(rows, end, false)?;
        let mut gone = 0;
        for r in rows {
            let clips = &mut self.rows[*r].clips;
            if !clips.iter().any(|c| covers(c, start, end)) {
                continue;
            }
            let had = clips.len();
            clips.retain(|c| !covers(c, start, end));
            gone += had - clips.len();
        }
        if ripple {
            self.ripple(end, start.checked_sub(end)?)?;
        }
        Ok(gone)
    }

    fn picture_overlaps(&self, clips: &[Uuid]) -> Vec<(Uuid, Uuid)> {
        let rows = self.rows.iter().filter(|row| !row.audio_only);
        rows.flat_map(|row| {
            let ours = row.clips.iter().filter(|c| clips.contains(&c.id));
            ours.flat_map(|c| {
                let met = row.clips.iter().filter(|o| o.id != c.id);
                met.filter(|o| covers(o, c.place_start, c.place_end()))
                    .map(|o| (c.id, o.id))
            })
        })
        .collect()
    }

    fn stay_beside(&self, clips: &[Uuid], was: &[(Uuid, Uuid)]) -> Cut {
        if (self.picture_overlaps(clips).iter()).any(|o| !was.contains(o)) {
            return Err(BridgeCutResult::Overlap.into());
        }
        Ok(())
    }

    pub(super) fn copy(self, clips: &[Uuid], linked: bool) -> Cut {
        let ids = self.with_linked(clips, linked)?;
        let mut held: Vec<Held> = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let above = self.rows[..r].iter();
            let lane = above.filter(|o| o.audio_only == row.audio_only).count();
            for clip in row.clips.iter().filter(|c| ids.contains(&c.id)) {
                held.push(Held {
                    excerpt: 0,
                    clip: clip.clone(),
                    sound: row.audio_only,
                    lane,
                });
            }
        }
        let starts = held.iter().map(|h| h.clip.place_start);
        let first = starts.min().ok_or(BridgeCutResult::Nothing)?;
        for h in &mut held {
            h.clip.place_start = h.clip.place_start.checked_sub(first)?;
        }
        let mut copied = COPIED.lock().map_err(|_| BridgeError::WriteFailed)?;
        *copied = Some((self.of.project_id(), held, None));
        Ok(())
    }
}

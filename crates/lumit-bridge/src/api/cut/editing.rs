use super::*;

impl<'a> Edit<'a> {
    pub(super) fn time(&self, frame: i64) -> Cut<Rational> {
        Ok(self.comp.frame_rate.time_of_frame(frame)?.0)
    }

    pub(super) fn frame_up(&self, time: Rational) -> Cut<i64> {
        let frame = self.comp.frame_rate.frame_at(CompTime(time));
        Ok(frame + i64::from(self.time(frame)? < time))
    }

    pub(super) fn room(&self, clip: &Clip, at_start: bool) -> Cut<Option<Rational>> {
        let proj = self.of.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        if clip.source == ClipSource::Adjustment {
            return Ok(None);
        }
        if let ClipSource::Footage(item) = clip.source {
            if let Some(ProjectItem::Footage(f)) = doc.item(item) {
                if is_still(&state, f) {
                    return Ok(None);
                }
            }
        }
        let length = clip_source_duration(&state, &doc, clip.source);
        Ok(clip.spare(at_start, length))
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
        let locked = self.rows.iter().filter(|row| row.locked);
        let picked: std::collections::HashSet<_> = ids.iter().copied().collect();
        if locked
            .flat_map(|row| &row.clips)
            .any(|c| picked.contains(&c.id))
        {
            return Err(BridgeCutResult::Locked.into());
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

    pub(super) fn razor(&mut self, rows: &[usize], at: Rational, linked: bool) -> Cut<usize> {
        let inside = |c: &Clip| c.place_start < at && at < c.place_end();
        let under = rows
            .iter()
            .flat_map(|r| &self.rows[*r].clips)
            .filter(|c| inside(c));
        let cut = self.chosen(&under.map(|c| c.id).collect::<Vec<_>>(), linked)?;
        let mut regrouped: Vec<(Uuid, Uuid)> = Vec::new();
        let mut count = 0;
        for (r, row) in self.rows.iter_mut().enumerate() {
            if row.locked || (!linked && !rows.contains(&r)) {
                continue;
            }
            let mut next = Vec::with_capacity(row.clips.len() + 1);
            for c in &row.clips {
                if inside(c) && cut.contains(&c.id) {
                    row.exclude_from_ripple = false;
                    let (left, mut right) = c.cut(at).ok_or(BridgeCutResult::Uncuttable)?;
                    self.divisions.separate(&mut right, at);
                    right.group = right.group.map(|g| {
                        let found = regrouped.iter().find(|(old, _)| *old == g);
                        found.map_or_else(Uuid::now_v7, |(_, new)| *new)
                    });
                    regrouped.extend(c.group.zip(right.group));
                    next.extend([left, right]);
                    count += 1;
                } else {
                    next.push(c.clone());
                }
            }
            row.clips = next.into();
        }
        Ok(count)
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
        let doc = state.store.snapshot();
        Ok(match doc.item(item) {
            Some(ProjectItem::Footage(f)) => (
                CompositionReference::has_picture(&state, f),
                has_sound(&state, f),
            ),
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
            let link = clip.link.unwrap_or_else(Uuid::now_v7);
            let (heard, seen): (Vec<_>, Vec<_>) = clip
                .effects
                .iter()
                .cloned()
                .partition(|e| crate::api::effect::is_audio_effect(&e.effect.match_name));
            let picture = &mut self.rows[r].clips[c];
            picture.link = Some(link);
            picture.audible = false;
            picture.effects = seen;

            let (start, end) = (clip.place_start, clip.place_end());
            let room = (0..self.rows.len()).find(|i| {
                let row = &self.rows[*i];
                row.audio_only && !row.locked && !row.clips.iter().any(|c| covers(c, start, end))
            });
            let landing = match room {
                Some(i) => i,
                None => {
                    let (w, h) = (f64::from(self.comp.width), f64::from(self.comp.height));
                    self.add_row(None, true, w, h)
                }
            };

            let mut sound = clip;
            sound.id = Uuid::now_v7();
            sound.link = Some(link);
            sound.effects = heard;
            sound.blend = None;
            self.rows[landing].clips.push(sound);
            detached = true;
        }
        if !detached {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    pub(super) fn attach(mut self, clips: &[Uuid]) -> Cut {
        let mut attached = false;
        for id in clips {
            let (r, c) = self.find(*id)?;
            let picture = self.rows[r].clips[c].clone();
            if self.rows[r].audio_only || (self.rows[r].audible && picture.audible) {
                continue;
            }
            let beside = |other: &&Clip| same_stretch(&picture, other);
            let mut places: Vec<u32> = Vec::new();
            let mut effects = Vec::new();
            let mut gain: Option<f64> = None;
            let mut gone: Vec<Uuid> = Vec::new();
            for row in self.rows.iter().filter(|row| row.audio_only && !row.locked) {
                for other in row.clips.iter().filter(beside) {
                    places.extend_from_slice(other.audio_streams.places());
                    effects.extend(other.effects.iter().cloned());
                    gain.get_or_insert(other.gain_db);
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
            kept.gain_db = gain.unwrap_or_default();
            for row in &mut self.rows {
                let before = row.clips.len();
                row.clips.retain(|c| !gone.contains(&c.id));
                if row.clips.is_empty() && before > 0 && row.audio_only && row.fresh.is_none() {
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

    pub(super) fn delete(mut self, clips: &[Uuid], ripple: bool, linked: bool) -> Cut {
        let gone = self.chosen(clips, linked)?;
        let mut spans: Vec<(Rational, Rational)> = Vec::new();
        for row in &mut self.rows {
            row.clips.retain(|c| {
                let goes = gone.contains(&c.id);
                if goes {
                    row.exclude_from_ripple = false;
                    spans.push((c.place_start, c.place_end()));
                }
                !goes
            });
        }
        if ripple {
            for (start, end) in sequence::spoken::merged(spans).into_iter().rev() {
                self.ripple(end, start.checked_sub(end)?)?;
            }
        }
        self.commit()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn move_by(
        mut self,
        clips: &[Uuid],
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        linked: bool,
        copy: bool,
        how: BridgeCutMove,
    ) -> Cut<Self> {
        self.arriving = how.overlap.then(|| how.transition.clone());
        let mut delta = self.time(by_frames)?;
        let mut named = clips.to_vec();
        named.push(grabbed);
        let moving = self.chosen(&named, linked)?;

        let all_sound = self
            .rows
            .iter()
            .filter(|row| row.clips.iter().any(|c| moving.contains(&c.id)))
            .all(|row| row.audio_only);
        if all_sound && how.nudge_ticks != 0 {
            delta = delta.checked_add(Rational::new(how.nudge_ticks, NUDGE_TICKS)?)?;
        }

        let moved = self.rows.iter().flat_map(|row| &row.clips);
        let from_time = moved
            .filter(|c| moving.contains(&c.id))
            .map(|c| c.place_start)
            .min();
        let (from, _) = self.find(grabbed)?;
        let to = match target {
            Some(layer) => self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?,
            None => from,
        };

        let sound = self.rows[from].audio_only;
        if self.rows[to].audio_only != sound {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        let lane: Vec<usize> = (0..self.rows.len())
            .filter(|r| self.rows[*r].audio_only == sound)
            .collect();
        let place = |r: usize| lane.iter().position(|l| *l == r);

        let mut lifted: Vec<(usize, Clip)> = Vec::new();

        let mut sounding: Vec<bool> = Vec::new();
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
                return Err(BridgeCutResult::Locked.into());
            }
            let (go, stay): (Vec<Clip>, Vec<Clip>) = std::mem::take(&mut self.rows[r].clips)
                .into_iter()
                .partition(|c| moving.contains(&c.id));
            self.rows[r].clips = stay.into();
            if copy {
                self.rows[r].clips.extend(go.iter().cloned());
            }
            for mut clip in go {
                clip.place_start = clip.place_start.checked_add(delta)?;
                if clip.place_start.is_negative() {
                    return Err(BridgeCutResult::BeforeStart.into());
                }
                sounding.push(heard && clip.audible);
                lifted.push((landing, clip));
            }
        }
        if copy {
            renew(lifted.iter_mut().map(|(_, clip)| clip));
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
        if let (true, false, Some(at)) = (how.ripple, copy, from_time) {
            self.ripple(at, delta)?;
        }
        self.land(lifted, how.overlap)?;
        Ok(self)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn trim(
        mut self,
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
        let by_start = self.time(start_frame)?.checked_sub(was.place_start)?;
        let by_end = self.time(end_frame)?.checked_sub(was.place_end())?;
        for id in self.chosen(&[clip], linked)? {
            let (r, c) = self.find(id)?;
            self.rows[r].exclude_from_ripple = false;
            let row = &self.rows[r];
            let old = &row.clips[c];
            let next = retrimmed(old, by_start, by_end, ripple).ok_or(BridgeCutResult::Limit)?;

            let (start, end) = (next.place_start, next.place_end());
            let over = |o: &&Clip| o.id != id && covers(o, start, end);
            let picture = !ripple && !row.audio_only;
            for o in row.clips.iter().filter(over).filter(|_| picture) {
                let was = overlap || covers(o, old.place_start, old.place_end());
                let (at_start, grown) = if was && follows(old, o) && follows(&next, o) {
                    (false, by_end)
                } else if was && follows(o, old) && follows(o, &next) {
                    (true, Rational::ZERO.checked_sub(by_start)?)
                } else {
                    return Err(BridgeCutResult::Overlap.into());
                };
                if self.room(old, at_start)?.is_some_and(|room| grown > room) {
                    return Err(BridgeCutResult::Limit.into());
                }
            }
            self.rows[r].clips[c] = next;
        }
        if ripple {
            self.ripple(was.place_end(), by_end.checked_sub(by_start)?)?;
        }
        self.commit()
    }

    pub(super) fn roll(mut self, clip: Uuid, end_edge: bool, to_frame: i64, linked: bool) -> Cut {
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
        let (left, left_link, right, right_link) = (left.id, left.link, right.id, right.link);

        let partners = self.chosen(&[left, right], linked)?;
        self.rows[r].clips = sequence::roll(&self.rows[r].clips, left, right, to)
            .ok_or(BridgeCutResult::Limit)?
            .into();

        for id in partners
            .into_iter()
            .filter(|id| *id != left && *id != right)
        {
            let (r, c) = self.find(id)?;
            let p = &self.rows[r].clips[c];
            let next = if p.link == left_link && p.place_end() == point {
                trimmed(p, p.place_start, to)
            } else if p.link == right_link && p.place_start == point {
                trimmed(p, to, p.place_end())
            } else {
                continue;
            };
            self.rows[r].clips[c] = next.ok_or(BridgeCutResult::Limit)?;
        }
        self.commit()
    }

    pub(super) fn slip(mut self, clip: Uuid, by_frames: i64, linked: bool) -> Cut {
        let delta = self.time(by_frames)?;
        for id in self.chosen(&[clip], linked)? {
            let (r, c) = self.find(id)?;
            let slot = &mut self.rows[r].clips[c];
            *slot = slot.slip(delta).ok_or(BridgeCutResult::Limit)?;
        }
        self.commit()
    }

    pub(super) fn slide(mut self, clip: Uuid, by_frames: i64, linked: bool) -> Cut {
        let delta = self.time(by_frames)?;
        for id in self.chosen(&[clip], linked)? {
            let (r, _) = self.find(id)?;
            self.rows[r].clips = sequence::slide_between(&self.rows[r].clips, id, delta)
                .ok_or(BridgeCutResult::Limit)?
                .into();
        }
        self.commit()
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
        self.ripple(end, start.checked_sub(end)?)?;
        self.commit()
    }

    pub(super) fn remove_span(
        mut self,
        start_frame: i64,
        end_frame: i64,
        layers: &[LayerReference],
        ripple: bool,
    ) -> Cut {
        let (start, end) = (self.time(start_frame)?, self.time(end_frame)?);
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
        let gone = self.take_span(start, end, &rows, ripple)?;
        if !ripple && gone == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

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
            let had = clips.len();
            clips.retain(|c| !covers(c, start, end));
            gone += had - clips.len();
        }
        if ripple {
            self.ripple(end, start.checked_sub(end)?)?;
        }
        Ok(gone)
    }

    pub(super) fn copy(self, clips: &[Uuid], linked: bool) -> Cut {
        let ids = self.with_linked(clips, linked)?;
        let mut held: Vec<Held> = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let above = self.rows[..r].iter();
            let lane = above.filter(|o| o.audio_only == row.audio_only).count();
            for clip in row.clips.iter().filter(|c| ids.contains(&c.id)) {
                held.push(Held {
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

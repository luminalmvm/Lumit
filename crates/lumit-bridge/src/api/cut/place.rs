pub mod adjustment;
pub mod graphics;
pub mod nodes;
pub mod timeline;

use super::*;
use crate::api::layer::BridgeSpan;
use lumit_core::sequence::geometry::{PicturePlacement, Sizing};
use std::collections::HashSet;

#[cfg(test)]
#[test]
fn fitting_2k_leaves_the_creative_scale_at_one_hundred() {
    let mut p = PicturePlacement::new((2048., 1080.), (1920., 1080.), Sizing::Fit);
    assert_eq!(p.factors(), (0.9375, 0.9375));
    assert_eq!(p.transform.scale_x.value_at(0.), 100.);
    assert_eq!(p.transform.anchor_x.value_at(0.), 1024.);
    assert_eq!(p.transform.position_x.value_at(0.), 960.);
    p.resize((1080., 1920.), (1920., 1080.));
    assert_eq!(p.transform.anchor_x.value_at(0.), 540.);
    assert_eq!(p.factors(), (0.5625, 0.5625));
}

#[frb(ignore)]
#[derive(Clone, Copy)]
pub(super) enum Arrival {
    Replace(Rational),
    Take,
}

#[frb(non_opaque)]
pub struct BridgeClipLanding {
    pub layer: Uuid,
    pub fresh: Option<usize>,
    pub audio_only: bool,
    pub start_frame: i64,
    pub end_frame: i64,
}

#[frb(ignore)]
pub(super) enum PlacementSource<'a> {
    Project(&'a FootageReference),
    Prepared(&'a crate::api::place::PendingFile),
}

impl CompositionReference {
    pub fn footage_landings(
        &self,
        action: BridgeSelectionEdit,
        revision: u64,
        pending: Option<crate::frb_generated::RustOpaque<crate::api::place::PendingMedia>>,
    ) -> Result<Vec<BridgeClipLanding>, BridgeError> {
        let BridgeSelectionEdit::Place {
            footage,
            target,
            at_frame,
            across,
            sound_only,
            insert,
            source_drags,
            linked,
            arrival,
        } = action
        else {
            return Err(BridgeError::InvalidItem);
        };
        let sources: Vec<_> = match pending {
            Some(ref files) if footage.is_empty() => {
                files.items.iter().map(PlacementSource::Prepared).collect()
            }
            Some(_) => return Err(BridgeError::InvalidItem),
            None => footage.iter().map(PlacementSource::Project).collect(),
        };
        let plan = Edit::open(self).and_then(|mut edit| {
            if edit.revision != revision {
                return Err(BridgeCutResult::Stale.into());
            }
            edit.place_selection(
                sources.into_iter(),
                target,
                at_frame,
                across,
                sound_only,
                insert,
                linked,
                arrival,
                source_drags,
            )
        });
        match plan {
            Ok(rows) => Ok(rows),
            Err(Stop::Refused(_) | Stop::Locked(_)) => Ok(Vec::new()),
            Err(Stop::Failed(error)) => Err(error),
        }
    }
}

struct FootagePlacement {
    on: Option<Uuid>,
    target: Option<Uuid>,
    sound_target: Option<Uuid>,
    picture_only: bool,
    item: Uuid,
    source_in: Rational,
    source_out: Rational,
    at: Rational,
    end: Rational,
    insert: bool,
    linked: bool,
    arrival: BridgeStreamsArrival,
}

impl Edit<'_> {
    fn fit_picture(&self, clip: &mut Clip, size: (f64, f64)) {
        let canvas = (f64::from(self.comp.width), f64::from(self.comp.height));
        if clip.placement.is_some() {
            clip.resize_picture(size, canvas);
        } else {
            clip.placement = Some(Box::new(PicturePlacement::new(size, canvas, Sizing::Fit)));
        }
    }

    pub(super) fn replace(
        &mut self,
        focused: (usize, usize),
        targets: &[(usize, usize)],
        item: Uuid,
        arrival: Arrival,
    ) -> Cut {
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        let file = self
            .of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .path
            .clone();
        let Some(ProjectItem::Footage(footage)) = doc.item(item) else {
            return Err(BridgeError::InvalidItem.into());
        };
        let source = Source::footage(file.as_deref(), footage);
        let marked = match arrival {
            Arrival::Replace(start) => start,
            Arrival::Take => doc
                .footage_trims
                .get(&item)
                .and_then(|t| t.in_point)
                .unwrap_or(Rational::ZERO),
        };
        let first = |(r, c): (usize, usize)| {
            self.rows[r].clips[c]
                .source_bounds()
                .map(|span| span.0)
                .ok_or(BridgeCutResult::Uncuttable)
        };
        let mut start = first(focused)?;
        if marked.is_zero() {
            for &target in targets {
                start = start.min(first(target)?);
            }
        }
        let shift = marked.checked_sub(start)?;
        for &(r, c) in targets {
            let row = &self.rows[r];
            if row.locked {
                return Err(Stop::Locked(row.id));
            }
            let old = &row.clips[c];
            if old.source == ClipSource::Adjustment || old.angle.is_some() || old.inputs.is_some() {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            let next = match arrival {
                Arrival::Replace(_) => old.replace_source(ClipSource::Footage(item), shift),
                Arrival::Take => {
                    old.with_take(ClipSource::Footage(item), old.source_in.checked_add(shift)?)
                }
            }
            .ok_or(BridgeCutResult::Limit)?;
            let next = self.placed_source(r, next, &source)?;
            self.rows[r].clips[c] = next;
        }
        Ok(())
    }

    pub(super) fn placed_source(&self, r: usize, mut clip: Clip, source: &Source<'_>) -> Cut<Clip> {
        let row = &self.rows[r];
        if row.audio_only {
            let streams = source.streams().len();
            if !source.accepts_sound()
                || (streams > 0
                    && clip
                        .audio_streams
                        .places()
                        .iter()
                        .any(|&i| i as usize >= streams))
            {
                return Err(BridgeCutResult::MissingStreams.into());
            }
        } else if !source.picture() {
            return Err(BridgeCutResult::MissingStreams.into());
        }
        let (first, last) = clip.source_bounds().ok_or(BridgeCutResult::Uncuttable)?;
        if !source.span.covers(first, last) {
            return Err(BridgeCutResult::Limit.into());
        }
        if !row.audio_only {
            let (_, width, height) = source.span_and_size(&self.comp);
            self.fit_picture(&mut clip, (width, height));
        }
        Ok(clip)
    }

    pub(super) fn row_name(&self, audio_only: bool) -> String {
        let made = self.rows.iter().filter_map(|r| r.fresh.as_ref());
        lumit_core::edits::layers::track_name(
            self.comp.layers.iter().chain(made).map(|l| l.name.as_str()),
            audio_only,
        )
    }

    pub(super) fn sound_landing(
        &self,
        picture: Option<usize>,
        at: Rational,
        end: Rational,
        insert: bool,
        reserved: &[Option<usize>],
    ) -> Option<usize> {
        let on = picture.map(|r| self.rows[r].id);
        self.companion_landing(picture, true, (on, at, end), insert, reserved)
    }

    fn companion_landing(
        &self,
        primary: Option<usize>,
        sound: bool,
        (on, at, end): (Option<Uuid>, Rational, Rational),
        insert: bool,
        reserved: &[Option<usize>],
    ) -> Option<usize> {
        let clocks = GroupClocks::new(&self.comp);
        let length = end.checked_sub(at).ok()?;
        let span = |row: &Row| {
            let at = self.on_clock(&clocks, on, row.id, at).ok()?;
            Some((at, at.checked_add(length).ok()?))
        };
        let links: HashSet<_> = primary
            .into_iter()
            .flat_map(|r| self.rows[r].clips.iter().filter_map(Clip::component_link))
            .collect();
        let open = || {
            self.rows.iter().enumerate().filter(|(index, row)| {
                row.audio_only == sound && row.ripples() && !reserved.contains(&Some(*index))
            })
        };
        let going: HashSet<_> = primary
            .into_iter()
            .flat_map(|r| {
                let row = &self.rows[r];
                let range = span(row);
                row.clips
                    .iter()
                    .filter(move |c| range.is_some_and(|(a, b)| covers(c, a, b)))
            })
            .filter_map(Clip::component_link)
            .collect();
        let paired = open().find(|(_, row)| {
            let Some((at, end)) = span(row) else {
                return false;
            };
            let tied = |clip: &Clip, to: &HashSet<Uuid>| {
                clip.component_link().is_some_and(|id| to.contains(&id))
            };
            row.clips.iter().any(|clip| tied(clip, &links))
                && (insert
                    || (row.clips.iter())
                        .filter(|clip| covers(clip, at, end))
                        .all(|clip| tied(clip, &going)))
        });
        paired
            .or_else(|| {
                open().find(|(_, row)| {
                    let Some((at, end)) = span(row) else {
                        return false;
                    };
                    !row.clips.iter().any(|clip| {
                        if insert {
                            clip.place_start < at && at < clip.place_end()
                        } else {
                            covers(clip, at, end)
                        }
                    })
                })
            })
            .map(|(index, _)| index)
    }

    /// `target` is the row's layer. `span`, when given, is where on the row
    /// the stretch goes in place of `at_frame` and its own length, played at
    /// whatever speed fills it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place(
        mut self,
        target: Option<Uuid>,
        footage: &FootageReference,
        source_in: BridgeRational,
        source_out: BridgeRational,
        at_frame: i64,
        insert: bool,
        linked: bool,
        arrival: BridgeStreamsArrival,
        span: Option<(Rational, Rational)>,
    ) -> Cut {
        self.place_only(
            target, footage, source_in, source_out, at_frame, insert, linked, arrival, span,
        )?;
        self.commit()
    }

    /// [`Self::place`] without the commit, so several go in one edit.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_only(
        &mut self,
        target: Option<Uuid>,
        footage: &FootageReference,
        source_in: BridgeRational,
        source_out: BridgeRational,
        at_frame: i64,
        insert: bool,
        linked: bool,
        arrival: BridgeStreamsArrival,
        span: Option<(Rational, Rational)>,
    ) -> Cut {
        let file = self
            .of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .path
            .clone();
        let doc = self.base.clone().ok_or(BridgeError::InvalidComp)?;
        let source = self.footage_source(&doc, file.as_deref(), footage)?;
        let source_in = Rational::new(source_in.num, source_in.den)?;
        let mut source_out = Rational::new(source_out.num, source_out.den)?;
        let mut length = source_out.checked_sub(source_in)?;
        if source_in.is_negative() || length <= Rational::ZERO {
            return Err(BridgeError::InvalidTime.into());
        }
        if span.is_none() {
            length = self.nearest_frames(length)?;
            source_out = source_in.checked_add(length)?;
        }
        let (at, end) = match span {
            Some((start, end)) => {
                let clocks = GroupClocks::new(&self.comp);
                let on = |at| target.map_or(Ok(at), |row| self.on_clock(&clocks, None, row, at));
                let (a, b) = (on(start)?, on(end)?);
                (a.min(b), a.max(b))
            }
            None => {
                let at = self.time_on(target, at_frame.max(0))?;
                (at, at.checked_add(source_out.checked_sub(source_in)?)?)
            }
        };
        self.land_footage(
            FootagePlacement {
                on: target,
                target,
                sound_target: None,
                picture_only: false,
                item: footage.id(),
                source_in,
                source_out,
                at,
                end,
                insert,
                linked,
                arrival,
            },
            &source,
        )?;
        Ok(())
    }

    fn footage_source<'d>(
        &self,
        doc: &'d lumit_core::model::Document,
        file: Option<&std::path::Path>,
        footage: &FootageReference,
    ) -> Cut<Source<'d>> {
        if footage.project_id() != self.of.project_id() {
            return Err(BridgeError::InvalidItem.into());
        }
        let Some(ProjectItem::Footage(f)) = doc.item(footage.id()) else {
            return Err(BridgeError::InvalidItem.into());
        };
        Ok(Source::footage(file, f))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_selection<'s>(
        &mut self,
        items: impl ExactSizeIterator<Item = PlacementSource<'s>>,
        target: Option<LayerReference>,
        at_frame: i64,
        across: bool,
        sound_only: bool,
        insert: bool,
        linked: bool,
        arrival: BridgeStreamsArrival,
        source_drags: Option<Vec<crate::api::footage::BridgeSourceDrag>>,
    ) -> Cut<Vec<BridgeClipLanding>> {
        use crate::api::footage::BridgeSourceStreams;
        if source_drags
            .as_ref()
            .is_some_and(|drags| drags.len() != items.len())
        {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        if items.len() == 0 {
            return Err(BridgeCutResult::Nothing.into());
        }
        let file = self
            .of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .path
            .clone();
        let doc = self.base.clone().ok_or(BridgeError::InvalidComp)?;
        let beside = target.as_ref().filter(|_| !across).map(LayerReference::id);
        let mut at = self.time_on(beside, at_frame.max(0))?;
        let mut seen = self.time(at_frame.max(0))?;
        let mut picture = None;
        let mut sound = None;
        if let Some(layer) = target.filter(|_| !across) {
            let r = self.row_of(layer.id()).ok_or(BridgeCutResult::Stale)?;
            if self.rows[r].locked {
                return Err(Stop::Locked(self.rows[r].id));
            }
            if self.rows[r].audio_only {
                sound = Some(layer.id());
            } else {
                picture = Some(layer.id());
            }
        }
        let mut result = Vec::new();
        for (i, input) in items.enumerate() {
            let drag = source_drags.as_ref().and_then(|drags| drags.get(i));
            let streams = drag.map(|d| d.streams);
            let picture_only = streams == Some(BridgeSourceStreams::Video);
            if picture_only && sound_only {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            let sound_only = sound_only || streams == Some(BridgeSourceStreams::Audio);
            let marks = drag.map(|d| d.trim.read()).transpose()?;
            let (item, source, trim) = match input {
                PlacementSource::Project(footage) => (
                    footage.id(),
                    self.footage_source(&doc, file.as_deref(), footage)?,
                    doc.footage_trims.get(&footage.id()),
                ),
                #[cfg(feature = "media")]
                PlacementSource::Prepared(f) => (
                    f.item.id,
                    Source::probed(&f.item.name, f.info.clone()),
                    None,
                ),
                #[cfg(not(feature = "media"))]
                PlacementSource::Prepared(f) => {
                    let _ = f;
                    return Err(BridgeCutResult::MissingStreams.into());
                }
            };
            let trim = marks.as_ref().or(trim).filter(|_| !source.still());
            let source_in = trim.and_then(|t| t.in_point).unwrap_or(Rational::ZERO);
            let source_out = trim
                .and_then(|t| t.out_point)
                .or_else(|| source.span.duration().filter(|&n| n > Rational::ZERO))
                .unwrap_or(Rational::new(5, 1)?);
            let length = source_out.checked_sub(source_in)?;
            if length <= Rational::ZERO {
                return Err(BridgeError::InvalidTime.into());
            }
            let video = !sound_only && source.picture();
            let length = if video {
                self.nearest_frames(length)?
            } else {
                length
            };
            let source_out = source_in.checked_add(length)?;
            let end = at.checked_add(length)?;
            let seen_end = seen.checked_add(length)?;
            if picture_only && !video || !video && !source.sound() {
                return Err(BridgeCutResult::MissingStreams.into());
            }
            let sound_target = sound.filter(|_| video && !picture_only && source.sound());
            if video && picture.is_none() {
                if let Some(r) = sound_target.and_then(|id| self.row_of(id)) {
                    picture = self
                        .companion_landing(Some(r), false, (beside, at, end), insert, &[])
                        .map(|r| self.rows[r].id);
                }
            }
            let onto = if video { &mut picture } else { &mut sound };
            if !video && onto.is_none() && (sound_only || across) {
                let r = self.add_row(
                    None,
                    true,
                    f64::from(self.comp.width),
                    f64::from(self.comp.height),
                );
                *onto = Some(self.rows[r].id);
            }
            let placed = self.land_footage(
                FootagePlacement {
                    on: beside,
                    target: *onto,
                    sound_target,
                    picture_only,
                    item,
                    source_in,
                    source_out,
                    at,
                    end,
                    insert,
                    linked,
                    arrival,
                },
                &source,
            )?;
            for &r in &placed {
                let row = &self.rows[r];
                let fresh = row.fresh.as_ref().map(|_| {
                    self.rows[..r]
                        .iter()
                        .filter(|s| s.fresh.is_some() && s.audio_only == row.audio_only)
                        .count()
                });
                result.push(BridgeClipLanding {
                    layer: row.id,
                    fresh,
                    audio_only: row.audio_only,
                    start_frame: self.comp.frame_rate.nearest_frame_at(CompTime(seen)),
                    end_frame: self.comp.frame_rate.nearest_frame_at(CompTime(seen_end)),
                });
            }
            if across {
                *onto = None;
            } else {
                *onto = placed.first().map(|&r| self.rows[r].id);
                at = end;
                seen = seen_end;
            }
        }
        Ok(result)
    }

    fn land_footage(
        &mut self,
        placement: FootagePlacement,
        source: &Source<'_>,
    ) -> Cut<Vec<usize>> {
        let FootagePlacement {
            on,
            target,
            sound_target,
            picture_only,
            item,
            source_in,
            source_out,
            at,
            end,
            insert,
            linked,
            arrival,
        } = placement;
        let length = source_out.checked_sub(source_in)?;
        let fills = end.checked_sub(at)?;
        if source_in.is_negative() || length <= Rational::ZERO || fills <= Rational::ZERO {
            return Err(BridgeError::InvalidTime.into());
        }
        let picture = source.picture();
        let sound = !picture_only && source.sound();
        let streams = source.streams();
        let (_, width, height) = source.span_and_size(&self.comp);
        let name = source.name;
        let sounds = arrival.sounds(streams.len());
        let target = match target {
            Some(layer) => Some(self.row_of(layer).ok_or(BridgeError::NotSequence)?),
            None => None,
        };

        // Dropped on a sound row, a file gives its sound and nothing else.
        let onto_sound = target.is_some_and(|r| self.rows[r].audio_only);
        let picture_row = match target {
            _ if !picture || onto_sound => None,
            Some(r) => Some(r),
            None => Some(self.add_row(
                None,
                false,
                f64::from(self.comp.width),
                f64::from(self.comp.height),
            )),
        };
        let on_sound_rows: &[AudioStreams] = if sound { &sounds } else { &[] };
        // A row there already for each, where one will do, and `None` where
        // one has to be made.
        let mut landings: Vec<Option<usize>> = Vec::with_capacity(on_sound_rows.len());
        for n in 0..on_sound_rows.len() {
            if n == 0 && (onto_sound || sound_target.is_some()) {
                landings.push(match sound_target {
                    Some(id) => Some(self.row_of(id).ok_or(BridgeCutResult::Stale)?),
                    None => target,
                });
                continue;
            }
            landings.push(self.companion_landing(
                if n == 0 { picture_row } else { None },
                true,
                (on, at, end),
                insert,
                &landings,
            ));
        }
        // The rows to make, the last stream's first: each new sound row goes
        // in above the one made before it, so the streams read down the
        // stack in the file's own order.
        for (n, plays) in on_sound_rows.iter().enumerate().rev() {
            if landings[n].is_some() {
                continue;
            }
            let (w, h) = (f64::from(self.comp.width), f64::from(self.comp.height));
            let name = match plays.places() {
                [place] if n > 0 => Some(crate::streams::split_name(name, *place, &streams)),
                _ => None,
            };
            landings[n] = Some(self.add_row(name, true, w, h));
        }
        let sound_rows: Vec<usize> = landings.into_iter().flatten().collect();

        let rows: Vec<usize> = picture_row
            .into_iter()
            .chain(sound_rows.iter().copied())
            .collect();
        if rows.is_empty() {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        if let Some(&r) = rows.iter().find(|&&r| self.rows[r].locked) {
            return Err(Stop::Locked(self.rows[r].id));
        }
        let timed = self.on_rows(on, &rows, at)?;
        if insert {
            // A clip the point falls inside is cut there, so its later half
            // moves along with everything after it.
            for r in &rows {
                self.rows[*r].exclude_from_ripple = false;
            }
            self.razor_each(on, &rows, at, linked)?;
            self.ripple_from(on, at, fills)?;
        }
        let link = (rows.len() > 1).then(Uuid::now_v7);
        // The picture clip first where there is one, then a clip to each
        // sound row, in the order the streams were given their rows.
        let picture_plays = picture_row.map(|_| AudioStreams::default());
        let plays = picture_plays
            .into_iter()
            .chain(on_sound_rows.iter().cloned());
        for ((r, at), plays) in timed.into_iter().zip(plays) {
            let mut clip = Clip::new(ClipSource::Footage(item), source_in, source_out, at, length);
            if fills != length {
                clip = clip
                    .stretched(at, at.checked_add(fills)?)
                    .ok_or(BridgeCutResult::Limit)?;
            }
            clip.link = link;
            clip.audio_streams = plays;
            clip.audible = picture_row != Some(r);
            if picture_row == Some(r) {
                self.fit_picture(&mut clip, (width, height));
            }
            let row = &mut self.rows[r];
            let dropped = clip.id;
            row.clips.push(clip);
            row.clips = self.divisions.overwrite(&row.clips, dropped).into();
        }
        Ok(rows)
    }

    pub(super) fn inside(&self, comp: Uuid) -> Result<bool, BridgeError> {
        let doc = self.of.document()?;
        Ok(doc.would_nest_itself(self.comp.id, comp))
    }

    /// Put the whole of a composition down at `at_frame` as one clip, its
    /// sound inside it, on `target` or a new picture Sequence layer at the top.
    pub(super) fn place_comp(
        mut self,
        target: Option<LayerReference>,
        comp: Uuid,
        at_frame: i64,
    ) -> Cut {
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        let inner = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
        if doc.would_nest_itself(self.comp.id, comp) {
            return Err(BridgeCutResult::NestingLoop.into());
        }
        let length = inner.duration.0;
        let multicam = inner.is_multicam();
        // A multicam comp goes down as its picture and its sound, linked.
        if multicam {
            let target = target.map(|layer| layer.id());
            return self.place_multicam(
                target,
                comp,
                Rational::ZERO,
                length,
                at_frame,
                false,
                None,
                None,
            );
        }
        let at = self.time_on(target.as_ref().map(LayerReference::id), at_frame.max(0))?;
        let target = match target {
            Some(layer) => Some(self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?),
            None => None,
        };
        let clip = Clip::new(ClipSource::Comp(comp), Rational::ZERO, length, at, length);
        self.place_components(comp, target, vec![clip])?;
        self.commit()
    }

    fn place_components(&mut self, comp: Uuid, target: Option<usize>, clips: Vec<Clip>) -> Cut {
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        if doc.would_nest_itself(self.comp.id, comp) {
            return Err(BridgeCutResult::NestingLoop.into());
        }
        let inner = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
        let (width, height) = (f64::from(inner.width), f64::from(inner.height));
        let has_audio = crate::editorial_placement::composition_has_audio(doc, &self.comp, inner);
        let at = clips.first().ok_or(BridgeError::InvalidTime)?.place_start;
        let end = clips.last().ok_or(BridgeError::InvalidTime)?.place_end();
        let (picture, sound) = if target.is_some_and(|index| self.rows[index].audio_only) {
            if !has_audio {
                return Err(BridgeCutResult::WrongLayer.into());
            }
            (None, target)
        } else {
            let picture = Some(target.unwrap_or_else(|| {
                self.add_row(None, false, self.comp.width.into(), self.comp.height.into())
            }));
            let sound = has_audio.then(|| {
                self.sound_landing(picture, at, end, false, &[])
                    .unwrap_or_else(|| self.add_row(None, true, width, height))
            });
            (picture, sound)
        };
        if picture
            .into_iter()
            .chain(sound)
            .any(|r| self.rows[r].locked)
        {
            return Err(BridgeCutResult::Locked.into());
        }
        let mut overlaps = Vec::new();
        let mut shift = Rational::ZERO;
        let clocks = GroupClocks::new(&self.comp);
        for r in picture.into_iter().chain(sound) {
            let on = target.map(|i| self.rows[i].id);
            let start = self.on_clock(&clocks, on, self.rows[r].id, at)?;
            let by = start.checked_sub(at)?;
            let until = end.checked_add(by)?;
            if self.rows[r].clips.iter().any(|c| covers(c, start, until)) {
                overlaps.push(r);
            }
            if Some(r) == sound {
                shift = by;
            }
        }
        let canvas = (self.comp.width.into(), self.comp.height.into());
        let mut insert = |row: usize, mut clip: Clip| {
            if Some(row) == picture && (width, height) != canvas && clip.placement.is_none() {
                clip.placement = Some(Box::new(PicturePlacement::new(
                    (width, height),
                    canvas,
                    Sizing::Original,
                )));
            }
            clip.audible = Some(row) == sound;
            let dropped = clip.id;
            let clips = &mut self.rows[row].clips;
            clips.push(clip);
            if overlaps.contains(&row) {
                *clips = self.divisions.overwrite(clips, dropped).into();
            }
        };
        for mut clip in clips {
            if let (Some(_), Some(audio)) = (picture, sound) {
                clip.link = Some(Uuid::now_v7());
                let mut mate = clip.clone();
                mate.renew();
                mate.place_start = mate.place_start.checked_add(shift)?;
                insert(audio, mate);
            }
            if let Some(row) = picture.or(sound) {
                insert(row, clip);
            }
        }
        Ok(())
    }

    /// Put one clip of composition `comp` down for each of `copies`, one after
    /// another from `at_frame`, on a new picture Sequence layer at the top.
    /// Each holds the values it is given and runs for the seconds it is
    /// given, or as long as the composition. What placing a graphics
    /// template's data rows does in Cut.
    pub(super) fn place_copies(
        mut self,
        comp: Uuid,
        at_frame: i64,
        copies: Vec<(Option<lumit_core::model::EffectInstance>, Option<f64>)>,
    ) -> Cut {
        if self.inside(comp)? || copies.is_empty() {
            return Err(BridgeCutResult::WrongLayer.into());
        }
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        let length = doc.comp(comp).ok_or(BridgeError::InvalidComp)?.duration.0;
        let mut at = self.time(at_frame.max(0))?;
        let mut clips = Vec::with_capacity(copies.len());
        let fps = self.comp.frame_rate.fps();
        for (inputs, seconds) in copies {
            let long = match seconds {
                Some(seconds) => self.time((seconds * fps).round().max(1.0) as i64)?,
                None => length,
            };
            let mut clip = Clip::new(ClipSource::Comp(comp), Rational::ZERO, long, at, long);
            clip.inputs = inputs;
            clips.push(clip);
            at = at.checked_add(long)?;
        }
        self.place_components(comp, None, clips)?;
        self.commit()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn fit_to_fill(
        self,
        target: Option<Uuid>,
        footage: &FootageReference,
        source_in: BridgeRational,
        source_out: BridgeRational,
        linked: bool,
        arrival: BridgeStreamsArrival,
        destination: Option<BridgeSpan>,
    ) -> Cut {
        let (start, end) = if let Some(span) = destination {
            (
                Rational::new(span.in_point.num, span.in_point.den)?,
                Rational::new(span.out_point.num, span.out_point.den)?,
            )
        } else if let Some((start, end)) = self.comp.work_area {
            (start.0, end.0)
        } else {
            return Err(BridgeCutResult::Nothing.into());
        };
        let (insert, at_frame) = (false, 0);
        self.place(
            target,
            footage,
            source_in,
            source_out,
            at_frame,
            insert,
            linked,
            arrival,
            Some((start, end)),
        )
    }
}

/// [`Edit::fit_to_fill`] as one edit on `of`.
#[allow(clippy::too_many_arguments)]
#[frb(ignore)]
pub(crate) fn fit_clip(
    of: &CompositionReference,
    target: Option<Uuid>,
    footage: &FootageReference,
    source_in: BridgeRational,
    source_out: BridgeRational,
    linked: bool,
    arrival: BridgeStreamsArrival,
    destination: Option<BridgeSpan>,
) -> Result<BridgeCutResult, BridgeError> {
    cut(of, |edit| {
        edit.fit_to_fill(
            target,
            footage,
            source_in,
            source_out,
            linked,
            arrival,
            destination,
        )
    })
}

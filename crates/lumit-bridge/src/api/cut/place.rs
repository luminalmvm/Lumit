pub mod adjustment;
pub mod graphics;
pub mod nodes;
pub mod timeline;

use super::*;
use crate::api::layer::BridgeSpan;
use lumit_core::anim::Property;
use lumit_core::model::{EffectInstance, EffectValue};
use std::collections::HashSet;

fn picture_fit(
    clip: Uuid,
    source: (f64, f64),
    canvas: (f64, f64),
    row_anchor: (f64, f64),
) -> Option<EffectInstance> {
    let centre = (source.0 * 0.5, source.1 * 0.5);
    let scale = (canvas.0 / source.0).min(canvas.1 / source.1) * 100.0;
    if (scale - 100.0).abs() < f64::EPSILON && centre == row_anchor {
        return None;
    }
    let mut effect = crate::api::layer::clip_transform::new_intrinsic(clip, source.0, source.1)?;
    for (id, value) in [
        ("anchor_x", centre.0),
        ("anchor_y", centre.1),
        ("position_x", row_anchor.0),
        ("position_y", row_anchor.1),
        ("scale_x", scale),
        ("scale_y", scale),
    ] {
        if let Some(param) = effect.params.iter_mut().find(|param| param.id == id) {
            param.value = EffectValue::Float(Property::fixed(value));
        }
    }
    Some(effect)
}

#[cfg(test)]
#[test]
#[allow(clippy::expect_used)]
fn fitting_2k_uses_a_uniform_scale_and_the_track_anchor() {
    let canvas = (1920.0, 1080.0);
    for row_x in [960.0, 1024.0] {
        let effect =
            picture_fit(Uuid::now_v7(), (2048.0, 1080.0), canvas, (row_x, 540.0)).expect("fit");
        for (name, value) in [
            ("anchor_x", 1024.0),
            ("position_x", row_x),
            ("scale_x", 93.75),
            ("scale_y", 93.75),
        ] {
            assert_eq!(
                effect.param(name),
                Some(&EffectValue::Float(Property::fixed(value)))
            );
        }
    }
    assert!(picture_fit(Uuid::now_v7(), canvas, canvas, (960.0, 540.0)).is_none());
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

impl CompositionReference {
    pub fn footage_landings(
        &self,
        action: BridgeSelectionEdit,
        revision: u64,
    ) -> Result<Vec<BridgeClipLanding>, BridgeError> {
        let BridgeSelectionEdit::Place {
            footage,
            target,
            at_frame,
            across,
            sound_only,
            linked,
            arrival,
        } = action
        else {
            return Err(BridgeError::InvalidItem);
        };
        let plan = Edit::open(self).and_then(|mut edit| {
            if edit.revision != revision {
                return Err(BridgeCutResult::Stale.into());
            }
            edit.place_selection(
                &footage, target, at_frame, across, sound_only, linked, arrival,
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
    target: Option<Uuid>,
    sound_target: Option<Uuid>,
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
    fn fit_picture(&self, row: usize, clip: &mut Clip, size: (f64, f64)) -> Cut {
        let row = &self.rows[row];
        let layer = row
            .fresh
            .as_ref()
            .or_else(|| self.comp.layers.iter().find(|layer| layer.id == row.id))
            .ok_or(BridgeError::InvalidLayer)?;
        let local = clip.place_start.checked_sub(row.offset)?.to_f64();
        let anchor = (
            layer.transform.anchor_x.value_at(local),
            layer.transform.anchor_y.value_at(local),
        );
        let canvas = (f64::from(self.comp.width), f64::from(self.comp.height));
        if let Some(fit) = picture_fit(clip.id, size, canvas, anchor) {
            clip.effects.insert(0, fit);
        }
        Ok(())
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
        if first.is_negative()
            || !source.still() && source.duration.is_some_and(|length| last > length)
        {
            return Err(BridgeCutResult::Limit.into());
        }
        if !row.audio_only
            && !clip
                .effects
                .iter()
                .any(|e| e.effect.match_name == "transform")
        {
            let (_, width, height) = source.span_and_size(&self.comp);
            self.fit_picture(r, &mut clip, (width, height))?;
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
        self.companion_landing(picture, true, at, end, insert, reserved)
    }

    fn companion_landing(
        &self,
        primary: Option<usize>,
        sound: bool,
        at: Rational,
        end: Rational,
        insert: bool,
        reserved: &[Option<usize>],
    ) -> Option<usize> {
        let links: HashSet<_> = primary
            .into_iter()
            .flat_map(|r| self.rows[r].clips.iter().filter_map(Clip::component_link))
            .collect();
        let open = || {
            self.rows.iter().enumerate().filter(|(index, row)| {
                row.audio_only == sound && row.ripples() && !reserved.contains(&Some(*index))
            })
        };
        let paired = open().find(|(_, row)| {
            row.clips
                .iter()
                .any(|clip| clip.component_link().is_some_and(|id| links.contains(&id)))
        });
        paired
            .or_else(|| {
                open().find(|(_, row)| {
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
        let source_out = Rational::new(source_out.num, source_out.den)?;
        let (at, end) = match span {
            Some(span) => span,
            None => {
                let at = self.time(at_frame.max(0))?;
                (at, at.checked_add(source_out.checked_sub(source_in)?)?)
            }
        };
        self.land_footage(
            FootagePlacement {
                target,
                sound_target: None,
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
    pub(super) fn place_selection(
        &mut self,
        items: &[FootageReference],
        target: Option<LayerReference>,
        at_frame: i64,
        across: bool,
        sound_only: bool,
        linked: bool,
        arrival: BridgeStreamsArrival,
    ) -> Cut<Vec<BridgeClipLanding>> {
        if items.is_empty() {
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
        let mut at = self.time(at_frame.max(0))?;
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
        for footage in items {
            let source = self.footage_source(&doc, file.as_deref(), footage)?;
            let item = footage.id();
            let trim = doc.footage_trims.get(&item).filter(|_| !source.still());
            let source_in = trim.and_then(|t| t.in_point).unwrap_or(Rational::ZERO);
            let source_out = trim
                .and_then(|t| t.out_point)
                .or_else(|| {
                    source
                        .duration
                        .filter(|&n| n > Rational::ZERO && !source.still())
                })
                .unwrap_or(Rational::new(5, 1)?);
            let end = at.checked_add(source_out.checked_sub(source_in)?)?;
            let video = !sound_only && source.picture();
            if !video && !source.sound() {
                return Err(BridgeCutResult::MissingStreams.into());
            }
            let sound_target = sound.filter(|_| video && source.sound());
            if video && picture.is_none() {
                if let Some(r) = sound_target.and_then(|id| self.row_of(id)) {
                    picture = self
                        .companion_landing(Some(r), false, at, end, false, &[])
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
                    target: *onto,
                    sound_target,
                    item,
                    source_in,
                    source_out,
                    at,
                    end,
                    insert: false,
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
                    start_frame: self.comp.frame_rate.nearest_frame_at(CompTime(at)),
                    end_frame: self.comp.frame_rate.nearest_frame_at(CompTime(end)),
                });
            }
            if across {
                *onto = None;
            } else {
                *onto = placed.first().map(|&r| self.rows[r].id);
                at = end;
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
            target,
            sound_target,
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
        let sound = source.sound();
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
            landings.push(self.sound_landing(
                if n == 0 { picture_row } else { None },
                at,
                end,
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
        if insert {
            // A clip the point falls inside is cut there, so its later half
            // moves along with everything after it.
            for r in &rows {
                self.rows[*r].exclude_from_ripple = false;
            }
            self.razor(&rows, at, linked)?;
            self.ripple(at, fills)?;
        }
        let link = (rows.len() > 1).then(Uuid::now_v7);
        // The picture clip first where there is one, then a clip to each
        // sound row, in the order the streams were given their rows.
        let picture_plays = picture_row.map(|_| AudioStreams::default());
        let plays = picture_plays
            .into_iter()
            .chain(on_sound_rows.iter().cloned());
        for (r, plays) in rows.iter().copied().zip(plays) {
            let mut clip = Clip::new(ClipSource::Footage(item), source_in, source_out, at, length);
            if fills != length {
                clip = clip.stretched(at, end).ok_or(BridgeCutResult::Limit)?;
            }
            clip.link = link;
            clip.audio_streams = plays;
            clip.audible = picture_row != Some(r);
            if picture_row == Some(r) {
                self.fit_picture(r, &mut clip, (width, height))?;
            }
            let row = &mut self.rows[r];
            let dropped = clip.id;
            row.clips.push(clip);
            row.clips = self.divisions.overwrite(&row.clips, dropped).into();
        }
        Ok(rows)
    }

    pub(super) fn place_comp(
        mut self,
        target: Option<LayerReference>,
        comp: Uuid,
        at_frame: i64,
    ) -> Cut {
        let doc = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        let inner = doc.comp(comp).ok_or(BridgeError::InvalidComp)?;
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
        let at = self.time(at_frame.max(0))?;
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
            let picture = Some(target.unwrap_or_else(|| self.add_row(None, false, width, height)));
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
        let overlaps = picture
            .into_iter()
            .chain(sound)
            .filter(|r| self.rows[*r].clips.iter().any(|c| covers(c, at, end)))
            .collect::<Vec<_>>();
        let mut insert = |row: usize, mut clip: Clip| {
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
        if copies.is_empty() {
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

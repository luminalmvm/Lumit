pub mod adjustment;
pub mod graphics;
pub mod nodes;
pub mod timeline;

use super::*;
use crate::api::layer::BridgeSpan;
use lumit_core::anim::Property;
use lumit_core::model::{EffectInstance, EffectValue};
use std::collections::HashSet;

pub(crate) fn track_name<'a>(names: impl IntoIterator<Item = &'a str>, audio_only: bool) -> String {
    let prefix = if audio_only {
        "Audio Track "
    } else {
        "Video Track "
    };
    let taken: HashSet<_> = names.into_iter().collect();
    (1..)
        .map(|n| format!("{prefix}{n}"))
        .find(|name| !taken.contains(name.as_str()))
        .unwrap_or_else(|| format!("{prefix}1"))
}

fn picture_fit(
    source: (f64, f64),
    canvas: (f64, f64),
    row_anchor: (f64, f64),
) -> Option<EffectInstance> {
    let centre = (source.0 * 0.5, source.1 * 0.5);
    let scale = (canvas.0 / source.0).min(canvas.1 / source.1) * 100.0;
    if (scale - 100.0).abs() < f64::EPSILON && centre == row_anchor {
        return None;
    }
    let mut effect = lumit_core::fx::builtins::instantiate("transform")?;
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
        let effect = picture_fit((2048.0, 1080.0), canvas, (row_x, 540.0)).expect("fit");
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
    assert!(picture_fit(canvas, canvas, (960.0, 540.0)).is_none());
}

impl Edit<'_> {
    /// What a new row is called: Picture or Sound, and the first number no
    /// layer in the composition, or made by this edit, already has with it.
    pub(super) fn row_name(&self, audio_only: bool) -> String {
        let made = self.rows.iter().filter_map(|r| r.fresh.as_ref());
        track_name(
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
        let links: HashSet<_> = picture
            .into_iter()
            .flat_map(|r| self.rows[r].clips.iter().filter_map(|clip| clip.link))
            .collect();
        let open = || {
            self.rows.iter().enumerate().filter(|(index, row)| {
                row.audio_only && row.ripples() && !reserved.contains(&Some(*index))
            })
        };
        let paired = open().find(|(_, row)| {
            row.clips
                .iter()
                .any(|clip| clip.link.is_some_and(|id| links.contains(&id)))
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
            target, footage, source_in, source_out, at_frame, insert, linked, arrival, span, None,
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
        replace_one: Option<(Uuid, Option<Uuid>)>,
    ) -> Cut {
        let source_in = Rational::new(source_in.num, source_in.den)?;
        let source_out = Rational::new(source_out.num, source_out.den)?;
        let length = source_out.checked_sub(source_in)?;
        if source_in.is_negative() || length <= Rational::ZERO {
            return Err(BridgeError::InvalidTime.into());
        }
        let (at, end) = match span {
            Some(span) => span,
            None => {
                let at = self.time(at_frame.max(0))?;
                (at, at.checked_add(length)?)
            }
        };
        let fills = end.checked_sub(at)?;
        if fills <= Rational::ZERO {
            return Err(BridgeError::InvalidTime.into());
        }
        let item = footage.id();
        let (name, picture, sound, streams, (_, width, height)) = {
            let proj = self.of.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = state.store.snapshot();
            let Some(ProjectItem::Footage(f)) = doc.item(item) else {
                return Err(BridgeError::InvalidItem.into());
            };
            (
                f.name.clone(),
                CompositionReference::has_picture(&state, f),
                has_sound(&state, f),
                crate::streams::of_item(&state, f),
                CompositionReference::footage_span_and_size(&state, f, &self.comp),
            )
        };
        // What each clip that sounds plays: the first stream as ever, every
        // stream mixed, or a clip to a stream.
        let sounds = arrival.sounds(streams.len());
        let target = match target {
            Some(layer) => Some(self.row_of(layer).ok_or(BridgeError::NotSequence)?),
            None => None,
        };

        // Dropped on a sound row, a file gives its sound and nothing else.
        let onto_sound = target.is_some_and(|r| self.rows[r].audio_only);
        if replace_one.is_some() && !onto_sound && !picture {
            return Err(BridgeCutResult::WrongLayer.into());
        }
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
        let on_sound_rows: &[AudioStreams] = match (sound, replace_one, onto_sound) {
            (true, None, _) => &sounds,
            (true, Some(_), true) => &sounds[..sounds.len().min(1)],
            _ => &[],
        };
        // A row there already for each, where one will do, and `None` where
        // one has to be made.
        let mut landings: Vec<Option<usize>> = Vec::with_capacity(on_sound_rows.len());
        for n in 0..on_sound_rows.len() {
            if n == 0 && onto_sound {
                landings.push(target);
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
                [place] if n > 0 => Some(crate::streams::split_name(&name, *place, &streams)),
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
        if rows.iter().any(|r| self.rows[*r].locked) {
            return Err(BridgeCutResult::Locked.into());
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
        for (r, plays) in rows.into_iter().zip(plays) {
            let mut clip = Clip::new(ClipSource::Footage(item), source_in, source_out, at, length);
            if fills != length {
                clip = clip.stretched(at, end).ok_or(BridgeCutResult::Limit)?;
            }
            clip.link = replace_one.map_or(link, |(_, link)| link);
            clip.audio_streams = plays;
            clip.audible = picture_row != Some(r);
            if picture_row == Some(r) {
                let row = &self.rows[r];
                let layer = row
                    .fresh
                    .as_ref()
                    .or_else(|| self.comp.layers.iter().find(|layer| layer.id == row.id));
                if let Some(layer) = layer {
                    let local = at.checked_sub(row.offset)?.to_f64();
                    let anchor = (
                        layer.transform.anchor_x.value_at(local),
                        layer.transform.anchor_y.value_at(local),
                    );
                    clip.effects.extend(picture_fit(
                        (width, height),
                        (f64::from(self.comp.width), f64::from(self.comp.height)),
                        anchor,
                    ));
                }
            }
            let row = &mut self.rows[r];
            if let Some((id, _)) = replace_one {
                row.clips.retain(|c| c.id != id);
                clip.id = id;
            }
            let dropped = clip.id;
            row.clips.push(clip);
            row.clips = self.divisions.overwrite(&row.clips, dropped).into();
        }
        Ok(())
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
        if lumit_core::sequence::ownership::contains_source(doc, comp, self.comp.id) {
            return Err(BridgeCutResult::WrongLayer.into());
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
        if comp == self.comp.id || copies.is_empty() {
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

    /// **Replace**: the source from `source_in` over `clip`, which keeps its
    /// row, its place and its length. `Limit` when the file runs out first.
    pub(super) fn replace(
        mut self,
        clip: Uuid,
        footage: &FootageReference,
        source_in: BridgeRational,
        linked: bool,
        arrival: BridgeStreamsArrival,
    ) -> Cut {
        let (r, c) = self.find(clip)?;
        let old = &self.rows[r].clips[c];
        let (row, at, length) = (self.rows[r].id, old.place_start, old.place_duration);
        let replace_one = (!linked || old.link.is_none()).then_some((clip, old.link));
        let out = Rational::new(source_in.num, source_in.den)?.checked_add(length)?;
        if self.media_length(footage)?.is_some_and(|media| out > media) {
            return Err(BridgeCutResult::Limit.into());
        }
        let source_out = BridgeRational {
            num: out.num(),
            den: out.den(),
        };
        let span = Some((at, at.checked_add(length)?));
        let (insert, at_frame) = (false, 0);
        self.place_only(
            Some(row),
            footage,
            source_in,
            source_out,
            at_frame,
            insert,
            linked,
            arrival,
            span,
            replace_one,
        )?;
        self.commit()
    }

    /// **Fit to fill**: the source from `source_in` to `source_out` over a
    /// destination span, at whatever speed fills it, overwriting what is there.
    /// The work area supplies the span when no destination is passed.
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

    /// How long `footage` runs, or `None` for a still or a file that has not
    /// been read, which run as long as they are asked.
    fn media_length(&self, footage: &FootageReference) -> Cut<Option<Rational>> {
        let proj = self.of.project()?;
        let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
        let doc = state.store.snapshot();
        let item = footage.id();
        if let Some(ProjectItem::Footage(f)) = doc.item(item) {
            if is_still(&state, f) {
                return Ok(None);
            }
        }
        Ok(clip_source_duration(
            &state,
            &doc,
            ClipSource::Footage(item),
        ))
    }
}

/// [`Edit::replace`] as one edit on `of`.
#[frb(ignore)]
pub(crate) fn replace_clip(
    of: &CompositionReference,
    clip: Uuid,
    footage: &FootageReference,
    source_in: BridgeRational,
    linked: bool,
    arrival: BridgeStreamsArrival,
) -> Result<BridgeCutResult, BridgeError> {
    cut(of, |edit| {
        edit.replace(clip, footage, source_in, linked, arrival)
    })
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

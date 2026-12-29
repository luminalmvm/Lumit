//! Pasting in the Cut workspace: the clips last copied go down again, on the
//! rows they came from or beside a chosen one.

use super::*;
use lumit_core::store::commit::PendingEdit;

impl Edit<'_> {
    pub(super) fn insert_clipboard(
        self,
        held: Vec<Held>,
        at_frame: i64,
        target: Option<LayerReference>,
        duration: Option<Rational>,
        end_frame: &mut i64,
    ) -> Cut {
        let length = duration.or_else(|| held.iter().map(|h| h.clip.place_end()).max());
        let lead = held.iter().map(|h| (h.sound, h.lane)).min();
        let (Some(length), Some((sound, lane))) = (length, lead) else {
            return Err(BridgeCutResult::Nothing.into());
        };
        let of_kind: Vec<usize> = (0..self.rows.len())
            .filter(|r| self.rows[*r].audio_only == sound)
            .collect();
        let end = at_frame.saturating_add(self.frame_up(length)?);
        let target = target.or_else(|| {
            of_kind
                .get(lane)
                .map(|r| LayerReference::new(self.of.project_id(), self.comp.id, self.rows[*r].id))
        });
        let on = target
            .as_ref()
            .map(LayerReference::id)
            .filter(|_| duration.is_none());
        let at = self.time_on(on, at_frame)?;
        self.paste_held(held, at, target, Some((on, length)), end_frame)?;
        *end_frame = end;
        Ok(())
    }

    pub(super) fn paste(
        mut self,
        at_frame: i64,
        target: Option<LayerReference>,
        end_frame: &mut i64,
    ) -> Cut {
        let at = self.time(at_frame.max(0))?;
        let (held, _) = self.copied()?;
        self.paste_held(held, at, target, None, end_frame)
    }

    pub(super) fn clipboard(&self, held: Vec<Held>, length: Option<Rational>) -> Cut<Clipboard> {
        let project = self.of.project()?;
        let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
        Ok(Clipboard {
            from: self.base.clone().ok_or(BridgeError::InvalidComp)?,
            name: crate::arrivals::name(&state),
            held,
            length,
        })
    }

    /// The clips last copied, naming items of this project.
    pub(super) fn copied(&mut self) -> Cut<(Vec<Held>, Option<Rational>)> {
        let copied = COPIED.lock().map_err(|_| BridgeError::ReadFailed)?.clone();
        let mut copied = copied.ok_or(BridgeCutResult::Nothing)?;
        let doc = self.base.clone().ok_or(BridgeError::InvalidComp)?;
        let on_a_layer = |h: &Held| {
            let clips = std::iter::once(h.clip.clone()).collect();
            let place = lumit_core::model::TransformGroup::default();
            crate::edits::base_layer(
                String::new(),
                LayerKind::Sequence { clips },
                self.comp.duration.0,
                place,
            )
        };
        let layers = copied.held.iter().map(on_a_layer).collect();
        let (layers, ops) =
            crate::arrivals::layers(&doc, &copied.from, self.comp.clone(), layers, &copied.name)
                .ok_or(BridgeCutResult::Nothing)?;
        for (held, layer) in copied.held.iter_mut().zip(layers) {
            if let LayerKind::Sequence { clips } = &layer.kind {
                held.clip = clips.first().ok_or(BridgeCutResult::Nothing)?.clone();
            }
        }
        if !ops.is_empty() {
            let pending = PendingEdit::over(doc, self.revision)
                .stage(Op::Batch { ops })
                .map_err(BridgeError::OpError)?;
            self.base = Some(pending.snapshot());
            self.brought = Some(pending);
        }
        Ok((copied.held, copied.length))
    }

    /// Put `held` down with the earliest of them at `at`, as a paste does.
    pub(super) fn paste_held(
        mut self,
        mut held: Vec<Held>,
        at: Rational,
        target: Option<LayerReference>,
        insert: Option<(Option<Uuid>, Rational)>,
        end_frame: &mut i64,
    ) -> Cut {
        let on = insert.and_then(|(on, _)| on);
        let mut starts = self.row_times(on, at)?;
        let of_lane = |sound: bool, lane: usize| {
            held.iter()
                .filter_map(move |h| ((h.sound, h.lane) == (sound, lane)).then_some(&h.clip))
        };

        type Lane = ((bool, usize), (f64, f64), Option<usize>);
        let mut lanes: Vec<Lane> = Vec::new();
        {
            let proj = self.of.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = self.base.as_deref().ok_or(BridgeError::InvalidComp)?;
            let mut sources = crate::editorial_placement::sources::Sources::new(state.path.clone());
            drop(state);
            let mut keys: Vec<(bool, usize)> = held.iter().map(|h| (h.sound, h.lane)).collect();
            keys.sort_unstable();
            keys.dedup();
            for (sound, lane) in keys {
                let mut look = None;
                for clip in of_lane(sound, lane) {
                    let size = match clip.source {
                        ClipSource::Comp(id) => {
                            let inner = doc.comp(id).ok_or(BridgeCutResult::Nothing)?;
                            if doc.would_nest_itself(self.comp.id, id) {
                                return Err(BridgeCutResult::WrongLayer.into());
                            }
                            (f64::from(inner.width), f64::from(inner.height))
                        }
                        ClipSource::Footage(id) => {
                            let Some(ProjectItem::Footage(_)) = doc.item(id) else {
                                return Err(BridgeCutResult::Nothing.into());
                            };
                            let (_, w, h) = sources.get(doc, clip.source).span_and_size(&self.comp);
                            (w, h)
                        }
                        ClipSource::Adjustment => {
                            (f64::from(self.comp.width), f64::from(self.comp.height))
                        }
                        ClipSource::Solid(id) => {
                            let sd = doc.solid(id).ok_or(BridgeCutResult::Nothing)?;
                            (f64::from(sd.width), f64::from(sd.height))
                        }
                    };
                    look.get_or_insert(size);
                }
                lanes.extend(look.map(|look| ((sound, lane), look, None)));
            }
        }
        if lanes.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let of_kind = |sound: bool| -> Vec<usize> {
            let kind = |r: &usize| self.rows[*r].audio_only == sound;
            (0..self.rows.len()).filter(kind).collect()
        };
        let (pictures, sounds) = (of_kind(false), of_kind(true));
        let target = match target {
            Some(layer) => {
                let r = self.row_of(layer.id()).ok_or(BridgeError::NotSequence)?;
                let sound = self.rows[r].audio_only;
                let lane = lanes
                    .iter()
                    .find_map(|((kind, lane), ..)| (*kind == sound).then_some(*lane))
                    .ok_or(BridgeCutResult::WrongLayer)?;
                let rows = if sound { &sounds } else { &pictures };
                rows.iter()
                    .position(|o| *o == r)
                    .map(|to| (sound, lane, to))
            }
            None => None,
        };
        let mut next_sound = 0;
        for ((sound, lane), _, landing) in &mut lanes {
            let rows = if *sound { &sounds } else { &pictures };
            *landing = match target {
                // As a move chooses rows: the lanes of the lead clip's kind
                // cross as many layers as it does, and the rest keep theirs.
                Some((kind, lead, to)) if *sound == kind => rows.get(*lane - lead + to).copied(),
                Some(_) => rows.get(*lane).copied(),
                // As a placed clip chooses them: a sound lane takes the first
                // sound layer with room, below the one the lane above took,
                // and a picture lane a layer of its own.
                None if *sound => {
                    let free = |i: &usize| {
                        let row = &self.rows[rows[*i]];
                        let mut mine = of_lane(*sound, *lane);
                        !row.locked
                            && !mine.any(|m| {
                                let offset = starts[rows[*i]];
                                let Ok(start) = m.place_start.checked_add(offset) else {
                                    return true;
                                };
                                let Ok(end) = m.place_end().checked_add(offset) else {
                                    return true;
                                };
                                row.clips.iter().any(|c| covers(c, start, end))
                            })
                    };
                    let found = (next_sound..rows.len()).find(free);
                    next_sound = found.map_or(rows.len(), |i| i + 1);
                    found.map(|i| rows[i])
                }
                None => None,
            };
            if landing.is_some_and(|r| self.rows[r].locked) {
                return Err(BridgeCutResult::Locked.into());
            }
        }
        // A lane with no layer gets one. A picture layer missing below the
        // ones a target counted from goes under the last of them, and the
        // bottom lane is made first, so each lands above the one before it
        // and the lanes keep their order.
        let under = pictures.last().and_then(|r| {
            let id = self.rows[*r].id;
            self.comp.layers.iter().position(|l| l.id == id)
        });
        let (width, height) = (f64::from(self.comp.width), f64::from(self.comp.height));
        for ((sound, _), (w, h), landing) in lanes.iter_mut().rev() {
            if landing.is_some() {
                continue;
            }
            let (w, h) = if *sound { (width, height) } else { (*w, *h) };
            let made = self.add_row(None, *sound, w, h);
            if let (false, Some(_), Some(under)) = (*sound, target, under) {
                self.rows[made].at = under + 1;
            }
            *landing = Some(made);
        }

        for excerpt in held.chunk_by_mut(|a, b| a.excerpt == b.excerpt) {
            self.divisions
                .duplicate(excerpt.iter_mut().map(|h| &mut h.clip));
        }
        let mut lifted = Vec::with_capacity(held.len());
        let mut last = at;
        if starts.len() < self.rows.len() {
            let clocks = GroupClocks::new(&self.comp);
            let start = self.on_clock(&clocks, on, self.rows[starts.len()].id, at)?;
            starts.resize(self.rows.len(), start);
        }
        for mut h in held {
            let lane = lanes.iter().find(|(key, ..)| *key == (h.sound, h.lane));
            let Some((.., Some(row))) = lane else {
                return Err(BridgeCutResult::WrongLayer.into());
            };
            last = last.max(at.checked_add(h.clip.place_end())?);
            h.clip.place_start = starts[*row].checked_add(h.clip.place_start)?;
            lifted.push((*row, h.clip));
        }
        if let Some((_, length)) = insert {
            for (r, _) in &lifted {
                self.rows[*r].exclude_from_ripple = false;
            }
            let open: Vec<_> = (0..self.rows.len())
                .filter(|r| self.rows[*r].ripples())
                .collect();
            self.razor_each(on, &open, at, false)?;
            self.ripple_from(on, at, length)?;
        }
        sequence::edit::cues::Destinations::place(&self.rows, &mut lifted);
        self.land(lifted, false)?;
        *end_frame = self.frame_up(last)?;
        self.commit()
    }
}

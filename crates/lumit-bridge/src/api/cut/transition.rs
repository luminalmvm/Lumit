//! What an overlap on a picture row is: which Transition effect the incoming
//! clip names, set on purpose or taken by an overlap a drag has just made.

use super::*;
use lumit_core::model::EffectInstance;
use lumit_core::sequence::transition;
use std::collections::HashMap;

/// A Sequence layer's clips as the document holds them, for comparing with what
/// an edit is about to write.
#[frb(ignore)]
fn stored<'c>(comp: &'c Composition, row: Uuid) -> &'c [Clip] {
    comp.layers
        .iter()
        .find(|l| l.id == row)
        .and_then(|l| match &l.kind {
            LayerKind::Sequence { clips } => Some(clips.as_slice()),
            _ => None,
        })
        .unwrap_or(&[])
}

#[frb(ignore)]
fn incoming_overlaps(clips: &[Clip]) -> HashMap<Uuid, Uuid> {
    let mut order: Vec<usize> = (0..clips.len()).collect();
    order.sort_by_key(|&i| clips[i].place_start);
    let mut result = HashMap::new();
    let mut active: Vec<(usize, Rational)> = Vec::new();
    let mut remaining = order.as_slice();
    while let Some(&first) = remaining.first() {
        let start = clips[first].place_start;
        let count = remaining.partition_point(|&i| clips[i].place_start == start);
        let (group, later) = remaining.split_at(count);
        remaining = later;
        active.retain(|&(_, end)| end > start);
        active.extend(group.iter().map(|&i| (i, clips[i].place_end())));
        for &i in group {
            let end = clips[i].place_end();
            let outgoing = active
                .iter()
                .filter(|&&(j, other_end)| {
                    clips[j].id != clips[i].id && start < other_end && other_end <= end
                })
                .map(|&(j, _)| j)
                .min();
            if let Some(j) = outgoing {
                result.insert(clips[i].id, clips[j].id);
            }
        }
    }
    result
}

/// An overlap an edit has made or kept: its two clips, outgoing first, their
/// links, and the span it covered before the edit and covers now.
#[frb(ignore)]
struct Span {
    ids: (Uuid, Uuid),
    links: (Option<Uuid>, Option<Uuid>),
    was: (Rational, Rational),
    now: (Rational, Rational),
}

#[frb(ignore)]
impl Span {
    /// The overlap of `outgoing` and `incoming` as they were and as `now`
    /// holds them.
    fn of(outgoing: &Clip, incoming: &Clip, now: &[Clip]) -> Option<Self> {
        let out = now.iter().find(|c| c.id == outgoing.id)?;
        let inc = now.iter().find(|c| c.id == incoming.id)?;
        Some(Span {
            ids: (outgoing.id, incoming.id),
            links: (outgoing.link, incoming.link),
            was: (incoming.place_start, outgoing.place_end()),
            now: (inc.place_start, out.place_end()),
        })
    }
}

impl Edit<'_> {
    /// Fade an edge with nothing across it. When its linked clip has an
    /// overlap on another row and the edge sat inside it, the edge goes where
    /// the overlap now ends, as far as its media and the next clip allow, and
    /// the fade spans the overlap. Otherwise it fades on its own for `length`.
    fn fade_alone(&mut self, id: Uuid, end_edge: bool, length: Rational, spans: &[Span]) -> Cut {
        let (r, c) = self.find(id)?;
        let this = self.rows[r].clips[c].clone();
        let (clip, seconds) = self
            .following(&this, end_edge, spans)?
            .unwrap_or((this, length));
        let slot = &mut self.rows[r].clips[c];
        *slot = clip;
        let seconds = seconds.max(Rational::ZERO).min(slot.place_duration);
        if seconds.is_zero() {
            slot.edges[usize::from(end_edge)] = None;
        }
        if end_edge {
            slot.fade_out.seconds = seconds;
        } else {
            slot.fade_in.seconds = seconds;
        }
        Ok(())
    }

    /// `this` with its edge carried to where its linked clip's overlap now
    /// ends, and how long the fade across that overlap is, or `None` when no
    /// overlap held the edge or the edge cannot go there.
    fn following(
        &self,
        this: &Clip,
        end_edge: bool,
        spans: &[Span],
    ) -> Cut<Option<(Clip, Rational)>> {
        let id = this.id;
        let edge = if end_edge {
            this.place_end()
        } else {
            this.place_start
        };
        let held = spans.iter().find(|s| {
            let (link, other) = if end_edge {
                (s.links.0, s.ids.0)
            } else {
                (s.links.1, s.ids.1)
            };
            this.link.is_some() && link == this.link && other != id
        });
        let Some(span) = held.filter(|s| s.was.0 <= edge && edge <= s.was.1) else {
            return Ok(None);
        };
        let (r, _) = self.find(id)?;
        let clips = &self.rows[r].clips;
        let mut target = if end_edge { span.now.1 } else { span.now.0 };
        if end_edge && target > edge {
            let next = clips.iter().filter(|o| o.id != id && o.place_start >= edge);
            target = next.map(|o| o.place_start).fold(target, Rational::min);
            if let Some(room) = self.room(this, false)? {
                target = target.min(edge.checked_add(room)?);
            }
        } else if !end_edge && target < edge {
            let before = clips.iter().filter(|o| o.id != id && o.place_end() <= edge);
            target = before.map(Clip::place_end).fold(target, Rational::max);
            if let Some(room) = self.room(this, true)? {
                target = target.max(edge.checked_sub(room)?);
            }
        }
        let (start, end) = if end_edge {
            (this.place_start, target)
        } else {
            (target, this.place_end())
        };
        let Some(next) = trimmed(this, start, end) else {
            return Ok(None);
        };
        let across = if end_edge {
            target.checked_sub(span.now.0)?
        } else {
            span.now.1.checked_sub(target)?
        };
        Ok(Some((next, across)))
    }

    /// The clips an edit on one edge of `clip` reaches, each with the edge it
    /// is on: `clip`, and with `linked` the clips linked to it on the same
    /// edge and the clips linked to the clip across the edit point on the
    /// other, so a picture's sound follows wherever the picture goes.
    fn edges(&self, clip: Uuid, end_edge: bool, linked: bool) -> Cut<Vec<(Uuid, bool)>> {
        let mut edges: Vec<(Uuid, bool)> = self
            .chosen(&[clip], linked)?
            .into_iter()
            .map(|id| (id, end_edge))
            .collect();
        if linked {
            let (r, c) = self.find(clip)?;
            let this = &self.rows[r].clips[c];
            let meets = |o: &&Clip| {
                o.id != clip
                    && if end_edge {
                        follows(this, o)
                    } else {
                        follows(o, this)
                    }
            };
            if let Some(other) = self.rows[r].clips.iter().find(meets).map(|o| o.id) {
                for id in self.chosen(&[other], true)? {
                    if id != other && !edges.iter().any(|(e, _)| *e == id) {
                        edges.push((id, !end_edge));
                    }
                }
            }
        }
        Ok(edges)
    }

    /// A transition on one edge of `clip`: a dissolve with the clip across
    /// it, or a fade where nothing is. With `linked` the clips linked to the
    /// clip across take the other edge, so a picture's sound crossfades where
    /// the picture dissolves even when only one side has a sound clip.
    pub(super) fn transition(
        &mut self,
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        linked: bool,
    ) -> Cut {
        let frames = frames.max(0);
        let (frame, length) = (self.time(1)?, self.time(frames)?);
        let edges = self.edges(clip, end_edge, linked)?;
        // Both clips of an overlap made already, so its pair isn't made twice.
        let mut done: Vec<Uuid> = Vec::new();
        let mut spans: Vec<Span> = Vec::new();
        // Edges with nothing across, faded once every overlap is made, so a
        // linked sound can follow its picture's.
        let mut alone: Vec<(Uuid, bool)> = Vec::new();
        for (id, end_edge) in edges {
            if done.contains(&id) {
                continue;
            }
            let (r, c) = self.find(id)?;
            let row = &self.rows[r];
            let this = &row.clips[c];
            // The clip across the edit point: one this edge meets, or
            // already runs into.
            let across = |o: &&Clip| {
                o.id != id
                    && if end_edge {
                        follows(this, o)
                    } else {
                        follows(o, this)
                    }
            };
            let Some(other) = row.clips.iter().find(across) else {
                alone.push((id, end_edge));
                continue;
            };
            let (outgoing, incoming) = if end_edge {
                (this, other)
            } else {
                (other, this)
            };
            let room = (self.room(outgoing, false)?, self.room(incoming, true)?);
            done.extend([outgoing.id, incoming.id]);
            let coming = incoming;
            let incoming = incoming.id;
            let mut next = sequence::transition::dissolve(
                &row.clips,
                outgoing.id,
                incoming,
                frames,
                frame,
                room,
            )
            .ok_or(BridgeCutResult::Limit)?;
            // A picture dissolves in a straight line. A crossfade keeps the
            // shape it has, which holds the level.
            if !row.audio_only && frames > 0 {
                for clip in next.iter_mut().filter(|c| c.id == incoming) {
                    clip.fade_in.shape = FadeShape::Linear;
                }
            }
            spans.extend(Span::of(outgoing, coming, &next));
            self.rows[r].clips = next.into();
        }
        for (id, end_edge) in alone {
            self.fade_alone(id, end_edge, length, &spans)?;
        }
        Ok(())
    }

    /// A fresh instance of the kind named at `look`, its first with `None`,
    /// sized for `clip`'s row, or `None` for the dissolve. `Limit` for a name
    /// that isn't a kind or a look it hasn't got.
    fn fresh_kind(
        &self,
        row: Uuid,
        clip: Uuid,
        kind: Option<&str>,
        look: Option<u32>,
    ) -> Cut<Option<EffectInstance>> {
        let Some(kind) = kind else {
            return Ok(None);
        };
        let layer = LayerReference::new(self.of.project_id(), self.comp.id, row);
        let (width, height) = layer.clip_picture_size(clip)?;
        let look = look.map(|l| l as usize);
        let fresh = transition::fresh(kind, look, width, height);
        Ok(Some(fresh.ok_or(BridgeCutResult::Limit)?))
    }

    /// Give the overlap at this edge of `clip` the kind named at `look`, and
    /// with `linked` the clips linked to it the same on their own picture rows.
    /// An edit point that only meets gets an overlap of `frames` first, and a
    /// sound row takes its crossfade and no kind.
    pub(super) fn set_transition(
        &mut self,
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        kind: Option<&str>,
        (look, settings): (Option<u32>, Option<&str>),
        linked: bool,
    ) -> Cut {
        let frames = frames.max(0);
        let mut spans: Vec<Span> = Vec::new();
        let mut alone: Vec<(Uuid, bool)> = Vec::new();
        for (id, end_edge) in self.edges(clip, end_edge, linked)? {
            let (r, c) = self.find(id)?;
            let this = self.rows[r].clips[c].clone();
            let found = if end_edge {
                self.rows[r]
                    .clips
                    .iter()
                    .find(|o| o.id != id && follows(&this, o))
            } else {
                self.rows[r]
                    .clips
                    .iter()
                    .find(|o| o.id != id && follows(o, &this))
            };
            let Some(other) = found.cloned() else {
                if self.rows[r].audio_only {
                    alone.push((id, end_edge));
                } else {
                    let fresh = self
                        .fresh_kind(self.rows[r].id, id, kind, look)?
                        .map(|effect| crate::api::transitions::from_settings(effect, settings))
                        .transpose()?;
                    let length = if end_edge {
                        this.fade_out.seconds
                    } else {
                        this.fade_in.seconds
                    };
                    let length = if length.is_zero() {
                        self.time(frames)?
                    } else {
                        length
                    };
                    self.fade_alone(id, end_edge, length, &[])?;
                    self.rows[r].clips[c].edges[usize::from(end_edge)] = fresh.map(Box::new);
                }
                continue;
            };
            let (outgoing, incoming) = if end_edge {
                (id, other.id)
            } else {
                (other.id, id)
            };
            // Only an edit point that merely meets has any length to find.
            let (start, end) = if end_edge {
                (other.place_start, this.place_end())
            } else {
                (this.place_start, other.place_end())
            };
            if start >= end {
                let frame = self.time(1)?;
                let (going, coming) = if end_edge {
                    (&this, &other)
                } else {
                    (&other, &this)
                };
                let room = (self.room(going, false)?, self.room(coming, true)?);
                self.rows[r].clips = sequence::transition::dissolve(
                    &self.rows[r].clips,
                    outgoing,
                    incoming,
                    frames,
                    frame,
                    room,
                )
                .ok_or(BridgeCutResult::Limit)?
                .into();
            }
            let (going, coming) = if end_edge {
                (&this, &other)
            } else {
                (&other, &this)
            };
            spans.extend(Span::of(going, coming, &self.rows[r].clips));
            if self.rows[r].audio_only {
                continue;
            }
            for piece in self.rows[r].clips.iter_mut() {
                if piece.id == incoming {
                    piece.edges[0] = None;
                }
                if piece.id == outgoing {
                    piece.edges[1] = None;
                }
            }
            let row = self.rows[r].id;
            let fresh = self
                .fresh_kind(row, incoming, kind, look)?
                .map(|effect| crate::api::transitions::from_settings(effect, settings))
                .transpose()?;
            for clip in self.rows[r].clips.iter_mut().filter(|c| c.id == incoming) {
                // Asked for what it already is with no look, it keeps the rows
                // it was given.
                let same = clip
                    .transition
                    .as_ref()
                    .map(|t| t.effect.match_name.as_str())
                    == kind;
                if settings.is_some() || look.is_some() || !same {
                    clip.transition = fresh.clone();
                }
                clip.fade_in.shape = FadeShape::Linear;
            }
        }
        // A linked sound with nothing across fades where the picture
        // dissolves.
        let length = self.time(frames)?;
        for (id, end_edge) in alone {
            self.fade_alone(id, end_edge, length, &spans)?;
        }
        Ok(())
    }

    /// Clear the kind from any clip no longer overlapped at its start, and give
    /// [`Edit::arriving`]'s kind to any overlap this edit has just made. Called
    /// as the edit commits.
    pub(super) fn settle_transitions(&mut self) -> Cut {
        let arriving = self.arriving.clone();
        for r in 0..self.rows.len() {
            if self.rows[r].audio_only {
                continue;
            }
            let clips = &self.rows[r].clips;
            if arriving.is_none() && clips.iter().all(|c| c.transition.is_none()) {
                continue;
            }
            let row = self.rows[r].id;
            let now = incoming_overlaps(clips);
            let before = arriving
                .as_ref()
                .filter(|_| !now.is_empty())
                .map(|_| incoming_overlaps(stored(&self.comp, row)));
            let mut kinds: Vec<(usize, Option<EffectInstance>)> = Vec::new();
            for (at, clip) in clips.iter().enumerate() {
                let Some(other) = now.get(&clip.id) else {
                    if clip.transition.is_some() {
                        kinds.push((at, None));
                    }
                    continue;
                };
                let Some(kind) = &arriving else {
                    continue;
                };
                if before.as_ref().and_then(|pairs| pairs.get(&clip.id)) == Some(other) {
                    continue;
                }
                kinds.push((at, self.fresh_kind(row, clip.id, kind.as_deref(), None)?));
            }
            for (at, kind) in kinds {
                let clip = &mut self.rows[r].clips[at];
                if kind.is_some() {
                    clip.fade_in.shape = FadeShape::Linear;
                }
                clip.transition = kind;
            }
        }
        Ok(())
    }
}

/// [`Edit::set_transition`] as one edit on `of`.
#[frb(ignore)]
pub(crate) fn set_kind(
    of: &CompositionReference,
    clip: Uuid,
    end_edge: bool,
    frames: i64,
    kind: Option<&str>,
    look: Option<u32>,
    linked: bool,
) -> Result<BridgeCutResult, BridgeError> {
    of.cut_action(BridgeSelectionEdit::TransitionKind {
        clip,
        end_edge,
        frames,
        kind: kind.map(str::to_owned),
        look,
        settings: None,
        linked,
    })
}

impl Edit<'_> {
    pub(super) fn transition_at(
        &mut self,
        layers: &[Uuid],
        frame: i64,
        frames: i64,
        kind: Option<&str>,
        linked: bool,
    ) -> Cut {
        let mut actions = Vec::new();
        let rate = self.comp.frame_rate;
        for layer in layers {
            let Some(r) = self.row_of(*layer) else {
                continue;
            };
            let row = &self.rows[r];
            let end = row
                .clips
                .iter()
                .find(|c| rate.frame_at(CompTime(c.place_end())) == frame);
            let start = || {
                row.clips
                    .iter()
                    .find(|c| rate.frame_at(CompTime(c.place_start)) == frame)
            };
            let Some(clip) = end.or_else(start) else {
                continue;
            };
            let end_edge = end.is_some();
            let kind = kind.filter(|_| !row.audio_only);
            actions.push((row.audio_only, clip.id, end_edge, kind));
        }
        if actions.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        actions.sort_by_key(|a| a.0);
        let mut done = std::collections::HashSet::new();
        for (_, id, end_edge, kind) in actions {
            if done.contains(&id) {
                continue;
            }
            done.extend(
                self.edges(id, end_edge, linked)?
                    .into_iter()
                    .map(|(id, _)| id),
            );
            if let Some(name) = kind {
                self.set_transition(id, end_edge, frames, Some(name), (None, None), linked)?;
            } else {
                self.transition(id, end_edge, frames, linked)?;
            }
        }
        Ok(())
    }

    pub(super) fn fade_ends(&mut self, clips: &[Uuid], end_edge: bool, frames: i64) -> Cut {
        let length = self.time(frames.max(0))?;
        let mut changed = false;
        for id in self.chosen(clips, false)? {
            let (r, c) = self.find(id)?;
            let row = &self.rows[r];
            let this = &row.clips[c];
            if row.clips.iter().any(|o| {
                let (left, right) = if end_edge { (this, o) } else { (o, this) };
                o.id != id && follows(left, right) && right.place_start < left.place_end()
            }) {
                continue;
            }
            self.fade_alone(id, end_edge, length, &[])?;
            changed = true;
        }
        if !changed {
            return Err(BridgeCutResult::Nothing.into());
        }
        Ok(())
    }

    pub(super) fn curve(
        &mut self,
        clip: Uuid,
        into: bool,
        linked: bool,
        outgoing: Option<FadeShape>,
        incoming: Option<FadeShape>,
    ) -> Cut {
        let shape = |clip: &mut Clip, rising: bool| {
            if rising {
                if let Some(value) = incoming {
                    clip.fade_in.shape = value;
                }
            } else if let Some(value) = outgoing {
                clip.fade_out.shape = value;
            }
        };
        for id in self.chosen(&[clip], linked)? {
            let (r, c) = self.find(id)?;
            let row = &mut self.rows[r];
            let this = &row.clips[c];
            let (edge, length) = if into {
                (this.place_start, this.fade_in.seconds)
            } else {
                (this.place_end(), this.fade_out.seconds)
            };
            let partner = row
                .clips
                .iter()
                .position(|o| o.id != id && o.place_start < edge && edge < o.place_end());
            if id != clip && length.is_zero() && partner.is_none() {
                continue;
            }
            shape(&mut row.clips[c], into);
            if let Some(other) = partner {
                shape(&mut row.clips[other], !into);
            }
        }
        Ok(())
    }
}

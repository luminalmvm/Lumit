//! A clip's takes in the Cut workspace (`lumit_core::sequence::takes`):
//! adding one, showing one, stepping through them and taking one away.

use super::*;

/// Whether two clips play the same thing and hold takes of the same things,
/// so one can take the same turn as the other.
#[frb(ignore)]
fn in_step(clip: &Clip, other: &Clip) -> bool {
    let sources = |c: &Clip| c.takes.iter().map(|t| t.source).collect::<Vec<_>>();
    clip.source == other.source && sources(clip) == sources(other)
}

impl Edit<'_> {
    /// Each named clip as `turn` leaves it, and each clip linked to it that
    /// plays the same media, so a picture clip's sound clip goes with it.
    /// `Nothing` when no clip changed.
    pub(super) fn turn_takes(
        mut self,
        clips: &[Uuid],
        turn: impl Fn(&Clip) -> Option<Clip>,
    ) -> Cut {
        let base = self.base.as_ref().ok_or(BridgeError::InvalidComp)?;
        let file = self
            .of
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .path
            .clone();
        let mut sources = crate::editorial_placement::sources::Sources::new(file);
        let mut done = std::collections::HashSet::new();
        for id in clips {
            if done.contains(id) {
                continue;
            }
            let (r, c) = self.find(*id)?;
            let clip = self.rows[r].clips[c].clone();
            let mut at = vec![(r, c)];
            for (r, row) in self.rows.iter().enumerate() {
                for (c, other) in row.clips.iter().enumerate() {
                    let linked = other.id != clip.id && clip.shares_placement(other);
                    if linked && in_step(&clip, other) {
                        at.push((r, c));
                    }
                }
            }
            let Some(next) = turn(&clip) else {
                continue;
            };
            for (row, index) in at {
                if self.rows[row].locked {
                    return Err(Stop::Locked(self.rows[row].id));
                }
                let other = &self.rows[row].clips[index];
                let changed = if other.id == clip.id {
                    next.clone()
                } else {
                    turn(other).ok_or(BridgeCutResult::Limit)?
                };
                let changed = if changed.source != other.source
                    && matches!(changed.source, ClipSource::Footage(_))
                {
                    let source = sources.get(base, changed.source);
                    self.placed_source(row, changed, source)?
                } else {
                    changed
                };
                done.insert(changed.id);
                self.rows[row].clips[index] = changed;
            }
        }
        if done.is_empty() {
            return Err(BridgeCutResult::Nothing.into());
        }
        self.commit()
    }

    /// Add a footage item to a clip as one more take, from its marked In or
    /// its start, and show it.
    pub(super) fn add_take(&mut self, clip: Uuid, footage: &FootageReference) -> Cut {
        if self.of.project_id() != footage.project_id() {
            return Err(BridgeError::InvalidItem.into());
        }
        let focus = self.find(clip)?;
        let selected = &self.rows[focus.0].clips[focus.1];
        let targets: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .flat_map(|(r, row)| {
                row.clips.iter().enumerate().filter_map(move |(i, other)| {
                    (selected.shares_placement(other) && in_step(selected, other)).then_some((r, i))
                })
            })
            .collect();
        self.replace(focus, &targets, footage.id(), super::place::Arrival::Take)?;
        Ok(())
    }
}

impl CompositionReference {
    #[frb(sync)]
    pub fn cut_add_take(
        &self,
        clip: Uuid,
        footage: &FootageReference,
    ) -> Result<BridgeCutResult, BridgeError> {
        self.cut_action(BridgeSelectionEdit::Takes {
            clip,
            footage: vec![footage.clone()],
        })
    }

    #[frb(sync)]
    pub fn cut_set_take(&self, clip: Uuid, take: u32) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.turn_takes(&[clip], |c| c.showing_take(take as usize))
        })
    }

    #[frb(sync)]
    pub fn cut_next_take(
        &self,
        clips: Vec<Uuid>,
        back: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.turn_takes(&clips, |c| {
                c.showing_take(if back { c.takes.len() } else { 1 })
            })
        })
    }

    #[frb(sync)]
    pub fn cut_delete_take(&self, clip: Uuid, take: u32) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.turn_takes(&[clip], |c| c.without_take(take as usize))
        })
    }
}

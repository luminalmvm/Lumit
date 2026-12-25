//! A freeze frame in the Cut workspace: the frame under the playhead held for
//! a length, as a clip of its own, with what follows moved later to make room.

use super::*;
use lumit_core::anim::{Animation, Keyframe, Property, SideInterp};
use lumit_core::fx::effects::template::ends;
use lumit_core::sequence::Fade;
use lumit_core::template::time::{copy_map, Ends};

/// A flat map: the source moment `at`, held for `length`. Two keys, so the
/// speed line has a line to draw, at nought.
#[frb(ignore)]
fn held(at: f64, length: Rational) -> Property {
    let key = |time| Keyframe {
        time,
        value: at,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    Property {
        animation: Animation::Keyframed(vec![key(Rational::ZERO), key(length)]),
        extra: serde_json::Map::new(),
    }
}

impl Edit<'_> {
    fn clocked(&self, clip: &Clip) -> Cut<Clip> {
        let mut clip = clip.clone();
        let ClipSource::Comp(id) = clip.source else {
            return Ok(clip);
        };
        let timing = {
            let proj = self.of.project()?;
            let state = proj.read().map_err(|_| BridgeError::ReadFailed)?;
            let doc = state.store.snapshot();
            doc.comp(id).and_then(Composition::template_timing)
        };
        let Some(timing) = timing.filter(|_| clip.retime.is_none()) else {
            return Ok(clip);
        };
        let ends = clip.inputs.as_ref().map_or(Ends::BOTH, ends);
        let length = clip.place_duration.to_f64();
        if let Some(map) = copy_map(timing, ends, 0.0, length) {
            let shown = |at| Rational::from_f64_on_grid(map.value_at(at), Rational::FLICK_DEN);
            (clip.source_in, clip.source_out) = (shown(0.0)?, shown(length)?);
            clip.retime = Some(map);
        }
        Ok(clip)
    }

    /// Hold the frame `clip` shows at `at_frame` for `hold_frames`. The clip is
    /// cut there, a clip of the same source with a flat map goes between the
    /// halves, and everything from there on moves later. With `linked` the
    /// clips linked to it are cut and moved too, which leaves silence under the
    /// hold. Without it they stay, and play on through it.
    pub(super) fn freeze(
        mut self,
        clip: Uuid,
        at_frame: i64,
        hold_frames: i64,
        linked: bool,
    ) -> Cut {
        if hold_frames < 1 {
            return Err(BridgeCutResult::Nothing.into());
        }
        let (r, c) = self.find(clip)?;
        let at = self.time_on(Some(self.rows[r].id), at_frame)?;
        let hold = self.time(hold_frames)?;
        let tied = self.with_linked(&[clip], linked)?;
        let mut razored = vec![r];
        for i in 0..self.rows.len() {
            for j in 0..self.rows[i].clips.len() {
                let held = &self.rows[i].clips[j];
                let under = held.place_start <= at && at < held.place_end();
                if self.rows[i].locked || !under || !tied.contains(&held.id) {
                    continue;
                }
                self.rows[i].clips[j] = self.clocked(held)?;
                razored.push(i);
            }
        }
        let this = self.rows[r].clips[c].clone();
        if self.rows[r].locked {
            return Err(BridgeCutResult::Locked.into());
        }
        if at < this.place_start || at >= this.place_end() {
            return Err(BridgeCutResult::Nothing.into());
        }
        let moment = this.source_at(at).ok_or(BridgeCutResult::Uncuttable)?;
        // A clip's effects are keyed from its own start, and the hold starts here.
        let from_here = if at == this.place_start {
            this
        } else {
            this.trim_start(at).ok_or(BridgeCutResult::Uncuttable)?
        };
        let sound = self.rows[r].audio_only;
        let frozen = Clip {
            source_in: moment,
            source_out: moment,
            place_start: at,
            place_duration: hold,
            retime: Some(held(moment.to_f64(), hold)),
            fade_in: Fade::default(),
            fade_out: Fade::default(),
            link: None,
            // A picture held has no sound to give, and a sound row's hold is
            // the silence of no time passing.
            audible: sound,
            takes: Vec::new(),
            transition: None,
            ..from_here.duplicate()
        };
        self.razor(&razored, at, linked)?;
        self.ripple_from(Some(self.rows[r].id), at, hold)?;
        self.rows[r].clips.push(frozen);
        self.commit()
    }
}

/// [`Edit::freeze`] as one edit on `of`.
#[frb(ignore)]
pub(crate) fn freeze_clip(
    of: &CompositionReference,
    clip: Uuid,
    at_frame: i64,
    hold_frames: i64,
    linked: bool,
) -> Result<BridgeCutResult, BridgeError> {
    cut(of, |edit| edit.freeze(clip, at_frame, hold_frames, linked))
}

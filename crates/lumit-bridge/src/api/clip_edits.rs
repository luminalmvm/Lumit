//! Holding a frame, a clip's speed and an overlap's kind: the calls behind
//! Freeze frame and Hold here, New composition from selection, Speed, the
//! Transition menu, and the source side's Replace and Fit to fill.

use flutter_rust_bridge::frb;
use lumit_core::sequence::transition::{swept_rows, Group, TABLE};
use lumit_core::time::Rational;
use uuid::Uuid;

use crate::api::{
    composition::CompositionReference,
    cut::{self, BridgeCutResult},
    effect::{BridgeEffectInstance, BridgeRational},
    footage::FootageReference,
    layer::{BridgeSpan, LayerReference},
    streams::BridgeStreamsArrival,
    BridgeError,
};

/// One kind of overlap the Transition menu offers, besides the dissolve.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeTransitionKind {
    pub match_name: String,
    /// The effect's own label, as Effect controls heads it.
    pub label: String,
    /// Which flyout of the menu it sits in: 0 Wipes, 1 Moves, 2 Hits.
    pub group: u8,
    /// Its looks by name, in menu order, the first being what it starts as.
    /// Empty for a kind with none.
    pub looks: Vec<String>,
    /// The rows the overlap decides for it, which Effect controls leaves out.
    pub swept_rows: Vec<String>,
}

/// Every kind an overlap can be, in menu order.
#[frb(sync)]
pub fn cut_transition_kinds() -> Vec<BridgeTransitionKind> {
    TABLE
        .iter()
        .filter_map(|kind| {
            let def = lumit_core::fx::catalogue::BUILTIN_DEFS.get(kind.name)?;
            Some(BridgeTransitionKind {
                match_name: kind.name.to_string(),
                label: def.schema().label.to_string(),
                group: match kind.group {
                    Group::Wipes => 0,
                    Group::Moves => 1,
                    Group::Hits => 2,
                },
                looks: kind.looks.iter().map(|l| l.name.to_string()).collect(),
                swept_rows: swept_rows(kind.name)
                    .iter()
                    .map(|r| (*r).to_string())
                    .collect(),
            })
        })
        .collect()
}

impl CompositionReference {
    /// **Freeze frame** on a clip: hold the frame it shows at `at_frame` for
    /// `hold_frames`, as a clip of its own between its two halves, with what
    /// follows moved later on every unlocked Sequence layer. With `linked` the
    /// clips linked to it are cut and moved too, and silence sits under the
    /// hold. Without it they stay, and play on through.
    #[frb(sync)]
    pub fn cut_freeze(
        &self,
        clip: Uuid,
        at_frame: i64,
        hold_frames: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut::freeze::freeze_clip(self, clip, at_frame, hold_frames, linked)
    }

    /// **Replace**: put the source from `source_in` over `clip`, which keeps
    /// its row, its place and its length, as Overwrite would over that span.
    /// `Limit` when the file runs out first.
    #[frb(sync)]
    pub fn cut_replace(
        &self,
        clip: Uuid,
        footage: &FootageReference,
        source_in: BridgeRational,
        linked: bool,
        arrival: Option<BridgeStreamsArrival>,
    ) -> Result<BridgeCutResult, BridgeError> {
        let arrival = arrival.unwrap_or(BridgeStreamsArrival::First);
        cut::place::replace_clip(self, clip, footage, source_in, linked, arrival)
    }

    /// **Fit to fill**: put the source from `source_in` to `source_out` over
    /// the destination span at whatever speed fills it, as Overwrite would, on
    /// `target` as [`Self::cut_place`] takes it. Defaults to the work area when the caller provides no span.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn cut_fit_to_fill(
        &self,
        target: Option<LayerReference>,
        footage: &FootageReference,
        source_in: BridgeRational,
        source_out: BridgeRational,
        linked: bool,
        arrival: Option<BridgeStreamsArrival>,
        destination: Option<BridgeSpan>,
    ) -> Result<BridgeCutResult, BridgeError> {
        let arrival = arrival.unwrap_or(BridgeStreamsArrival::First);
        let target = target.map(|layer| layer.id());
        cut::place::fit_clip(
            self,
            target,
            footage,
            source_in,
            source_out,
            linked,
            arrival,
            destination,
        )
    }

    /// **New composition from selection**: move `clips` into a new composition
    /// called `name`, on the same rows and in the same places, and put one clip
    /// playing it across the span they took. With `linked` their linked sound
    /// comes along. One undo step. `None` when a layer they are on is locked.
    #[frb(sync)]
    pub fn cut_clips_to_composition(
        &self,
        clips: Vec<Uuid>,
        linked: bool,
        name: String,
    ) -> Result<Option<CompositionReference>, BridgeError> {
        let made = cut::fold::fold_clips(self, &clips, linked, name)?;
        Ok(made.map(|id| CompositionReference::new(self.project_id(), id)))
    }

    /// Make the overlap at this edge of `clip` the kind named by its match
    /// name at `look`, by its place among the kind's looks, or the dissolve
    /// with `None`. An edit point that only meets gets an overlap of `frames`
    /// first. Asked for the kind it already is with no look, an overlap keeps
    /// the rows it was given.
    #[frb(sync)]
    pub fn cut_set_transition(
        &self,
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        kind: Option<String>,
        look: Option<u32>,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        let kind = kind.as_deref();
        cut::transition::set_kind(self, clip, end_edge, frames, kind, look, linked)
    }
}

impl LayerReference {
    /// The instance behind the overlap at `clip`'s start, as a staged copy on
    /// the comp's clock like [`Self::get_clip_effects`] with `on_comp_clock`.
    /// `None` for a dissolve.
    #[frb(sync)]
    pub fn get_clip_transition(
        &self,
        clip: Uuid,
    ) -> Result<Option<BridgeEffectInstance>, BridgeError> {
        let (clips, index) = self.clips_and_index(clip)?;
        let offset = self
            .item()?
            .start_offset
            .0
            .checked_add(clips[index].place_start)
            .map_err(|_| BridgeError::InvalidTime)?;
        Ok(clips[index]
            .transition
            .as_ref()
            .map(|e| BridgeEffectInstance::new(e.clone(), offset)))
    }

    /// Set one clip's playback speed, as a percentage.
    ///
    /// The clip keeps its place on the row: its start and its length are
    /// untouched, so an edit point already on a beat stays on it, and the
    /// stretch of source it plays follows from the speed. Its first frame is
    /// pinned, so re-speeding never moves where a clip begins.
    ///
    /// `end_percent` makes it a ramp, running straight from one speed to the
    /// other; leave it equal to `percent` for a constant speed. Negative runs
    /// the clip backwards. A speed that turns the clip round starts it from
    /// the far end of what it played, so Reset after Reverse plays the same
    /// stretch forwards again. Straight through at 100% is no retime at all,
    /// so after a Reset the clip is as it was before it was ever retimed.
    #[frb(sync)]
    pub fn set_clip_speed(
        &self,
        clip: Uuid,
        percent: f64,
        end_percent: f64,
    ) -> Result<(), BridgeError> {
        let (mut clips, index) = self.clips_and_index(clip)?;
        let rate = |v: f64| {
            Rational::from_f64_on_grid(v / 100.0, Rational::FLICK_DEN)
                .map_err(|_| BridgeError::InvalidTime)
        };
        clips[index]
            .set_speed(rate(percent)?, rate(end_percent)?)
            .ok_or(BridgeError::InvalidTime)?;
        self.commit_clips(clips)
    }
}

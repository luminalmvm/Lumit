//! Sequence layers: clips cut back-to-back on one row (docs/03-DATA-MODEL.md
//! §5.3, docs/04-RETIMING.md §1.3). This is Lumit's Vegas-style editing
//! surface.
//!
//! In plain terms: a Sequence layer is one timeline row holding a run of
//! **clips** laid end to end. Each clip points at a source (a footage item or
//! a comp), carries its own trim and its own [`Retime`] ramp, and sits at an
//! exact place on the row. Two clips may overlap, and the overlap is a
//! dissolve on a layer that draws a picture and a crossfade on an audio-only
//! one (docs/03-DATA-MODEL.md §5.3). A gap
//! between them shows through as transparent. To draw the layer at a given
//! moment you ask "which
//! clip is under the playhead, and which moment of its source does that map
//! to?" — that resolution is all this module does. Turning that source moment
//! into pixels, and the layer's own masks/effects/transform, happen above.
//!
//! Scope note: this is the resolution model and its invariants only. Wiring
//! it into `LayerKind` and the render paths is the next step and lives
//! elsewhere; cutting (§8) and the graph lenses (§9) build on top.

use crate::anim::{Animation, CubicSpan, Keyframe, Property, SideInterp};
use crate::model::{default_true, is_true, Composition, EffectInstance};
use crate::retime::Interpolation;
use crate::time::Rational;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub mod clip_gain;
mod clip_opacity;
pub mod clock;
pub mod edit;
mod editing;
pub mod effect_stack;
pub mod geometry;
pub mod list;
pub mod nested;
pub mod ownership;
mod picture_index;
pub mod placement;
pub mod selection;
mod speed;
pub mod spoken;
pub mod takes;
pub mod transfer;
pub mod transition;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipSource {
    Footage(Uuid),
    Comp(Uuid),
    Solid(Uuid),
    Adjustment,
}

impl ClipSource {
    #[must_use]
    pub fn id(self) -> Uuid {
        match self {
            Self::Footage(id) | Self::Comp(id) | Self::Solid(id) => id,
            Self::Adjustment => Uuid::nil(),
        }
    }
}

/// How far a Custom handle may reach past the box in y, in box heights, and
/// the narrowest reach it may have in x. The Easing panel's own two bounds:
/// y is a value and overshoot is the point of it, x is time and holding both
/// handles inside the span is what keeps the curve x-monotone.
const HANDLE_REACH: f64 = 0.5;
const MIN_REACH: f64 = 1e-3;

/// The curve a fade follows, written as the gain of a fade **in**: `u` runs
/// from 0 at silence to 1 at full level, and a fade out reads the same curve
/// backwards (docs/impl/audio-timeline.md §3). So a shape is one curve, named
/// once, and the end of the clip it sits on decides which way it is read.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    Linear,
    /// A quarter sine. Fast in against Fast out over one overlap keeps the two
    /// gains' squares summing to one, which is the crossfade that holds its
    /// level, so it is what a fresh overlap gets and the default here.
    #[default]
    Fast,
    Slow,
    Smooth,
    /// Smooth turned inside out: steep at both ends, flat through the middle.
    Sharp,
    /// A cubic bezier from (0, 0) to (1, 1) with two handles, read at x = u -
    /// the Easing panel's own four numbers, held to the same bounds.
    Custom {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
    },
}

impl FadeShape {
    #[must_use]
    pub fn custom(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        let (x1, y1, x2, y2) = clamp_handles(x1, y1, x2, y2);
        FadeShape::Custom { x1, y1, x2, y2 }
    }

    /// The gain of a fade **in** at `u`. A fade out is this read backwards,
    /// `gain(1 - u)`.
    #[must_use]
    pub fn gain(self, u: f64) -> f64 {
        // Every bound in here is a constant, so `clamp` has no reversed pair
        // to panic on (docs/14 §4).
        let u = u.clamp(0.0, 1.0);
        match self {
            FadeShape::Linear => u,
            FadeShape::Fast => (u * std::f64::consts::FRAC_PI_2).sin(),
            FadeShape::Slow => 1.0 - (u * std::f64::consts::FRAC_PI_2).cos(),
            FadeShape::Smooth => u * u * (3.0 - 2.0 * u),
            // The exact inverse of Smooth rather than a steeper curve chosen
            // by eye: Smooth is u²(3 − 2u), and this is the u it came from.
            FadeShape::Sharp => 0.5 - ((1.0 - 2.0 * u).clamp(-1.0, 1.0).asin() / 3.0).sin(),
            // Solved for x, not walked in the bezier's own parameter: the
            // curve is read at a moment, and `CubicSpan` is where that solve
            // already lives (docs/impl/keyframe-eval.md §2).
            FadeShape::Custom { x1, y1, x2, y2 } => {
                let (x1, y1, x2, y2) = clamp_handles(x1, y1, x2, y2);
                CubicSpan::from_points([0.0, x1, x2, 1.0], [0.0, y1, y2, 1.0]).value_at(u)
            }
        }
    }
}

fn clamp_handles(x1: f64, y1: f64, x2: f64, y2: f64) -> (f64, f64, f64, f64) {
    let y = |v: f64| v.clamp(-HANDLE_REACH, 1.0 + HANDLE_REACH);
    (
        x1.clamp(MIN_REACH, 1.0),
        y(y1),
        x2.clamp(0.0, 1.0 - MIN_REACH),
        y(y2),
    )
}

/// One end of a clip's fade: how long it takes, and the curve it takes
/// (docs/impl/audio-timeline.md §3). Zero seconds is no fade.
///
/// Inside an **overlap** the seconds are not read - the overlap is the length
/// of both fades across it - but the shape still is, so a crossfade takes its
/// two curves from the two clips that make it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fade {
    pub seconds: Rational,
    pub shape: FadeShape,
}

impl Default for Fade {
    fn default() -> Self {
        Self {
            seconds: Rational::ZERO,
            shape: FadeShape::default(),
        }
    }
}

impl Fade {
    /// Nothing stored: no length and the shape a fresh overlap takes. What a
    /// clip written before fades existed reads as, and what is left out of the
    /// file when it is written again.
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One clip on a Sequence layer (docs/03-DATA-MODEL.md §5.3). Times are exact
/// rationals in seconds; `place_*` are on the layer's timeline, `source_*`
/// index into the clip's source.
#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
pub struct Clip(std::sync::Arc<ClipData>);

impl PartialEq for Clip {
    fn eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl std::ops::Deref for Clip {
    type Target = ClipData;
    fn deref(&self) -> &ClipData {
        &self.0
    }
}

impl std::ops::DerefMut for Clip {
    fn deref_mut(&mut self) -> &mut ClipData {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl From<ClipData> for Clip {
    fn from(data: ClipData) -> Self {
        Self(std::sync::Arc::new(data))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipData {
    pub id: Uuid,
    pub source: ClipSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjustment_coverage: Option<Uuid>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<Uuid>,
    /// Trim into the source (seconds).
    pub source_in: Rational,
    /// Exclusive trim end (seconds).
    pub source_out: Rational,
    /// Where the clip starts on the layer's timeline (seconds).
    pub place_start: Rational,
    /// How long the clip occupies on the layer's timeline (seconds).
    pub place_duration: Rational,
    /// The clip's retime map: clip-local time → source time, in seconds, as
    /// an ordinary keyframable [`Property`] — the same shape a layer's Retime
    /// has.
    ///
    /// `None` is "not retimed": the clip plays from [`Self::source_in`] at
    /// source rate. That is a different state from a map that happens to be
    /// 1×, exactly as it is on a layer, and only the first skips the map.
    ///
    /// It was a segment store until the move to this property. Two
    /// representations for one job is what that move existed to end, and clips
    /// were the second half of it. A document written before then converts on
    /// open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retime: Option<Property>,
    #[serde(default)]
    pub interpolation: Interpolation,
    /// The fade at each end (docs/impl/audio-timeline.md §3). Both are left
    /// out of the file while nothing is set on them, so a project written
    /// before fades existed writes again byte for byte as it was.
    #[serde(default, skip_serializing_if = "Fade::is_default")]
    pub fade_in: Fade,
    #[serde(default, skip_serializing_if = "Fade::is_default")]
    pub fade_out: Fade,
    /// The clip's own effect stack, the same shape a layer's and a group
    /// header's has: on an audio row it is the rack on the clip, running
    /// ahead of the row's own (docs/impl/audio-timeline.md §4).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Box<geometry::PicturePlacement>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<crate::mask::Mask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paint: Vec<crate::paint::PaintStroke>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub puppet: Option<Box<crate::puppet::PuppetBlock>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<Box<crate::graph::LayerGraph>>,
    /// The values this clip hands the graphics template it places: what
    /// [`crate::model::Layer::graph_inputs`] is to a Precomp layer. Keyed
    /// from the clip's own start, as its effects are. `None` is a clip that
    /// sets nothing, which is every clip of anything but a template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<EffectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade_versions: Option<crate::grade::versions::GradeVersions>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub fx: bool,
    /// The clip's own gain in dB, the line drawn across its box
    /// (docs/impl/audio-timeline.md §2). Keyed from the clip's own start, as
    /// its effects are, and written as a bare number while it has no keys.
    /// It is applied where the fades are, as one more multiplier on the
    /// clip's placed gain, so it rides ahead of nothing and after nothing.
    #[serde(
        default = "clip_gain::unity",
        skip_serializing_if = "clip_gain::is_unity",
        with = "clip_gain"
    )]
    pub gain_db: Property,
    /// Clips sharing a link belong together: a picture clip and the clip that
    /// carries its sound move, trim and cut as one while linking is on. An id
    /// is shared only by clips that should move together, so a cut through a
    /// linked pair gives the later halves an id of their own. Left out of the
    /// file while unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Uuid>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub linked_by_user: bool,
    /// Which of its file's audio streams this clip sounds, for a footage clip
    /// of a file with more than one. The first unless it has been told
    /// otherwise, and left out of the file until then.
    #[serde(default, skip_serializing_if = "crate::model::AudioStreams::is_first")]
    pub audio_streams: crate::model::AudioStreams,
    /// Whether the clip is heard. Off on a picture clip whose sound has been
    /// detached onto a clip of its own, which is then the one heard. Left out
    /// of the file while on.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub audible: bool,
    /// The clip's own blend mode, used in place of the layer's while this
    /// clip is the one showing. Unset is "the layer's", and is left out of
    /// the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<crate::model::BlendMode>,
    /// The clip's own label colour, worn in place of its layer's. Unset is
    /// "the layer's", and is left out of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<u8>,
    /// The group the clip is in, as Vegas groups events: clips sharing one
    /// are picked, moved and trimmed together. Apart from `link`, which pairs
    /// a picture clip with its sound one to one. Left out of the file while
    /// unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<Uuid>,
    /// How opaque the clip's picture is, nought to one, taken with its fades.
    #[serde(
        default = "clip_opacity::one",
        skip_serializing_if = "clip_opacity::is_one"
    )]
    pub opacity: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub takes: Vec<takes::Take>,
    #[serde(default, skip_serializing_if = "transition::edge::empty")]
    pub edges: [Option<Box<EffectInstance>>; 2],
    /// What the overlap at this clip's start draws as, when another clip runs
    /// into it on a picture row ([`transition`]). Unset is the dissolve, and is
    /// left out of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition: Option<EffectInstance>,
    #[serde(flatten, default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Clip {
    /// The effect the overlap at this clip's start draws as, or `None` for the
    /// dissolve, which is also what a bypassed one draws as.
    pub fn drawn_transition(&self) -> Option<&EffectInstance> {
        self.transition.as_ref().filter(|t| t.enabled)
    }

    /// Where the clip ends on the layer timeline (exclusive).
    pub fn place_end(&self) -> Rational {
        self.place_start
            .checked_add(self.place_duration)
            .unwrap_or(self.place_start)
    }
}

/// The *shape* of a Sequence layer, apart from what it plays: where its cuts
/// fall, where its gaps are, and how each piece is ramped.
///
/// **This is what a depth pass needs.** Cutting one layer to a beat and then
/// cutting a second — a depth render, a mask pass, a duplicate with different
/// effects — to exactly the same beats is work nobody should do twice by hand,
/// and doing it by eye guarantees they drift. Copying the shape and applying
/// it elsewhere makes the second layer follow the first exactly.
///
/// It deliberately carries no *source*: the clips it is applied to keep their
/// own media, which is the entire point — the depth pass is not the footage.
/// Times are the layer's own, so the shape is independent of where either
/// layer sits in the composition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequenceShape {
    pub pieces: Vec<ShapePiece>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShapePiece {
    pub place_start: Rational,
    pub place_duration: Rational,
    pub source_in: Rational,
    pub retime: Option<Property>,
}

impl SequenceShape {
    pub fn of(clips: &[Clip]) -> Self {
        Self {
            pieces: clips
                .iter()
                .map(|c| ShapePiece {
                    place_start: c.place_start,
                    place_duration: c.place_duration,
                    source_in: c.source_in,
                    retime: c.retime.clone(),
                })
                .collect(),
        }
    }

    /// Rebuild `clips` in this shape, keeping their own source.
    ///
    /// `limit` is how far the target row reaches — the extent it already
    /// occupied. A shape longer than that is applied as far as it goes and no
    /// further: the piece straddling the end is trimmed to it and anything
    /// wholly beyond is dropped, so a shape taken from a long clip lands
    /// sensibly on a short one rather than inventing a row that runs past its
    /// media.
    ///
    /// Every piece plays `source`, taking the shape's own trim-in and map, so
    /// the two rows show the same moments of their respective media at the
    /// same times — which is what makes a depth pass line up.
    pub fn apply(&self, source: ClipSource, limit: Rational) -> Vec<Clip> {
        let mut out = Vec::with_capacity(self.pieces.len());
        for piece in &self.pieces {
            if piece.place_start >= limit {
                continue;
            }
            let end = piece
                .place_start
                .checked_add(piece.place_duration)
                .unwrap_or(limit);
            let duration = piece.place_duration;
            if duration <= Rational::ZERO {
                continue;
            }
            let mut clip = Clip::new(
                source,
                piece.source_in,
                piece.source_in.checked_add(duration).unwrap_or(duration),
                piece.place_start,
                duration,
            );
            clip.retime = piece.retime.clone();
            if end > limit {
                match clip.trim_end(limit) {
                    Some(shorter) => clip = shorter,
                    None => continue,
                }
            }
            if let Some(map) = &clip.retime {
                if let Some(last) = map_last_value(map) {
                    clip.source_out = last;
                }
            }
            out.push(clip);
        }
        out
    }
}

/// A copy of a clip's stack with fresh instance ids, for the piece of a split
/// that is a new clip. An effect is found by its id alone, so two pieces
/// sharing one would answer for each other.
pub(crate) fn respawn(effects: &[EffectInstance]) -> Vec<EffectInstance> {
    let mut copies = effects.to_vec();
    for fx in &mut copies {
        fx.id = crate::edits::twin_id(fx.id);
    }
    crate::fx::effects::particulate::systems::settle(&mut copies);
    copies
}

fn map_last_value(map: &Property) -> Option<Rational> {
    let Animation::Keyframed(keys) = &map.animation else {
        return None;
    };
    Rational::from_f64_on_grid(keys.last()?.value, Rational::FLICK_DEN).ok()
}

/// Resolve the overlaps a clip has just been dropped into — the **overwrite**
/// edit every NLE does when one clip lands on another.
///
/// The dropped clip wins its whole span, and each clip already under it is
/// dealt with by how much of it is covered:
///
/// * covered entirely — it goes;
/// * covered at one end — that end is trimmed back to the dropped clip's edge;
/// * covered in the middle — it becomes two clips, one either side.
///
/// Everything outside the dropped span is untouched, which is the point: an
/// overwrite is destructive exactly where it lands and nowhere else, so no
/// edit point beyond it moves and nothing ripples.
///
/// The surviving pieces keep playing the frames they played — the trims and
/// the split go through [`Clip::trim_end`], [`Clip::trim_start`] and the same
/// map arithmetic a razor uses, so the half of a clip left beside a dropped
/// one shows exactly what it showed before.
pub fn overwrite_with(clips: &[Clip], dropped: Uuid) -> Vec<Clip> {
    ownership::Divisions::default().overwrite(clips, dropped)
}

/// Ripple: move every clip that starts at or after `at` by `delta`, and leave
/// the rest where they are. A clip that only straddles `at` started before
/// it, so it stays.
///
/// None if a moved clip would start before the row's zero, or would land on a
/// clip that stayed. Only a move earlier can do the second: a move later
/// opens room and never closes it.
pub fn shift_from(clips: &[Clip], at: Rational, delta: Rational) -> Option<Vec<Clip>> {
    let mut out = Vec::with_capacity(clips.len());
    for c in clips {
        out.push(if c.place_start >= at {
            c.slide(delta)?
        } else {
            c.clone()
        });
    }
    if delta.is_negative() {
        // The clips that stayed, in order of start, each beside the latest
        // end of any up to and including it. A moved clip lands on one of
        // them exactly when some clip starting before the moved one ends also
        // ends after it starts, and that is one search and one comparison.
        // Trying every moved clip against every one that stayed took
        // milliseconds a row on a long cut.
        let mut stayed: Vec<(Rational, Rational)> = clips
            .iter()
            .filter(|c| c.place_start < at)
            .map(|c| (c.place_start, c.place_end()))
            .collect();
        stayed.sort_by_key(|(start, _)| *start);
        let mut latest: Option<Rational> = None;
        for (_, end) in &mut stayed {
            let so_far = latest.map_or(*end, |l| l.max(*end));
            *end = so_far;
            latest = Some(so_far);
        }
        let moved = clips
            .iter()
            .zip(&out)
            .filter(|(was, _)| was.place_start >= at);
        for (_, now) in moved {
            let before = stayed.partition_point(|(start, _)| *start < now.place_end());
            let reaches = before.checked_sub(1).and_then(|last| stayed.get(last));
            if reaches.is_some_and(|(_, end)| *end > now.place_start) {
                return None;
            }
        }
    }
    Some(out)
}

/// Roll the edit point between two abutting clips to layer time `to`: `left`
/// trims as `right` extends, or the other way round, and nothing else on the
/// row moves. Each keeps playing the frames it played wherever it still is.
///
/// None when the two do not meet end to start, when `to` leaves either of
/// them with no length, or when a map cannot be trimmed or carried on.
pub fn roll(clips: &[Clip], left: Uuid, right: Uuid, to: Rational) -> Option<Vec<Clip>> {
    let l = clips.iter().find(|c| c.id == left)?;
    let r = clips.iter().find(|c| c.id == right)?;
    let edit = l.place_end();
    if r.place_start != edit {
        return None;
    }
    let (l, r) = match to.cmp(&edit) {
        std::cmp::Ordering::Less => (l.trim_end(to)?, r.extend_start(to)?),
        std::cmp::Ordering::Greater => (l.extend_end(to)?, r.trim_start(to)?),
        std::cmp::Ordering::Equal => return Some(clips.to_vec()),
    };
    Some(with(clips, &[l, r]))
}

/// Slide a clip between its neighbours by `delta`, the editor's slide: the
/// clip keeps its length and its frames, the clip that ends where it starts
/// follows its head and the clip that starts where it ends follows its tail,
/// so the three stay abutting and the rest of the row never moves.
/// [`Clip::slide`] is the plain move along the row.
///
/// A side with no neighbour is open row, and the clip may move into it. None
/// when a neighbour has no length left to give, when the clip would land on
/// anything else, or when it would start before the row's zero.
pub fn slide_between(clips: &[Clip], chosen: &[Uuid], delta: Rational) -> Option<Vec<Clip>> {
    if delta == Rational::ZERO {
        return Some(clips.to_vec());
    }
    let later = !delta.is_negative();
    let mut out = clips.to_vec();
    let mut spans = Vec::new();
    for (i, c) in clips.iter().enumerate() {
        if !chosen.contains(&c.id) {
            continue;
        }
        let moved = c.slide(delta)?;
        let (start, end) = (moved.place_start, moved.place_end());
        let stays = |n: &&Clip| !chosen.contains(&n.id);
        let mut mine = clips.iter().filter(stays);
        let before = mine.clone().find(|n| n.place_end() == c.place_start);
        let after = mine.find(|n| n.place_start == c.place_end());
        for o in &mut out {
            if before.is_some_and(|b| b.id == o.id) {
                *o = if later {
                    o.extend_end(start)?
                } else {
                    o.trim_end(start)?
                };
            }
            if after.is_some_and(|a| a.id == o.id) {
                *o = if later {
                    o.trim_start(end)?
                } else {
                    o.extend_start(end)?
                };
            }
        }
        out[i] = moved;
        let passed = (start.min(c.place_end()), end.max(c.place_start));
        spans.push(((start, end), passed));
    }
    let hit = |(o, was): (&Clip, &Clip)| {
        !chosen.contains(&o.id)
            && spans.iter().any(|(lands, passed)| {
                let (start, end) = if o == was { passed } else { lands };
                overlaps(o, *start, *end)
            })
    };
    if spans.is_empty() || out.iter().zip(clips).any(hit) {
        return None;
    }
    Some(out)
}

fn overlaps(clip: &Clip, start: Rational, end: Rational) -> bool {
    clip.place_start < end && start < clip.place_end()
}

fn with(clips: &[Clip], changed: &[Clip]) -> Vec<Clip> {
    clips
        .iter()
        .map(|c| changed.iter().find(|n| n.id == c.id).unwrap_or(c).clone())
        .collect()
}

/// The layer-local span the clips occupy: the first clip's start to the last
/// clip's end. None for a Sequence layer with no clips at all, which
/// has no length of its own to take.
///
/// Clips are not required to be in order in the list, so both ends are found
/// by scanning rather than by reading the ends — reordering a Sequence layer
/// is exactly the operation this has to survive.
pub fn clips_span(clips: &[Clip]) -> Option<(Rational, Rational)> {
    let start = clips.iter().map(|c| c.place_start).min()?;
    let end = clips.iter().map(Clip::place_end).max()?;
    Some((start, end))
}

/// The clip active at layer-local time `lt`, or None if `lt` is in a gap
/// (transparent) or past the end.
///
/// The plain answer: one clip. Two clips on a row may overlap, and there the
/// first as the clips are stored is the one given. A picture asks
/// [`shown_at`], which answers with both and the dissolve between them, and
/// the mixer asks for every clip that sounds at `lt`, so it walks the list
/// itself and never comes here.
pub fn active_clip(clips: &list::Clips, lt: f64) -> Option<&Clip> {
    clips.index().live(clips, lt)[0]
}

/// Resolve layer-local time `lt` to `(active clip id, source, source time)`,
/// or None in a gap. One clip and no fades: see [`shown_at`] for the picture.
pub fn resolve(clips: &list::Clips, lt: f64) -> Option<(Uuid, ClipSource, f64)> {
    active_clip(clips, lt).map(|c| (c.id, c.source, c.held_source_time(lt)))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shown<'a> {
    /// A gap, or a time off either end of the row: transparent.
    Nothing,
    /// One clip. `gain` is 1 where it is whole, and inside a fade at an end
    /// no other clip overlaps it is how opaque the clip is.
    One { clip: &'a Clip, gain: f64 },
    /// Two clips overlapping, which is a dissolve: `outgoing` at `1 - gain`
    /// and `incoming` at `gain`, added together, and the mix drawn at
    /// `opacity`, which is 1 unless a clip's own opacity is less.
    Two {
        outgoing: &'a Clip,
        incoming: &'a Clip,
        gain: f64,
        opacity: f64,
    },
}

pub fn shown_at(clips: &list::Clips, lt: f64) -> Shown<'_> {
    let [first, second] = clips.index().live(clips, lt);
    let visible = |clip: &&Clip| !clip.graph.as_ref().is_some_and(|g| g.out_unwired);
    let (first, second) = match (first.filter(visible), second.filter(visible)) {
        (None, clip) => (clip, None),
        pair => pair,
    };
    let Some(first) = first else {
        return Shown::Nothing;
    };
    let Some(second) = second else {
        return Shown::One {
            clip: first,
            gain: lone_gain(clips, first, lt) * clip_opacity::opaque(first),
        };
    };
    // Two that start together keep the order they are stored in.
    let (outgoing, incoming) = if second.place_start < first.place_start {
        (second, first)
    } else {
        (first, second)
    };
    let start = incoming.place_start.to_f64();
    let end = outgoing.place_end().min(incoming.place_end()).to_f64();
    let u = if end > start {
        (lt - start) / (end - start)
    } else {
        1.0
    };
    let (gain, opacity) = clip_opacity::weighed(
        lone_gain(clips, outgoing, lt) * clip_opacity::opaque(outgoing),
        lone_gain(clips, incoming, lt) * clip_opacity::opaque(incoming),
        opacity(incoming.fade_in.shape, u),
    );
    Shown::Two {
        outgoing,
        incoming,
        gain,
        opacity,
    }
}

/// A fade's gain as an opacity. A Custom shape may overshoot, which a level
/// can follow and an opacity cannot. The bounds are constants, so `clamp` has
/// no reversed pair to panic on (docs/14 §4).
fn opacity(shape: FadeShape, u: f64) -> f64 {
    shape.gain(u).clamp(0.0, 1.0)
}

/// How opaque `clip` is at `lt` where it is the only clip there: its own two
/// fades, each read only at an end no other clip overlaps. Exactly 1 outside
/// both, whatever the shape, so a moment no fade touches is a plain one.
fn lone_gain(clips: &list::Clips, clip: &Clip, lt: f64) -> f64 {
    let (start, end) = (clip.place_start, clip.place_end());
    // A stored fade is never longer than its clip, as the sound mix reads it.
    let span = clip.place_duration.to_f64();
    let stored = |fade: &Fade| fade.seconds.to_f64().max(0.0).min(span);
    let mut gain = 1.0;
    let head = stored(&clip.fade_in);
    let since = lt - start.to_f64();
    if since < head && !clips.index().joined(clips, clip, start, true) {
        gain *= transition::edge::gain(clip, false, since / head, clip.fade_in.shape);
    }
    let tail = stored(&clip.fade_out);
    let left = end.to_f64() - lt;
    if left < tail && !clips.index().joined(clips, clip, end, false) {
        gain *= transition::edge::gain(clip, true, left / tail, clip.fade_out.shape);
    }
    gain
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

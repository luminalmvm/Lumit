//! The Cut workspace's edits: an editor's timeline over an ordinary
//! composition, where every row is a Sequence layer. A picture row is a
//! Sequence layer that draws, a sound row is an audio-only one, and a picture
//! clip and the clip that carries its sound are two clips sharing a link.
//!
//! Every call is one `Batch`, so one undo step, and it applies whole or not at
//! all. An edit that cannot be made answers with the reason
//! ([`BridgeCutResult`]) and leaves the document as it was, because an error
//! reaches the panel with no words in it.
//!
//! Runs on the UI thread, like every other document edit.

use std::sync::Mutex;

use flutter_rust_bridge::frb;
use lumit_core::model::{AudioStreams, Composition, FootageItem, Layer, LayerKind, ProjectItem};
use lumit_core::ops::Op;
use lumit_core::sequence::{self, Clip, ClipSource, FadeShape};
use lumit_core::time::{CompTime, Duration, Rational, TimeError};
use uuid::Uuid;

use crate::api::{
    composition::{BridgeCompSettings, CompositionReference},
    effect::BridgeRational,
    footage::FootageReference,
    layer::{clip_source_duration, trimmed, LayerReference},
    project::ProjectReference,
    state::LumitBridgeState,
    streams::BridgeStreamsArrival,
    worker_thread::WorkerRequest,
    BridgeError,
};

mod attributes;
mod commit;
mod editing;
pub(crate) mod fold;
pub(crate) mod freeze;
pub(crate) mod join;
mod link;
pub(crate) mod multicam;
mod paste;
pub(crate) mod place;
mod preview;
pub(crate) mod razor;
pub mod recording;
mod ripple;
mod rows;
pub mod selection;
mod solids;
mod streams;
mod takes;
pub mod transcript;
pub(crate) mod transition;

/// How a Cut edit ended. Anything but `Done` left the document untouched, and
/// says why in a form the panel can put words to.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeCutResult {
    /// The edit was made, or there was nothing to change.
    Done,
    /// A clip the edit would carry along would land on one that stays.
    Overlap,
    /// A clip would start before the composition does.
    BeforeStart,
    /// A layer the edit has to change is locked.
    Locked,
    /// A clip has no more to give: an edge would pass its other edge, a
    /// neighbour would be left with no length, or a slip would run off the
    /// top of the source.
    Limit,
    /// A clip's Retime is driven by an expression, which cannot be cut.
    Uncuttable,
    /// Nothing there to act on: no clip under the razor, no gap at that time,
    /// or no edit point at that edge.
    Nothing,
    /// The layer cannot take the clip: a picture on a sound layer, or sound
    /// on a picture layer.
    WrongLayer,
    Stale,
}

/// The grid a part-frame move is counted on: forty-eight thousand to the
/// second, so a tick is one sample of the mix.
const NUDGE_TICKS: i64 = 48_000;

/// How a move in the Cut timeline treats what it meets, set by the timeline's
/// own switches.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeCutMove {
    /// Leave what the clips land on in place, so that where a clip crosses
    /// the end of another the two dissolve or crossfade. Without it a move
    /// overwrites.
    pub overlap: bool,
    /// Carry everything after the moved clips along by as much.
    pub ripple: bool,
    /// The part of a frame to add to the move, in samples at 48 kHz. Read
    /// only when every clip that moves is sound.
    pub nudge_ticks: i64,
    /// What an overlap this move makes on a picture row draws as, by the
    /// transition's match name, or the dissolve with none. Read with `overlap`.
    pub transition: Option<String>,
}

/// How a paste ended, and where the playhead goes after it.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeCutPaste {
    pub result: BridgeCutResult,
    /// The frame the pasted clips end on, the first one after the last of
    /// them. The frame asked for when nothing was pasted.
    pub end_frame: i64,
}

/// What a clip is showing at a frame: the footage item, and the moment of it
/// in seconds of source time.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeMatchFrame {
    pub footage: FootageReference,
    pub source_time: BridgeRational,
}

/// One copied clip as a paste needs it.
#[frb(ignore)]
#[derive(Clone)]
struct Held {
    /// The clip, placed from the earliest of the clips copied with it.
    clip: Clip,
    /// Whether it came off an audio-only layer.
    sound: bool,
    /// Its layer's place among the Sequence layers of its kind, the top one
    /// being nought.
    lane: usize,
}

/// The clips last copied, and the project they name the items of. Kept here
/// and not in the document, so it is never saved and outlives a change of
/// composition. A copy replaces it and closing that project empties it.
///
/// ponytail: one slot for the whole process, and a paste into another project
/// finds nothing. Carrying clips between projects wants their footage items
/// brought across with them.
type Clipboard = (Uuid, Vec<Held>, Option<Rational>);

static COPIED: Mutex<Option<Clipboard>> = Mutex::new(None);

/// Empty the copied clips if they came from `project`, which is closing.
#[frb(ignore)]
pub(crate) fn forget_copied(project: Uuid) {
    if let Ok(mut copied) = COPIED.lock() {
        if copied.as_ref().is_some_and(|(from, _, _)| *from == project) {
            *copied = None;
        }
    }
}

/// Why an edit stopped: a refusal for the panel to show, or a fault.
#[frb(ignore)]
enum Stop {
    Refused(BridgeCutResult),
    Failed(BridgeError),
}

impl From<BridgeCutResult> for Stop {
    fn from(why: BridgeCutResult) -> Self {
        Stop::Refused(why)
    }
}

impl From<BridgeError> for Stop {
    fn from(error: BridgeError) -> Self {
        Stop::Failed(error)
    }
}

impl From<TimeError> for Stop {
    fn from(_: TimeError) -> Self {
        Stop::Failed(BridgeError::InvalidTime)
    }
}

type Cut<T = ()> = Result<T, Stop>;

#[frb(ignore)]
pub struct CutMovePreview {
    pub comp: CompositionReference,
    pub frame: u64,
    pub scale: f32,
    clips: Vec<Uuid>,
    grabbed: Uuid,
    by_frames: i64,
    target: Option<LayerReference>,
    linked: bool,
    copy: bool,
    how: BridgeCutMove,
}

/// One Sequence layer as an edit works on it. Its clips are placed in **comp
/// time**, the layer's own zero already added, so several rows are edited on
/// one clock and a clip changes row without converting anything.
#[frb(ignore)]
struct Row {
    id: Uuid,
    audio_only: bool,
    locked: bool,
    exclude_from_ripple: bool,
    audible: bool,
    /// The layer's own zero as it was read.
    offset: Rational,
    clips: lumit_core::sequence::list::Clips,
    /// A layer this edit makes, added with its clips when the edit commits.
    fresh: Option<Layer>,
    /// Where in the stack a layer this edit makes goes.
    at: usize,
}

/// An edit in progress: the composition as it was read, and its rows as they
/// will be written. Nothing reaches the document until [`Edit::commit`].
#[frb(ignore)]
struct Edit<'a> {
    of: &'a CompositionReference,
    base: Option<std::sync::Arc<lumit_core::model::Document>>,
    revision: u64,
    divisions: sequence::ownership::Divisions,
    comp: Composition,
    rows: Vec<Row>,
    /// Layers of other kinds a ripple has carried, moved in `comp` itself.
    carried: Vec<Uuid>,
    /// Ops to run ahead of the rows in the same batch: a composition made
    /// for a clip to play, or a footage layer the razor made a Sequence layer.
    first: Vec<Op>,
    /// Sound rows this edit emptied by folding their clips into another, which
    /// go with them.
    gone: Vec<Uuid>,
    /// The kind an overlap this edit makes takes, when it can make one, with
    /// `None` inside for the dissolve.
    arriving: Option<Option<String>>,
}

/// Open an edit on `of`, run it, and turn how it ended into the answer.
#[frb(ignore)]
fn cut<'a>(
    of: &'a CompositionReference,
    edit: impl FnOnce(Edit<'a>) -> Cut,
) -> Result<BridgeCutResult, BridgeError> {
    match Edit::open(of).and_then(edit) {
        Ok(()) => Ok(BridgeCutResult::Done),
        Err(Stop::Refused(why)) => Ok(why),
        Err(Stop::Failed(error)) => Err(error),
    }
}

/// Whether this media carries sound. Media that will not probe answers false:
/// a sound clip of a file that cannot be read would be a silent box.
#[frb(ignore)]
fn has_sound(state: &LumitBridgeState, footage: &FootageItem) -> bool {
    #[cfg(feature = "media")]
    {
        FootageReference::resolve_source(state, footage)
            .and_then(|src| crate::probe::ensure_probed(&src))
            .is_some_and(|info| info.audio.is_some())
    }

    #[cfg(not(feature = "media"))]
    {
        let _ = (state, footage);
        false
    }
}

/// Whether this media is a still: a picture with no length of its own. Media
/// that will not probe answers false.
#[frb(ignore)]
pub(crate) fn is_still(state: &LumitBridgeState, footage: &FootageItem) -> bool {
    #[cfg(feature = "media")]
    {
        FootageReference::resolve_source(state, footage)
            .and_then(|src| crate::probe::ensure_probed(&src))
            .is_some_and(|info| info.has_picture() && !info.runs_as_video())
    }

    #[cfg(not(feature = "media"))]
    {
        let _ = (state, footage);
        false
    }
}

/// Whether two clips are the same stretch of the same thing at the same
/// moment: what a split of audio streams leaves on rows of their own, and
/// what a merge folds back together.
#[frb(ignore)]
fn same_stretch(clip: &Clip, other: &Clip) -> bool {
    other.id != clip.id
        && other.source == clip.source
        && other.link == clip.link
        && other.place_start == clip.place_start
        && other.place_duration == clip.place_duration
        && other.source_in == clip.source_in
        && other.retime == clip.retime
}

/// Whether `clip` shares any of the row with the span `start..end`.
#[frb(ignore)]
fn covers(clip: &Clip, start: Rational, end: Rational) -> bool {
    clip.place_start < end && start < clip.place_end()
}

/// Whether `after` follows `before` across an edit point: it starts inside
/// `before` or at its end, and runs on past it. Abutting, the two are a cut.
/// Overlapping, they are a dissolve, or a crossfade on a sound row.
#[frb(ignore)]
fn follows(before: &Clip, after: &Clip) -> bool {
    before.place_start <= after.place_start
        && after.place_start <= before.place_end()
        && before.place_end() <= after.place_end()
}

/// Make clips into clips of their own: fresh ids, fresh effect instance ids,
/// and each link among them swapped for a fresh one, so the copies are linked
/// to each other and not to what they were copied from.
#[frb(ignore)]
fn renew<'c>(clips: impl Iterator<Item = &'c mut Clip>) {
    lumit_core::edits::identity::clips(clips);
}

/// One clip with its edges moved by `by_start` and `by_end`. With `ripple` a
/// moved head leaves the clip starting where it did and its end takes up the
/// difference, which is what lets the row close up or open behind it.
#[frb(ignore)]
fn retrimmed(clip: &Clip, by_start: Rational, by_end: Rational, ripple: bool) -> Option<Clip> {
    let end = clip.place_end().checked_add(by_end).ok()?;
    if !ripple {
        return trimmed(clip, clip.place_start.checked_add(by_start).ok()?, end);
    }
    let next = trimmed(clip, clip.place_start, end)?;
    let back = Rational::ZERO.checked_sub(by_start).ok()?;
    if by_start > Rational::ZERO {
        next.trim_start(next.place_start.checked_add(by_start).ok()?)?
            .slide(back)
    } else if by_start < Rational::ZERO {
        next.slide(back)?.extend_start(clip.place_start)
    } else {
        Some(next)
    }
}

impl CompositionReference {
    /// Put a span of a footage item down at `at_frame`: the Cut workspace's
    /// insert and overwrite, and the drop from its Source viewer.
    ///
    /// `source_in` and `source_out` are the marked span in seconds of source
    /// time. `target` is the Sequence layer to place on, or `None` for a new
    /// picture Sequence layer at the top of the stack. With `insert` the
    /// clips at or after `at_frame` on every unlocked Sequence layer move
    /// later to make room, a clip on the target that the point falls inside
    /// is cut there first, and layers of other kinds that start at or after
    /// the point move too. Without it the clip overwrites what it lands on.
    ///
    /// **A file with several audio streams** arrives as `arrival` says: its
    /// first stream as a file with one does, which is also what leaving it
    /// out means, every stream mixed in the one sound clip, or a linked sound
    /// clip to each stream, each on a sound row of its own.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn cut_place(
        &self,
        target: Option<LayerReference>,
        footage: &FootageReference,
        source_in: BridgeRational,
        source_out: BridgeRational,
        at_frame: i64,
        insert: bool,
        linked: bool,
        arrival: Option<BridgeStreamsArrival>,
    ) -> Result<BridgeCutResult, BridgeError> {
        let arrival = arrival.unwrap_or(BridgeStreamsArrival::First);
        cut(self, |edit| {
            edit.place(
                target.map(|layer| layer.id()),
                footage,
                source_in,
                source_out,
                at_frame,
                insert,
                linked,
                arrival,
                None,
            )
        })
    }

    /// Put the whole of `comp` down at `at_frame` as one clip, the drop of a
    /// composition from the Project panel. `target` is the picture Sequence
    /// layer to place on, or `None` for a new one at the top of the stack.
    /// The clip overwrites what it lands on.
    #[frb(sync)]
    pub fn cut_place_comp(
        &self,
        target: Option<LayerReference>,
        comp: &CompositionReference,
        at_frame: i64,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.place_comp(target, comp.id, at_frame))
    }

    /// **Place rows** in Cut: one clip of the graphics template `template`
    /// for each of `rows` of its data, one after another from `at_frame` on a
    /// new track, each following its row and as long as its row says.
    #[frb(sync)]
    pub fn cut_place_rows(
        &self,
        template: &CompositionReference,
        rows: Vec<u32>,
        at_frame: i64,
    ) -> Result<BridgeCutResult, BridgeError> {
        let doc = self.document()?;
        let copies = rows
            .into_iter()
            .filter_map(|row| crate::api::template::rows::row_copy(template, &doc, row))
            .collect();
        cut(self, |edit| {
            edit.place_copies(template.id, at_frame, copies)
        })
    }

    /// Put a solid down at `at_frame` as one clip, as long as a still, on
    /// `target` or a new picture Sequence layer at the top.
    #[frb(sync)]
    pub fn cut_place_solid(
        &self,
        target: Option<LayerReference>,
        solid: &crate::api::solid::SolidReference,
        at_frame: i64,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.place_solid(target, solid.id, at_frame))
    }

    /// **Split audio streams**: give each audio stream these clips sound a
    /// clip of its own, on a sound row of its own, linked to the clip it came
    /// off. Asked of a picture clip, it is the clip carrying its sound that is
    /// split. `Nothing` when no clip named sounds more than one stream.
    #[frb(sync)]
    pub fn cut_split_audio_streams(
        &self,
        clips: Vec<Uuid>,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.split_streams(&clips))
    }

    /// **Detach audio**: each heard picture clip named goes silent, and its
    /// sound goes down as a clip of its own on a sound row, linked to it.
    /// `Nothing` when no clip named is a heard picture clip with sound.
    #[frb(sync)]
    pub fn cut_detach_audio(&self, clips: Vec<Uuid>) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.detach(&clips))
    }

    /// **Attach audio**: each silent picture clip named takes back the sound
    /// of the clips linked to it that are still the same stretch, and those
    /// clips go. `Nothing` when no clip named has such a clip beside it.
    #[frb(sync)]
    pub fn cut_attach_audio(&self, clips: Vec<Uuid>) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.attach(&clips))
    }

    /// **Merge audio streams**: fold the clips split off these ones back into
    /// them, each left sounding the streams mixed, and take away a sound row
    /// that leaves empty. A clip that was never split is set to every stream
    /// its file has. `Nothing` when that changes no clip.
    #[frb(sync)]
    pub fn cut_merge_audio_streams(
        &self,
        clips: Vec<Uuid>,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.merge_streams(&clips))
    }

    /// Delete clips, on any Sequence layers of this composition. With
    /// `linked` the clips linked to them go too. With `ripple` what they
    /// leave is closed: everything after each span moves earlier by its
    /// length, on every unlocked Sequence layer. Without it they leave gaps.
    #[frb(sync)]
    pub fn cut_delete(
        &self,
        clips: Vec<Uuid>,
        ripple: bool,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.delete(&clips, ripple, linked))
    }

    /// Move clips by `by_frames`, overwriting what they land on.
    ///
    /// `grabbed` is the clip under the pointer and `target` the Sequence
    /// layer it was dropped on, or `None` to stay on its own. The other
    /// clips of its kind, picture or sound, cross as many layers of that
    /// kind as it does, and clips of the other kind keep their layer. With
    /// `linked` the clips linked to any of them move too. `how` carries the
    /// timeline's own switches ([`BridgeCutMove`]).
    #[frb(sync)]
    pub fn cut_move(
        &self,
        clips: Vec<Uuid>,
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        linked: bool,
        how: BridgeCutMove,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.move_by(&clips, grabbed, by_frames, target, linked, false, how)?
                .commit()
        })
    }

    /// Duplicate clips: [`Self::cut_move`] with the clips left where they
    /// are and copies of them making the move, overwriting what they land
    /// on. The copies are clips of their own, and a copied picture clip and
    /// its copied sound are linked to each other and not to the originals.
    #[frb(sync)]
    pub fn cut_duplicate(
        &self,
        clips: Vec<Uuid>,
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        linked: bool,
        how: BridgeCutMove,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.move_by(&clips, grabbed, by_frames, target, linked, true, how)?
                .commit()
        })
    }

    #[frb(sync)]
    #[allow(clippy::too_many_arguments)]
    pub fn cut_preview_move(
        &self,
        frame: u64,
        scale: f32,
        clips: Vec<Uuid>,
        grabbed: Uuid,
        by_frames: i64,
        target: Option<LayerReference>,
        linked: bool,
        copy: bool,
        how: BridgeCutMove,
    ) -> Result<(), BridgeError> {
        self.dispatch(WorkerRequest::RenderCutMovePreview(CutMovePreview {
            comp: self.clone(),
            frame,
            scale,
            clips,
            grabbed,
            by_frames,
            target,
            linked,
            copy,
            how,
        }))
    }

    /// Trim a clip so its edges land on `start_frame` and `end_frame`, as
    /// `LayerReference::trim_clip` does: an edge moving inward crops, one
    /// moving outward carries the clip on.
    ///
    /// With `ripple` everything after the clip follows its change of length,
    /// and a trimmed head leaves the clip starting where it did. Without it
    /// nothing else moves, and on a picture layer an edge is refused where it
    /// would cover a neighbour it only met, unless `overlap` (Auto
    /// crossfade) makes that a dissolve, or `transition` if one is named. An edge that overlaps its neighbour
    /// is a dissolve, and is dragged longer or shorter: it stays within the
    /// neighbour's span, and is refused as `Limit` past the end of its own
    /// media. With `linked` the clips linked to it take the same change.
    #[allow(clippy::too_many_arguments)]
    #[frb(sync)]
    pub fn cut_trim(
        &self,
        clip: Uuid,
        start_frame: i64,
        end_frame: i64,
        ripple: bool,
        linked: bool,
        overlap: bool,
        transition: Option<String>,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.trim(
                clip,
                start_frame,
                end_frame,
                ripple,
                linked,
                overlap,
                transition,
            )
        })
    }

    /// Stretch a clip so its edges land on `start_frame` and `end_frame`: it
    /// plays the same stretch of source at whatever speed that takes. With
    /// `ripple` everything after it follows its change of length, and with
    /// `linked` the clips linked to it stretch with it. On a picture layer it
    /// is refused where it would cover a neighbour.
    #[frb(sync)]
    pub fn cut_stretch(
        &self,
        clip: Uuid,
        start_frame: i64,
        end_frame: i64,
        ripple: bool,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |mut edit| {
            edit.stretch_in_place(clip, start_frame, end_frame, ripple, linked)?;
            edit.commit()
        })
    }

    /// Roll an edit point to `to_frame`: the clip on one side trims as the
    /// clip on the other extends, and nothing else moves.
    ///
    /// The edit point is the end of `clip` when `end_edge` is set, and its
    /// start otherwise. With `linked`, a linked clip whose own edge sits on
    /// the same edit point goes with it.
    #[frb(sync)]
    pub fn cut_roll(
        &self,
        clip: Uuid,
        end_edge: bool,
        to_frame: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.roll(clip, end_edge, to_frame, linked))
    }

    /// Slip a clip: it keeps its place and its length, and shows source
    /// `by_frames` later, or earlier for a negative count. The count is in
    /// this composition's frames. With `linked` its linked clips slip too.
    #[frb(sync)]
    pub fn cut_slip(
        &self,
        clip: Uuid,
        by_frames: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.slip(clip, by_frames, linked))
    }

    /// Slide a clip between its neighbours by `by_frames`: it keeps its
    /// length and its frames, and the clips either side trim and extend to
    /// stay against it. With `linked` its linked clips slide the same way on
    /// their own layers.
    #[frb(sync)]
    pub fn cut_slide(
        &self,
        clip: Uuid,
        by_frames: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.slide(clip, by_frames, linked))
    }

    /// Close the gap on `layer` that `at_frame` falls in: everything after
    /// it moves earlier by its length, on every unlocked Sequence layer.
    #[frb(sync)]
    pub fn cut_close_gap(
        &self,
        layer: &LayerReference,
        at_frame: i64,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.close_gap(layer, at_frame))
    }

    /// Razor: cut every clip under `at_frame` on `layers`, or on every
    /// unlocked Sequence layer when the list is empty. With `linked` a clip
    /// linked to one that was cut is cut too, and the later halves are
    /// linked to each other and no longer to the earlier ones. A plain
    /// footage layer named here is made a Sequence layer first, in the same
    /// undo step.
    #[frb(sync)]
    pub fn cut_razor(
        &self,
        layers: Vec<LayerReference>,
        at_frame: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.razor_at(&layers, at_frame, linked))
    }

    /// Put a transition of `frames` on one edge of a clip: its end when
    /// `end_edge` is set, and its start otherwise.
    ///
    /// Where another clip on the layer meets that edge, or already overlaps
    /// it, the two are made to overlap by that length, centred on the edit
    /// point: each is carried on by half into its own source, and the odd
    /// frame goes to the incoming clip. The overlap is the transition, a
    /// dissolve on a picture layer, drawn in a straight line, and a crossfade
    /// on a sound layer. A clip is not carried past the end of its media, so
    /// the overlap is the longest the two have source for, and `Limit` when
    /// neither has any.
    ///
    /// Where nothing meets the edge, the clip fades there on its own for that
    /// length, held to the clip's.
    ///
    /// No `frames` takes the transition off: an overlap is trimmed back to
    /// its middle so the clips abut, and a fade is cleared. With `linked` the
    /// clips linked to this one take the same at the same edge on their own
    /// layers.
    #[frb(sync)]
    pub fn cut_transition(
        &self,
        clip: Uuid,
        end_edge: bool,
        frames: i64,
        linked: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.transition(clip, end_edge, frames, linked))
    }

    /// Lift or extract a span: cut at `start_frame` and `end_frame` on
    /// `layers`, or on every unlocked Sequence layer when the list is empty,
    /// and delete what lies between.
    ///
    /// With `ripple` the span is closed, an extract: everything after it
    /// moves earlier by its length on every unlocked Sequence layer, refused
    /// as `Overlap` where a layer left out still holds a clip in the way.
    /// Without it the gap is left, a lift, and `Nothing` says no clip was in
    /// the span.
    #[frb(sync)]
    pub fn cut_remove_span(
        &self,
        start_frame: i64,
        end_frame: i64,
        layers: Vec<LayerReference>,
        ripple: bool,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.remove_span(start_frame, end_frame, &layers, ripple)
        })
    }

    /// Copy clips, and with `linked` the clips linked to them, for
    /// [`Self::cut_paste`]. They are kept until the next copy or until the
    /// project closes, through any change of composition, and the document
    /// is not touched.
    #[frb(sync)]
    pub fn cut_copy(&self, clips: Vec<Uuid>, linked: bool) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.copy(&clips, linked))
    }

    /// Paste the copied clips with the earliest of them at `at_frame`,
    /// overwriting what they land on. They arrive as clips of their own,
    /// linked to each other as the copied ones were.
    ///
    /// Clips copied off one layer land on one layer. With a `target`, that
    /// is the layer for the top-most picture clip, or the top-most sound clip
    /// when no picture was copied, and the rest follow as in
    /// [`Self::cut_move`]: clips of that kind keep their distance from it in
    /// layers, and clips of the other kind go back to the layers they were
    /// copied from, counted from the top. Without one they land as in
    /// [`Self::cut_place`]: picture on new layers at the top of the stack,
    /// and sound on the first sound layers with room. A layer that is
    /// missing is made, and a locked one refuses the paste.
    ///
    /// `Nothing` when nothing has been copied in this project, or an item a
    /// copied clip plays has since been deleted.
    #[frb(sync)]
    pub fn cut_paste(
        &self,
        at_frame: i64,
        target: Option<LayerReference>,
    ) -> Result<BridgeCutPaste, BridgeError> {
        let mut end_frame = at_frame;
        let result = cut(self, |edit| edit.paste(at_frame, target, &mut end_frame))?;
        Ok(BridgeCutPaste {
            result,
            end_frame: if result == BridgeCutResult::Done {
                end_frame
            } else {
                at_frame
            },
        })
    }

    /// Cut the selected time to the clipboard and close it across unlocked tracks.
    #[frb(sync)]
    pub fn cut_ripple_region(
        &self,
        start_frame: i64,
        end_frame: i64,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |mut edit| {
            let start = edit.time(start_frame.max(0))?;
            let end = edit.time(end_frame)?;
            if end <= start {
                return Err(BridgeCutResult::Nothing.into());
            }
            let length = end.checked_sub(start)?;
            edit.convert_for_clipboard(&[(start, end)], &[], false, true)?;
            let held = edit.held_spans(&[(start, end)], true)?;
            let rows = (0..edit.rows.len())
                .filter(|&r| edit.rows[r].ripples())
                .collect::<Vec<_>>();
            edit.take_span(start, end, &rows, true)?;
            edit.commit()?;
            let mut copied = COPIED.lock().map_err(|_| BridgeError::WriteFailed)?;
            *copied = Some((self.project_id(), held, Some(length)));
            Ok(())
        })
    }

    /// Insert a clipboard selection at the playhead, splitting every unlocked sequence row.
    #[frb(sync)]
    pub fn cut_ripple_paste(
        &self,
        at_frame: i64,
        target: Option<LayerReference>,
    ) -> Result<BridgeCutPaste, BridgeError> {
        let mut end_frame = at_frame;
        let result = cut(self, |mut edit| {
            let (held, length) = {
                let copied = COPIED.lock().map_err(|_| BridgeError::ReadFailed)?;
                let (_, held, length) = copied
                    .as_ref()
                    .filter(|(project, _, _)| *project == self.project_id())
                    .ok_or(BridgeCutResult::Nothing)?;
                (held.clone(), *length)
            };
            let at = edit.time(at_frame.max(0))?;
            edit.convert_for_clipboard(&[], &[at], false, true)?;
            edit.insert_clipboard(held, at, target, length, &mut end_frame)
        })?;
        Ok(BridgeCutPaste { result, end_frame })
    }

    /// **Paste attributes**: give each of `clips` the effects, fx switch,
    /// gain, opacity, blend mode and fades of the first clip copied, and its
    /// speed line laid along each one's length. `Nothing` when nothing is
    /// copied in this project.
    #[frb(sync)]
    pub fn cut_paste_attributes(&self, clips: Vec<Uuid>) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.paste_attributes(&clips))
    }

    /// **Takes.** A clip's takes are numbered with the one it shows as
    /// nought and the rest in the order T steps through them, as
    /// `BridgeClip::takes` lists them. A linked clip playing the same media
    /// takes the same change. Add `footage` to `clip` as a take, from its
    /// marked In or its start, and show it.
    #[frb(sync)]
    pub fn cut_add_take(
        &self,
        clip: Uuid,
        footage: &FootageReference,
    ) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| edit.add_take(clip, footage))
    }

    /// Show take number `take` of `clip`. `Nothing` for take nought or one
    /// it does not hold.
    #[frb(sync)]
    pub fn cut_set_take(&self, clip: Uuid, take: u32) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.turn_takes(&[clip], |c| c.showing_take(take as usize))
        })
    }

    /// Show each clip's next take, or with `back` the one before, round
    /// from the last to the first. `Nothing` when none holds another.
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

    /// Take away take number `take` of `clip`. Taking away the one shown
    /// shows the next.
    #[frb(sync)]
    pub fn cut_delete_take(&self, clip: Uuid, take: u32) -> Result<BridgeCutResult, BridgeError> {
        cut(self, |edit| {
            edit.turn_takes(&[clip], |c| c.without_take(take as usize))
        })
    }

    /// Match frame: the footage item and the moment of it that the clip
    /// under `frame` is showing, read through the clip's Retime.
    ///
    /// The clip is the one on `layer`, or without one on the top-most
    /// unlocked picture Sequence layer that has a clip there. A multicam
    /// clip answers for its angle's footage. `None` over a gap, and for a
    /// clip that plays any other composition.
    #[frb(sync)]
    pub fn cut_match_frame(
        &self,
        frame: i64,
        layer: Option<LayerReference>,
    ) -> Result<Option<BridgeMatchFrame>, BridgeError> {
        let doc = self
            .project()?
            .read()
            .map_err(|_| BridgeError::ReadFailed)?
            .store
            .snapshot();
        let comp = self.composition()?;
        let at = comp.frame_rate.time_of_frame(frame);
        let at = at.map_err(|_| BridgeError::InvalidTime)?.0;
        // Through a dissolve, the incoming clip is the one on top.
        let under = |l: &Layer| crate::editorial_placement::footage_at(&doc, l, at);
        let found = match layer {
            Some(layer) => comp
                .layers
                .iter()
                .find(|l| l.id == layer.id())
                .and_then(under),
            None => {
                let mut open = comp
                    .layers
                    .iter()
                    .filter(|l| !l.audio_only && !l.switches.locked);
                open.find_map(under)
            }
        };
        let Some(shown) = found else {
            return Ok(None);
        };
        Ok(Some(BridgeMatchFrame {
            footage: FootageReference {
                project: self.project_id(),
                id: shown.item,
            },
            source_time: BridgeRational {
                num: shown.source_time.num(),
                den: shown.source_time.den(),
            },
        }))
    }

    /// The composition a clip plays, made for it when it plays footage, for
    /// work on one clip that a Sequence layer has no room for.
    ///
    /// A clip that already plays a composition answers that one. Otherwise a
    /// composition is made, named for the footage and holding it as one
    /// layer from time zero: the file's own picture size and whole length at
    /// this composition's frame rate, with its work area on the stretch the
    /// clip plays. A still takes this composition's length and a sound file
    /// its size. The clip then plays the new composition and shows exactly
    /// what it showed, since its trim and its Retime are left as they are.
    /// One undo step, and a clip linked to this one is not touched.
    ///
    /// `None` when the clip's layer is locked.
    #[frb(sync)]
    pub fn cut_clip_to_composition(
        &self,
        clip: Uuid,
    ) -> Result<Option<CompositionReference>, BridgeError> {
        let mut made = None;
        let result = cut(self, |edit| edit.make_composition(clip, &mut made))?;
        let made = made.filter(|_| result == BridgeCutResult::Done);
        Ok(made.map(|id| CompositionReference::new(self.project_id(), id)))
    }
}

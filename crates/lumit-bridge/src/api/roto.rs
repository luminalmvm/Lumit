//! The Roto brush's surface across the seam (docs/impl/roto.md §5–§8):
//! strokes and taps down, the two buttons down, the span, the progress and
//! what the overlay draws up.
//!
//! # In plain terms
//!
//! The cutting-out itself happens elsewhere — on its own thread, in
//! `lumit-render`, over the media file rather than over the layer. This module
//! is the doorway. It carries a scribble the user drew on the picture into the
//! document as a stroke, turns a press of **Propagate** into a job, and answers
//! "how far along is it, and how much of the shot does the matte cover" whenever
//! the panel repaints.
//!
//! **Nothing here does arithmetic the interface could not check.** A stroke
//! arrives already in **source raster pixels** — the viewer converts, because
//! only it knows the chain of transforms the pointer came through — and is
//! stored exactly as it arrives. A refusal comes back as a *reason*,
//! never as a sentence: the words are Dart's, from the arb, the way the camera
//! track's are (tracking.md §5c deviation 3).
//!
//! **The strokes ride the ordinary effect-stack commit.** Adding a stroke stages
//! it on the handle and `LayerReference::set_effects` commits, so a scribble is
//! one `SetLayerEffects`, one journal entry and one undo step, exactly as a
//! parameter edit or a shader edit is. There is no roto-shaped op, because there
//! is no roto-shaped question the stack commit cannot answer.

use flutter_rust_bridge::frb;
use lumit_core::model::LayerKind;
use lumit_core::roto::{RotoBlock, RotoPrompt, RotoStroke, RotoStrokeKind, ROTO_BRUSH};
pub mod clip;
use uuid::Uuid;

use crate::api::{effect::BridgeEffectInstance, layer::LayerReference, BridgeError};

/// The Roto brush's two Action parameters, by the ids its schema declares
/// (`crates/lumit-core/src/fx/effects/roto_brush.rs`). Spelled once, here,
/// because a typo would be silent: the press would simply do nothing.
pub(crate) const PROPAGATE: &str = "propagate";
pub(crate) const CANCEL: &str = "cancel";

// ---------------------------------------------------------------------------
// Strokes, down
// ---------------------------------------------------------------------------

/// What a stroke claims — the bridge's copy of
/// [`lumit_core::roto::RotoStrokeKind`], so Dart switches over a generated enum
/// rather than passing a number nobody checks.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRotoStrokeKind {
    /// This is the subject.
    Foreground,
    /// This is not.
    Background,
    /// Give this the refine band, whatever the segmentation decided.
    Refine,
}

impl BridgeRotoStrokeKind {
    fn read(self) -> RotoStrokeKind {
        match self {
            BridgeRotoStrokeKind::Foreground => RotoStrokeKind::Foreground,
            BridgeRotoStrokeKind::Background => RotoStrokeKind::Background,
            BridgeRotoStrokeKind::Refine => RotoStrokeKind::Refine,
        }
    }
}

/// One validated stroke from the wire's flat form. An odd-length `points`, a
/// stroke with none, a non-finite coordinate or a non-positive radius is
/// refused rather than stored: a stroke nobody can stamp is a stroke that
/// would silently do nothing.
fn stroke_of(
    points: &[f32],
    radius: f32,
    kind: BridgeRotoStrokeKind,
    frame: i64,
) -> Result<RotoStroke, BridgeError> {
    if points.is_empty() || !points.len().is_multiple_of(2) || !points.iter().all(|v| v.is_finite())
    {
        return Err(BridgeError::InvalidParam);
    }
    if !radius.is_finite() || radius <= 0.0 {
        return Err(BridgeError::InvalidParam);
    }
    Ok(RotoStroke {
        id: Uuid::now_v7(),
        points: points.chunks_exact(2).map(|p| (p[0], p[1])).collect(),
        radius,
        kind: kind.read(),
        frame,
    })
}

/// One validated prompt from the wire's flat form.
///
/// An odd-length `points`, a prompt with none, a non-finite coordinate, a label
/// per point that is not there, and a label that is neither for the subject nor
/// against it are each refused rather than stored: a tap the model cannot read
/// is a tap that would silently do nothing.
fn prompt_of(points: &[f32], labels: &[u8], frame: i64) -> Result<RotoPrompt, BridgeError> {
    if points.is_empty() || !points.len().is_multiple_of(2) || !points.iter().all(|v| v.is_finite())
    {
        return Err(BridgeError::InvalidParam);
    }
    if labels.len() != points.len() / 2 || !labels.iter().all(|label| *label <= 1) {
        return Err(BridgeError::InvalidParam);
    }
    Ok(RotoPrompt {
        id: Uuid::now_v7(),
        frame,
        points: points.chunks_exact(2).map(|p| (p[0], p[1])).collect(),
        labels: labels.to_vec(),
    })
}

impl LayerReference {
    /// The first scribble on a layer that carries no Roto brush: add the brush
    /// **and** file the stroke, in one commit.
    ///
    /// The stroke rides *inside* the new instance, so the whole gesture is one
    /// `SetLayerEffects` — one op, one journal entry, one undo step, exactly
    /// what a scribble on a layer that already had the brush costs. Landing the
    /// stroke in the instance before it is pushed is what keeps it to one op,
    /// where `add_effect` plus a stroke would be two. The stroke sets the base
    /// frame, as a first stroke always does.
    ///
    /// Answers the new instance's id — what the release-time solve
    /// ([`roto_solve_frame`]) and the overlay's next read are addressed to.
    #[frb(sync)]
    pub fn roto_first_stroke(
        &self,
        points: Vec<f32>,
        radius: f32,
        kind: BridgeRotoStrokeKind,
        frame: i64,
    ) -> Result<Uuid, BridgeError> {
        let stroke = stroke_of(&points, radius, kind, frame)?;
        let comp = self.composition()?;
        // Exactly what `add_effect` builds, minus its driver fork — the Roto
        // brush is an image op — so the instance a scribble adds and the one
        // the menu adds cannot drift apart.
        let mut instance = lumit_core::fx::builtins::instantiate_for_raster(
            ROTO_BRUSH,
            f64::from(comp.width),
            f64::from(comp.height),
        )
        .ok_or(BridgeError::UnknownEffectName)?;
        lumit_core::fx::builtins::point_self_layer_params_at(&mut instance, self.layer_id);
        instance.roto = Some(RotoBlock {
            base_frame: Some(frame),
            strokes: vec![stroke],
            prompts: Vec::new(),
        });
        let id = instance.id;
        self.with_effects(move |effects| {
            effects.push(instance);
            Ok(())
        })?;
        Ok(id)
    }
}

impl BridgeEffectInstance {
    /// Add one stroke to this Roto brush, on the **staged** copy.
    ///
    /// `points` are `[x0, y0, x1, y1, …]` in **source raster pixels** on the
    /// unaltered footage — the viewer converts, because only it knows the chain
    /// of transforms the pointer came through, and the matte has to describe the
    /// file's frames rather than this comp's. `frame` is the source
    /// frame the stroke was drawn on.
    ///
    /// **The first stroke sets the base frame**, which is what makes Propagate
    /// answerable at all; a later stroke on another frame is a *correction* and
    /// leaves the base where it is. Moving the base is
    /// [`Self::roto_set_base_frame`], deliberately a separate gesture.
    ///
    /// An odd-length `points`, a stroke with none, or a non-finite coordinate is
    /// refused rather than stored: a stroke nobody can stamp is a stroke that
    /// would silently do nothing.
    #[frb(sync)]
    pub fn roto_add_stroke(
        &mut self,
        points: Vec<f32>,
        radius: f32,
        kind: BridgeRotoStrokeKind,
        frame: i64,
    ) -> Result<(), BridgeError> {
        if self.effect.effect.match_name != ROTO_BRUSH {
            return Err(BridgeError::InvalidEffect);
        }
        let stroke = stroke_of(&points, radius, kind, frame)?;
        let block = self.roto_block_mut();
        block.base_frame.get_or_insert(frame);
        block.strokes.push(stroke);
        Ok(())
    }

    /// Add one segmentation prompt to this Roto brush, on the **staged** copy.
    ///
    /// `points` are `[x0, y0, x1, y1, …]` in **source raster pixels**, as a
    /// stroke's are and for the same reason, and `labels` carries one byte a
    /// point: 1 for a tap on the subject, 0 for one against it. `frame` is the
    /// source frame they were tapped on.
    ///
    /// **The first tap sets the base frame**, exactly as the first stroke does,
    /// so a brush seeded by a prompt alone has somewhere to propagate from.
    ///
    /// The taps are read by the segmentation model only where the effect's seed
    /// row says Segment; stored on a brush seeded by its strokes they change
    /// nothing and cost nothing, which is what makes the row a switch rather
    /// than a mode the document has to be converted between.
    ///
    /// **A tap on any other frame is refused**, because the model is only ever
    /// asked about the base frame (docs/impl/addons.md §6.2). Stored anywhere
    /// else it would be hashed into every frame's name on that side of the
    /// base, retiring cached mattes while changing no picture at all.
    #[frb(sync)]
    pub fn roto_add_prompt(
        &mut self,
        points: Vec<f32>,
        labels: Vec<u8>,
        frame: i64,
    ) -> Result<(), BridgeError> {
        if self.effect.effect.match_name != ROTO_BRUSH {
            return Err(BridgeError::InvalidEffect);
        }
        let prompt = prompt_of(&points, &labels, frame)?;
        let block = self.roto_block_mut();
        if block.base_frame.is_some_and(|base| base != frame) {
            return Err(BridgeError::InvalidParam);
        }
        block.base_frame.get_or_insert(frame);
        block.prompts.push(prompt);
        Ok(())
    }

    /// Move the base frame — the frame propagation runs outward from — on the
    /// staged copy.
    ///
    /// A real edit and not a preference: every cached matte depends on it, so
    /// moving it retires the whole run, which is exactly what a user asking for
    /// the shot to be re-decided from somewhere else means.
    ///
    /// The taps the new base can never read go with it, in this same staged
    /// edit so one undo brings them back: the model is only ever asked about
    /// the base frame, and a tap stranded on the old one would keep renaming
    /// mattes without changing a picture (docs/impl/addons.md §6.2).
    #[frb(sync)]
    pub fn roto_set_base_frame(&mut self, frame: Option<i64>) -> Result<(), BridgeError> {
        if self.effect.effect.match_name != ROTO_BRUSH {
            return Err(BridgeError::InvalidEffect);
        }
        let block = self.roto_block_mut();
        block.base_frame = frame;
        block.prompts.retain(|p| Some(p.frame) == frame);
        Ok(())
    }

    /// Throw away every stroke and the base frame, on the staged copy — the
    /// panel's "start again". The cached mattes are not touched: they are keyed
    /// by the strokes that made them, so they are simply never asked for again,
    /// and an undo brings the strokes and their mattes both back.
    #[frb(sync)]
    pub fn roto_clear(&mut self) -> Result<(), BridgeError> {
        if self.effect.effect.match_name != ROTO_BRUSH {
            return Err(BridgeError::InvalidEffect);
        }
        self.effect.roto = None;
        Ok(())
    }

    /// Every stroke this instance holds, for the overlay to draw.
    ///
    /// Read on the gesture that needs it and on a document revision moving —
    /// never per rebuild, which is the contract every other panel read has.
    #[frb(sync)]
    pub fn roto_strokes(&self) -> Vec<BridgeRotoStroke> {
        self.roto_block()
            .map(|block| {
                block
                    .strokes
                    .iter()
                    .map(|s| BridgeRotoStroke {
                        id: s.id,
                        points: s.points.iter().flat_map(|p| [p.0, p.1]).collect(),
                        radius: s.radius,
                        kind: match s.kind {
                            RotoStrokeKind::Foreground => BridgeRotoStrokeKind::Foreground,
                            RotoStrokeKind::Background => BridgeRotoStrokeKind::Background,
                            RotoStrokeKind::Refine => BridgeRotoStrokeKind::Refine,
                        },
                        frame: s.frame,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every segmentation prompt this instance holds, for the overlay to draw
    /// as rings over the picture.
    ///
    /// Read beside [`Self::roto_strokes`] and on the same terms: once a frame
    /// and once a document revision, never per rebuild.
    #[frb(sync)]
    pub fn roto_prompts(&self) -> Vec<BridgeRotoPrompt> {
        self.roto_block()
            .map(|block| {
                block
                    .prompts
                    .iter()
                    .map(|p| BridgeRotoPrompt {
                        id: p.id,
                        points: p.points.iter().flat_map(|at| [at.0, at.1]).collect(),
                        labels: p.labels.clone(),
                        frame: p.frame,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The frame the propagation runs outward from, or `None` on a brush
    /// nothing has been drawn or tapped on yet.
    ///
    /// The Viewer needs it to know whether the frame on screen is the one a tap
    /// may seed: a prompt is only ever read on the base frame, so a tap
    /// anywhere else is the ordinary dab of a stroke it has always been.
    #[frb(sync)]
    pub fn roto_base_frame(&self) -> Option<i64> {
        self.roto_block().and_then(|block| block.base_frame)
    }

    #[frb(ignore)]
    fn roto_block(&self) -> Option<&RotoBlock> {
        self.effect.roto.as_ref()
    }

    #[frb(ignore)]
    fn roto_block_mut(&mut self) -> &mut RotoBlock {
        self.effect.roto.get_or_insert_with(RotoBlock::default)
    }
}

/// One stored stroke, as the overlay draws it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeRotoStroke {
    pub id: Uuid,
    /// `[x0, y0, x1, y1, …]` in source raster pixels.
    pub points: Vec<f32>,
    pub radius: f32,
    pub kind: BridgeRotoStrokeKind,
    pub frame: i64,
}

/// One stored prompt, as the overlay draws it.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeRotoPrompt {
    pub id: Uuid,
    /// `[x0, y0, x1, y1, …]` in source raster pixels, as a stroke's are.
    pub points: Vec<f32>,
    /// One byte a point: 1 for a tap on the subject, 0 for one against it.
    pub labels: Vec<u8>,
    pub frame: i64,
}

// ---------------------------------------------------------------------------
// The status row, up
// ---------------------------------------------------------------------------

/// How far a propagation has got — the bridge form of
/// [`lumit_render::roto::Progress`], flattened so the panel reads fields rather
/// than unwrapping a shape.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRotoStage {
    /// Nothing has ever been asked for this brush in this session.
    Idle,
    /// Accepted, not started.
    Queued,
    /// Working outward from the base frame.
    Solving,
    /// There is a run in the store.
    Done,
    /// Stopped between frames. **The finished prefix was kept**, so the
    /// span below is real and a later Propagate resumes from it.
    Cancelled,
    /// Refused — see [`BridgeRotoStatus::failure`].
    Failed,
}

/// Why a propagation produced no mattes.
///
/// A **reason, not a sentence**: the engine's own `RotoFailure` carries
/// English, and English crossing here would ship untranslated inside a
/// translated window. Dart switches over this and picks the arb key, which is
/// the shape `BridgeTrackFailure` already uses.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRotoFailure {
    /// No resolved media fingerprint — nothing to key a cache with.
    Offline,
    /// No optical flow on this device. Refused rather than degraded to the CPU
    /// oracle, which at seconds a frame pair would look like a hang.
    FlowUnavailable,
    /// One propagation at a time.
    Busy,
    /// Propagate pressed before any stroke.
    NoBaseFrame,
    /// The media could not be opened, or carries no video.
    Unreadable,
    /// Opened, but with no frames to propagate through.
    NoFrames,
    /// The base frame's strokes do not describe a subject.
    NoSeeds,
    /// The seed row asks for a segmentation model and this machine has not got
    /// one. The Addons page is where that is mended.
    ModelMissing,
    /// The model is installed and would not open or would not run.
    ModelFailed,
}

impl BridgeRotoFailure {
    fn read(e: lumit_render::roto::RotoFailure) -> BridgeRotoFailure {
        use lumit_render::roto::RotoFailure as F;
        match e {
            F::Offline => BridgeRotoFailure::Offline,
            F::FlowUnavailable => BridgeRotoFailure::FlowUnavailable,
            F::Busy => BridgeRotoFailure::Busy,
            F::NoBaseFrame => BridgeRotoFailure::NoBaseFrame,
            F::Unreadable => BridgeRotoFailure::Unreadable,
            F::NoFrames => BridgeRotoFailure::NoFrames,
            F::NoSeeds => BridgeRotoFailure::NoSeeds,
            F::ModelMissing => BridgeRotoFailure::ModelMissing,
            F::ModelFailed => BridgeRotoFailure::ModelFailed,
        }
    }
}

/// Everything the Roto brush's status row draws, in one crossing.
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BridgeRotoStatus {
    pub stage: BridgeRotoStage,
    /// Frames finished so far, and how many the clip has. Both zero outside
    /// [`BridgeRotoStage::Solving`].
    pub done: u32,
    pub total: u32,
    /// How many of `done` were **copied** from an earlier run rather than
    /// solved — the number that makes prefix reuse visible to the person
    /// waiting (docs/impl/roto.md §5).
    pub reused: u32,
    /// Set only at [`BridgeRotoStage::Failed`].
    pub failure: Option<BridgeRotoFailure>,
    /// The span the matte actually covers, in **source** frames, or `None`
    /// before anything has been propagated. Outside it the effect is a
    /// passthrough and the panel says so.
    pub first_frame: Option<i64>,
    pub last_frame: Option<i64>,
    /// How many frames the clip has, against which the span is whole or
    /// partial. Zero when nothing has been propagated.
    pub clip_frames: u32,
    /// Whether there is a base frame at all — what makes Propagate offerable
    /// rather than a button that refuses.
    pub base_frame: Option<i64>,
    /// How many strokes the instance holds.
    pub strokes: u32,
    /// How many segmentation prompts it holds, which is what the card counts
    /// when the seed row says Segment.
    pub prompts: u32,
    /// Whether the seed row says Segment. The taps are only what the base
    /// frame is cut from where it does, so this is what decides which idle
    /// sentence the card reads - the engine's question, not the view's.
    pub segments: bool,
}

/// The Roto brush `effect` on `layer`, as its status row draws it.
///
/// **Polled while it is moving and never otherwise** (the camera track's §5c
/// second deviation): a press moves no document revision, so there is nothing to
/// refresh against, and the engine keeps progress as a value in a map precisely
/// so nobody has to hold a subscription.
#[frb(sync)]
pub fn roto_status(layer: LayerReference, effect: Uuid) -> Result<BridgeRotoStatus, BridgeError> {
    let item = layer.item()?;
    let fx =
        lumit_core::planes::sources::instance(&item, effect).ok_or(BridgeError::InvalidEffect)?;
    status_of(fx)
}

/// One Roto brush's status, wherever it lives: on a layer, or as a box in a
/// node graph. The store is keyed by the instance alone, so the reading is the
/// same either way.
pub(crate) fn status_of(
    fx: &lumit_core::model::EffectInstance,
) -> Result<BridgeRotoStatus, BridgeError> {
    if fx.effect.match_name != ROTO_BRUSH {
        return Err(BridgeError::InvalidEffect);
    }
    let effect = fx.id;
    let block = fx.roto.clone().unwrap_or_default();
    let run = lumit_render::roto::propagated(effect);
    let (stage, done, total, reused, failure) = match lumit_render::roto::progress(effect) {
        None => (BridgeRotoStage::Idle, 0, 0, 0, None),
        Some(lumit_render::roto::Progress::Queued) => (BridgeRotoStage::Queued, 0, 0, 0, None),
        Some(lumit_render::roto::Progress::Solving {
            done,
            total,
            reused,
        }) => (
            BridgeRotoStage::Solving,
            done as u32,
            total as u32,
            reused as u32,
            None,
        ),
        Some(lumit_render::roto::Progress::Done) => (BridgeRotoStage::Done, 0, 0, 0, None),
        Some(lumit_render::roto::Progress::Cancelled) => {
            (BridgeRotoStage::Cancelled, 0, 0, 0, None)
        }
        Some(lumit_render::roto::Progress::Failed(e)) => (
            BridgeRotoStage::Failed,
            0,
            0,
            0,
            Some(BridgeRotoFailure::read(e)),
        ),
    };
    Ok(BridgeRotoStatus {
        stage,
        done,
        total,
        reused,
        failure,
        first_frame: run.as_ref().map(|r| r.first_frame),
        last_frame: run.as_ref().map(|r| r.last_frame),
        clip_frames: run.as_ref().map_or(0, |r| r.clip_frames as u32),
        base_frame: block.base_frame,
        strokes: block.strokes.len() as u32,
        prompts: block.prompts.len() as u32,
        segments: lumit_core::roto::RotoSettings::of(fx).segments(),
    })
}

// ---------------------------------------------------------------------------
// Which frame of the file is on screen, and where its matte's edge runs
// ---------------------------------------------------------------------------

/// Which frame of the **file** this layer is showing at composition frame
/// `frame`.
///
/// A stroke's `frame` is a source frame index, and the viewer only knows the
/// composition's ruler. Between the two sit the layer's start offset and its
/// Retime map, both of which live in the document and neither of which Dart can
/// evaluate — a Retime is a property curve. So the one number the gesture is
/// missing is asked for here, through exactly the arithmetic the decode planner
/// does (`layer_time` → `source_time_at` → `frame_pick`), because a stroke filed
/// against the wrong frame of a retimed layer would seed a frame the user never
/// looked at and be silently, invisibly wrong.
///
/// Read on a frame change and held, never per rebuild.
///
/// A Precomp layer answers with the frame of its nested comp, which is what a
/// propagation over one renders and counts by.
///
/// `NotFootage` for any other kind of layer, and for media that will not
/// probe: a Roto brush on a layer with nothing behind it has no source frame
/// to name, which is a refusal rather than a guess at zero.
#[frb(sync)]
pub fn roto_source_frame(layer: LayerReference, frame: i64) -> Result<i64, BridgeError> {
    let comp = layer.composition()?;
    let item = layer.item()?;
    let t_comp = comp
        .frame_rate
        .time_of_frame(frame)
        .map_err(|_| BridgeError::InvalidParam)?;
    let lt = lumit_core::group::retime::shown_at(&comp, &item, t_comp.0.to_f64());
    if let LayerKind::Sequence { clips } = &item.kind {
        let shown = lumit_core::sequence::resolve(clips, lt);
        let Some((_, lumit_core::sequence::ClipSource::Footage(media), at)) = shown else {
            return Err(BridgeError::NotFootage);
        };
        return source_frame_at((layer.project_id, media), at);
    }
    source_frame_at(layer_source(&layer)?, item.source_time_at(lt))
}

/// The frames of `source`, first and last, the Frames row's `span` of source
/// seconds limits an analysis to, or `None` for all of them. The span comes
/// from [`lumit_core::planes::source_span`], for a layer or a node graph box,
/// and each end is picked as [`roto_source_frame`] picks one.
pub(crate) fn analysis_range(
    source: &Result<Source, BridgeError>,
    span: Option<(f64, f64)>,
) -> Option<(i64, i64)> {
    let ((a, b), source) = (span?, *source.as_ref().ok()?);
    Some((
        source_frame_at(source, a).ok()?,
        source_frame_at(source, b).ok()?,
    ))
}

/// The frame of the file at `source` that is showing at `source_time`: the
/// last step of [`roto_source_frame`], which a brush in a node graph takes too.
pub(crate) fn source_frame_at(source: Source, source_time: f64) -> Result<i64, BridgeError> {
    let (fps, frames, _) = media_rate(source)?;
    // `blend` false and no sample rate: the frame a stroke is filed against is
    // the frame the user is *looking at*, which is the nearest native one — a
    // blend pair names two, and a matte is filed under one.
    let (picked, _) = lumit_core::pixels::frame_pick(source_time, fps, frames, false, None);
    i64::try_from(picked).map_err(|_| BridgeError::InvalidParam)
}

/// Where an analysis's frames are: the project it is in, and the item they
/// come from. A footage item, whose file is decoded, or a composition, whose
/// frames are rendered.
pub(crate) type Source = (Uuid, Uuid);

/// What a layer's analysis reads: a footage layer's file, a Precomp layer's
/// nested comp, or `NotFootage` for any other kind, which has neither.
pub(crate) fn layer_source(layer: &LayerReference) -> Result<Source, BridgeError> {
    source_of(layer.project_id, Some(&layer.item()?))
}

pub(crate) fn source_of(
    project: Uuid,
    layer: Option<&lumit_core::model::Layer>,
) -> Result<Source, BridgeError> {
    match layer.map(|l| &l.kind) {
        Some(LayerKind::Footage { item }) => Ok((project, *item)),
        Some(LayerKind::Precomp { comp }) => Ok((project, *comp)),
        _ => Err(BridgeError::NotFootage),
    }
}

/// The composition `source` names and the document it is in, or `None` where
/// it names a footage item. An analysis of a comp renders its frames, so the
/// job is handed the document rather than a path.
pub(crate) fn comp_source(
    (project, item): Source,
) -> Option<(std::sync::Arc<lumit_core::model::Document>, Uuid)> {
    let project = crate::api::state::PROJECTS
        .read()
        .ok()?
        .get(&project)?
        .clone();
    let doc = project.read().ok()?.store.snapshot();
    doc.comp(item).is_some().then_some((doc, item))
}

/// The media's own rate, how many frames it runs and its picture's size, from
/// the probe cache.
///
/// The frame count is `duration × rate` rounded, which is the same sum
/// `add_footage_layer` sizes a clip's span with — the two must not disagree
/// about where a shot ends. It is a frame coarser than the media index's exact
/// count, and it is used for one thing: clamping the last frame.
#[frb(ignore)]
pub(crate) fn media_rate(
    (project, media): Source,
) -> Result<(f64, usize, (u32, u32)), BridgeError> {
    let project = crate::api::state::PROJECTS
        .read()
        .map_err(|_| BridgeError::ReadFailed)?
        .get(&project)
        .ok_or(BridgeError::InvalidProject)?
        .clone();
    let state = project.read().map_err(|_| BridgeError::ReadFailed)?;
    let doc = state.store.snapshot();
    // A comp's own rate, length and size, for a Precomp layer.
    if let Some(comp) = doc.comp(media) {
        let frames = comp
            .frame_rate
            .frame_at(lumit_core::time::CompTime(comp.duration.0));
        let frames = usize::try_from(frames).unwrap_or(0).max(1);
        return Ok((comp.frame_rate.fps(), frames, (comp.width, comp.height)));
    }
    let footage = doc
        .items
        .iter()
        .find_map(|i| match i {
            lumit_core::model::ProjectItem::Footage(f) if f.id == media => Some(f),
            _ => None,
        })
        .ok_or(BridgeError::InvalidItem)?;

    #[cfg(feature = "media")]
    {
        let src = crate::api::footage::FootageReference::resolve_source(&state, footage)
            .ok_or(BridgeError::NotFootage)?;
        let info = crate::probe::ensure_probed(&src).ok_or(BridgeError::NotFootage)?;
        let video = info.video.as_ref().ok_or(BridgeError::NotFootage)?;
        let fps = video.fps();
        if fps <= 0.0 {
            return Err(BridgeError::NotFootage);
        }
        let frames = (info.duration_seconds * fps).round().max(1.0) as usize;
        Ok((fps, frames, (video.width, video.height)))
    }

    // Without a decoder nothing probes, and a rate invented here would file
    // strokes against frames no build with a decoder agrees about.
    #[cfg(not(feature = "media"))]
    {
        let _ = footage;
        Err(BridgeError::NotFootage)
    }
}

/// How many boundary points cross at most. Twelve thousand outlines a subject
/// at 1080p several times over; past that the outline is sent on a coarser grid
/// rather than cut short, so a busy matte draws a rougher edge and never half.
const MAX_BOUNDARY_POINTS: usize = 12_000;

/// Where the propagated matte's **edge** runs at `frame`, as
/// `[x0, y0, x1, y1, …]` in source raster pixels.
///
/// The Roto brush's **Boundary** view keeps the picture and asks the viewer to
/// draw the edge over it (`lumit_core::fx::effects::roto_brush::VIEW_OPTIONS`),
/// which is the overlay's business rather than the stack's. This is the one
/// thing the overlay cannot work out for itself: the matte is in the store, and
/// the matte itself deliberately never crosses (docs/17) — it is two megabytes
/// a frame of pixels the render path already reads on its own way to the card.
/// Its outline is a few thousand numbers.
///
/// Empty — no run, outside the propagated span, the cache folder deleted — is
/// the passthrough's honest answer and never a fault.
///
/// ponytail: a full-plane scan per frame change (~2 ms at 1080p) emitting edge
/// *pixels*, which the overlay joins, rather than a traced contour. The upgrade
/// is a contour traced once and filed with the run. Observable trigger: a scrub
/// with the overlay up dropping frames.
#[frb(sync)]
pub fn roto_boundary(effect: Uuid, frame: i64) -> Vec<f32> {
    match lumit_render::roto::matte(effect, frame) {
        Some((width, height, gray)) => boundary_of(width, height, &gray),
        None => Vec::new(),
    }
}

/// [`roto_boundary`]'s scan, over a plane rather than over the store — so the
/// geometry can be asserted without a propagation, which is a minute of decoding
/// a real file away.
#[frb(ignore)]
fn boundary_of(width: u32, height: u32, gray: &[u8]) -> Vec<f32> {
    let (w, h) = (width as usize, height as usize);
    if w < 2 || h < 2 || gray.len() < w * h {
        return Vec::new();
    }
    // A pixel is on the edge when it disagrees with the neighbour to its right
    // or the one below — the same two comparisons the matte's own bounding box
    // is derived from, and enough to enclose the subject once.
    let edge = |i: usize| {
        (gray[i] >= 128) != (gray[i + 1] >= 128) || (gray[i] >= 128) != (gray[i + w] >= 128)
    };
    let mut count = 0usize;
    for y in 0..h - 1 {
        for x in 0..w - 1 {
            if edge(y * w + x) {
                count += 1;
            }
        }
    }
    if count == 0 {
        return Vec::new();
    }
    // Too many to send go as the squares of a coarser grid that hold an edge, so
    // neighbours still touch and the overlay can still join them.
    let mut step = count.div_ceil(MAX_BOUNDARY_POINTS).isqrt();
    loop {
        let wide = (w - 1).div_ceil(step);
        let mut held = vec![false; wide * (h - 1).div_ceil(step)];
        let mut out = Vec::with_capacity(count.min(MAX_BOUNDARY_POINTS) * 2);
        for y in 0..h - 1 {
            for x in 0..w - 1 {
                if !edge(y * w + x) {
                    continue;
                }
                let square = &mut held[y / step * wide + x / step];
                if !std::mem::replace(square, true) {
                    out.push((x / step * step) as f32);
                    out.push((y / step * step) as f32);
                }
            }
        }
        if out.len() <= MAX_BOUNDARY_POINTS * 2 {
            return out;
        }
        step += 1;
    }
}

// ---------------------------------------------------------------------------
// The buttons, down
// ---------------------------------------------------------------------------

/// The propagation job one Roto brush describes over the file or the comp at
/// `source`, the shared front half of a Propagate press and of the
/// release-time solve.
fn job_of(
    source: Source,
    fx: &lumit_core::model::EffectInstance,
) -> Result<lumit_render::roto::RotoJob, BridgeError> {
    if let Some((doc, comp)) = comp_source(source) {
        return Ok(lumit_render::roto::job_for_comp(fx, doc, comp, true));
    }
    let (path, fingerprint) = crate::api::track::media_source_in(source.0, source.1)?;
    lumit_render::roto::job_for(fx, path, &fingerprint, true).ok_or(BridgeError::NotFootage)
}

/// Press **Propagate** or **Cancel** on a Roto brush.
///
/// Reached through [`crate::api::track::fire_effect_action`], which is the one
/// doorway every Action press goes through — an Action carries no value, so a
/// press is an *event*: nothing is staged, nothing is committed, and no undo
/// entry appears.
///
/// `source` is the file the brush reads, or why it has none. It is asked for
/// only by Propagate: Cancel stops whatever is running whether or not the file
/// can still be found.
///
/// `range` is the source frames the Frames row allows, from
/// [`analysis_range`], or `None` for the whole shot.
pub(crate) fn press(
    source: Result<Source, BridgeError>,
    fx: &lumit_core::model::EffectInstance,
    param: &str,
    range: Option<(i64, i64)>,
) -> Result<(), BridgeError> {
    match param {
        CANCEL => {
            lumit_render::roto::cancel(fx.id);
            Ok(())
        }
        PROPAGATE => match lumit_render::roto::request(lumit_render::roto::RotoJob {
            range,
            ..job_of(source?, fx)?
        }) {
            lumit_render::roto::Requested::Started => Ok(()),
            // Every refusal has a name and the status row reads it back;
            // what the *press* owes the caller is only that it did not
            // start, which is one error rather than seven.
            lumit_render::roto::Requested::Refused(e) => {
                lumit_render::roto::note_refusal(fx.id, e);
                Err(BridgeError::AnalysisBusy)
            }
        },
        _ => Err(BridgeError::InvalidParam),
    }
}

/// Solve the scribbled frame's own matte, now — the release-time feedback a
/// committed stroke asks for (docs/impl/roto.md §6 step 1).
///
/// The same job a Propagate press builds, stopped after `frame`: the walk runs
/// from the base toward it, lends back every cached frame whose strokes did not
/// change, and files what it solves in the ordinary sidecar — so a later
/// Propagate resumes from it rather than repeating it. Progress lands in the
/// same map the status row polls, which is where "Solving…" comes from while
/// the second or so passes.
///
/// `true` when the job started. `false` is a **quiet** refusal — another job
/// holding the one slot, offline media — because this is best-effort feedback
/// on the way out of a gesture that already succeeded: the stroke is filed and
/// visible either way, and Propagate remains the press that reports its
/// refusals.
#[frb(sync)]
pub fn roto_solve_frame(
    layer: LayerReference,
    effect: Uuid,
    frame: i64,
) -> Result<bool, BridgeError> {
    let item = layer.item()?;
    let fx =
        lumit_core::planes::sources::instance(&item, effect).ok_or(BridgeError::InvalidEffect)?;
    let shown = lumit_core::planes::sources::behind(&item, effect);
    solve_frame(source_of(layer.project_id, shown.as_deref())?, fx, frame)
}

/// [`roto_solve_frame`]'s body, over whichever file the brush reads.
pub(crate) fn solve_frame(
    source: Source,
    fx: &lumit_core::model::EffectInstance,
    frame: i64,
) -> Result<bool, BridgeError> {
    if fx.effect.match_name != ROTO_BRUSH {
        return Err(BridgeError::InvalidEffect);
    }
    let mut job = job_of(source, fx)?;
    job.stop_after = Some(frame);
    Ok(matches!(
        lumit_render::roto::request(job),
        lumit_render::roto::Requested::Started
    ))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::{boundary_of, prompt_of, MAX_BOUNDARY_POINTS};
    use crate::api::BridgeError;

    /// A tap the model could not read is refused at the door rather than
    /// stored, because a prompt nobody can ask about is a prompt that would
    /// silently do nothing (docs/impl/addons.md §11 test 10).
    #[test]
    fn a_prompt_is_refused_unless_every_tap_can_be_read() {
        let good = prompt_of(&[10.0, 20.0, 30.0, 40.0], &[1, 0], 7).expect("two taps");
        assert_eq!(good.points, vec![(10.0, 20.0), (30.0, 40.0)]);
        assert_eq!(good.labels, vec![1, 0]);
        assert_eq!(good.frame, 7);

        for (points, labels) in [
            (vec![], vec![]),
            (vec![1.0], vec![1]),
            (vec![1.0, f32::NAN], vec![1]),
            (vec![f32::INFINITY, 2.0], vec![1]),
            (vec![1.0, 2.0], vec![]),
            (vec![1.0, 2.0], vec![1, 1]),
            (vec![1.0, 2.0], vec![2]),
        ] {
            assert!(
                matches!(
                    prompt_of(&points, &labels, 0),
                    Err(BridgeError::InvalidParam)
                ),
                "{points:?} with {labels:?} was stored"
            );
        }
    }

    /// A filled square in the middle of a small plane: the edge is the ring of
    /// pixels where the answer changes, and nothing inside or outside it.
    #[test]
    fn the_boundary_is_the_ring_where_the_matte_changes() {
        let (w, h) = (16u32, 16u32);
        let mut gray = vec![0u8; (w * h) as usize];
        for y in 4..12 {
            for x in 4..12 {
                gray[y * w as usize + x] = 255;
            }
        }
        let out = boundary_of(w, h, &gray);
        assert!(!out.is_empty(), "a square in a field has an edge");
        assert_eq!(out.len() % 2, 0, "points cross as x, y pairs");
        for p in out.chunks_exact(2) {
            let (x, y) = (p[0], p[1]);
            // Every emitted point sits on the square's rim — one pixel outside
            // it on the low side, on it on the high side, never in its middle
            // and never out in the empty field.
            let near = (3.0..=11.0).contains(&x) && (3.0..=11.0).contains(&y);
            assert!(near, "({x}, {y}) is not on the square's rim");
            let inside = (4.0..=10.0).contains(&x) && (4.0..=10.0).contains(&y);
            assert!(!inside, "({x}, {y}) is in the square's middle");
        }
    }

    /// A matte noisy enough to put an edge under every pixel goes on a coarser
    /// grid and is not cut short: the cap holds, and the last point is still near
    /// the bottom of the picture.
    #[test]
    fn a_busy_matte_goes_on_a_coarser_grid_rather_than_being_cut_short() {
        let (w, h) = (400u32, 400u32);
        // A checkerboard: every pixel disagrees with both its neighbours.
        let gray: Vec<u8> = (0..(w * h) as usize)
            .map(|i| {
                let (x, y) = (i % w as usize, i / w as usize);
                if (x + y) % 2 == 0 {
                    255
                } else {
                    0
                }
            })
            .collect();
        let out = boundary_of(w, h, &gray);
        assert!(out.len() / 2 <= MAX_BOUNDARY_POINTS, "the cap holds");
        assert!(out.len() / 2 > MAX_BOUNDARY_POINTS / 2, "and is nearly met");
        assert!(out.iter().all(|v| v % 4.0 == 0.0), "on one even grid");
        let last_y = out[out.len() - 1];
        assert!(
            last_y > f32::from(h as u16) * 0.9,
            "the outline reaches the bottom of the picture rather than stopping \
             where the cap ran out"
        );
    }
}

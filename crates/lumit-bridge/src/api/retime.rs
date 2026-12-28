//! How a layer's in-between frames are made.
//!
//! # In plain terms
//!
//! When a layer asks for a moment of its source that falls between two real
//! frames — which is what retiming does constantly, and what any mismatch of
//! rates does anyway — something has to decide which pixels to show. Nearest
//! shows the closer of the two frames, blend crossfades them, flow synthesises
//! a new one. That is all this file is (docs/04-RETIMING.md §10).
//!
//! **Retiming itself is not here.** The map from a layer's own clock to its
//! source's is the layer's `retime` property — an ordinary keyframable property
//! edited in the graph editor, reached through `layer.rs`. This file
//! used to hold a second, rival retime store with its own constant-speed,
//! reverse-gate and enable controls. That store is gone, leaving the one thing
//! that was never part of the map to begin with. §10 is explicit that the
//! policy and the map are orthogonal, and now the code says so too.

use flutter_rust_bridge::frb;
use lumit_core::model::{Layer, LayerKind};
use lumit_core::ops::Op;
use lumit_core::retime::Interpolation;
use lumit_core::sequence::{Clip, ClipSource};

use crate::api::{layer::LayerReference, BridgeError};

/// How a source frame is chosen when the map lands between two (docs/04 §10).
#[frb(non_opaque)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeRetimeInterp {
    /// Round to the nearest source frame — crisp and deterministic.
    Nearest,
    /// Crossfade the two neighbours.
    Blend,
    /// Optical-flow synthesis: the engine measures how everything
    /// moved between the two frames and paints the one in between.
    Flow,
}

impl BridgeRetimeInterp {
    #[frb(ignore)]
    pub(crate) fn read(value: &Interpolation) -> Self {
        match value {
            Interpolation::Nearest => Self::Nearest,
            Interpolation::Blend => Self::Blend,
            Interpolation::Flow(_) => Self::Flow,
        }
    }
}

/// A footage layer's Flow group (docs/08 §3.1), flat for the bridge.
///
/// Every field is a picture-changing parameter, so every field is part of the
/// frame's identity — see `feed_interp`. Read and written whole: a group of
/// eight settings edited one at a time would need eight round trips and eight
/// undo steps to do what one does.
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeFlowParams {
    /// 0 the built-in engine, 1 RIFE, which one paints the in-between frame
    /// (docs/impl/addons.md §6.3). RIFE is an addon the user installs, and a
    /// machine without it previews with the built-in engine and says so on the
    /// row; see [`flow_engine_state`].
    pub engine: u32,
    /// 0 native, 1 half, 2 quarter — the size flow is *measured* at,
    /// independent of the preview quality tier.
    pub resolution: u32,
    /// 0 low, 1 medium, 2 high, 3 ultra — pyramid depth and refinement effort.
    pub detail: u32,
    /// 0–100. High means fewer tears and a gloopier field.
    pub smoothness: f64,
    /// 0 visible-only, 1 blend.
    pub occlusion: u32,
    /// 0 blend, 1 nearest — what shows where confidence is too low.
    pub fallback: u32,
    /// Bias static, detailed regions toward a plain blend, so a game HUD does
    /// not smear across the frame.
    pub hud_guard: bool,
    /// Force flow on where the engagement gate would decline it.
    pub always: bool,
}

impl BridgeFlowParams {
    #[frb(ignore)]
    pub(crate) fn from_core(p: &lumit_core::retime::FlowParams) -> Self {
        Self {
            engine: p.engine.code(),
            resolution: p.resolution.code(),
            detail: p.detail.code(),
            smoothness: p.smoothness,
            occlusion: p.occlusion.code(),
            fallback: p.fallback.code(),
            hud_guard: p.hud_guard,
            always: p.always,
        }
    }

    /// Fold onto an existing set, so the keyframed input rate and any
    /// forward-compatible fields survive an edit of the plain ones.
    fn onto(&self, base: &lumit_core::retime::FlowParams) -> lumit_core::retime::FlowParams {
        use lumit_core::retime::{
            FlowEngineChoice, FlowFallback, FlowResolution, OcclusionMode, VectorDetail,
        };
        let mut out = base.clone();
        // An unknown code keeps what was there rather than snapping to a
        // default: the UI and the engine disagreeing is a bug, not a reason to
        // silently change the user's picture.
        if let Some(v) = FlowEngineChoice::from_code(self.engine) {
            out.engine = v;
        }
        if let Some(v) = FlowResolution::from_code(self.resolution) {
            out.resolution = v;
        }
        if let Some(v) = VectorDetail::from_code(self.detail) {
            out.detail = v;
        }
        if let Some(v) = OcclusionMode::from_code(self.occlusion) {
            out.occlusion = v;
        }
        if let Some(v) = FlowFallback::from_code(self.fallback) {
            out.fallback = v;
        }
        out.smoothness = self.smoothness.clamp(0.0, 100.0);
        out.hud_guard = self.hud_guard;
        out.always = self.always;
        out
    }
}

#[frb(ignore)]
pub(crate) fn policy(layer: &Layer) -> &Interpolation {
    let LayerKind::Sequence { clips } = &layer.kind else {
        return &layer.interpolation;
    };
    let held = || clips.iter().filter(|c| picks(c)).map(|c| &c.interpolation);
    held()
        .find(|policy| matches!(policy, Interpolation::Flow(_)))
        .or_else(|| held().next())
        .unwrap_or(&layer.interpolation)
}

#[frb(ignore)]
pub(crate) fn all_set_to(layer: &Layer, value: BridgeRetimeInterp) -> bool {
    let set = |policy| BridgeRetimeInterp::read(policy) == value;
    match &layer.kind {
        LayerKind::Sequence { clips } => {
            let mut held = clips.iter().filter(|c| picks(c));
            held.all(|c| set(&c.interpolation))
        }
        _ => set(&layer.interpolation),
    }
}

#[frb(ignore)]
pub(crate) fn has_policy(layer: &Layer) -> bool {
    match &layer.kind {
        LayerKind::Footage { .. } | LayerKind::Precomp { .. } => true,
        LayerKind::Sequence { clips } => !layer.audio_only && clips.iter().any(picks),
        _ => false,
    }
}

fn picks(clip: &Clip) -> bool {
    matches!(clip.source, ClipSource::Footage(_))
}

impl LayerReference {
    /// How this layer's in-between frames are made.
    ///
    /// Every layer has an answer, retimed or not: a layer whose source runs at
    /// a different rate from its comp is already being asked for frames between
    /// the ones it has.
    #[frb(sync)]
    pub fn get_interpolation(&self) -> Result<BridgeRetimeInterp, BridgeError> {
        Ok(BridgeRetimeInterp::read(policy(&self.item()?)))
    }

    /// Choose how in-between frames are found. One undo step.
    ///
    /// Leaving Flow **parks** the group on the layer rather than dropping it,
    /// and coming back to Flow takes it out again, so comparing a flow shot
    /// against the plain one costs nothing (`Layer::parked_flow`). Both fields
    /// move in the same op, so one undo puts both back.
    #[frb(sync)]
    pub fn set_interpolation(&self, interpolation: BridgeRetimeInterp) -> Result<(), BridgeError> {
        self.edit_layer(
            crate::api::composition::layer_edit::BridgeLayerEdit::Interpolation {
                value: interpolation,
            },
        )?;
        Ok(())
    }

    #[frb(ignore)]
    pub(crate) fn interpolation_op(&self, layer: &Layer, interpolation: BridgeRetimeInterp) -> Op {
        let (interpolation, parked_flow) = match interpolation {
            BridgeRetimeInterp::Flow => (
                Interpolation::Flow(self.live_flow_params(layer)),
                // The tuning is live again; nothing left in the shed.
                None,
            ),
            other => {
                let parked = match policy(layer) {
                    Interpolation::Flow(p) => Some(Box::new(p.clone())),
                    // Already off — keep whatever was parked before.
                    _ => layer.parked_flow.clone(),
                };
                let policy = match other {
                    BridgeRetimeInterp::Blend => Interpolation::Blend,
                    _ => Interpolation::Nearest,
                };
                (policy, parked)
            }
        };
        self.policy_op(layer, interpolation, parked_flow)
    }

    fn policy_op(
        &self,
        layer: &Layer,
        interpolation: Interpolation,
        parked_flow: Option<Box<lumit_core::retime::FlowParams>>,
    ) -> Op {
        let (comp, id) = (self.comp_id, self.layer_id);
        let on_layer = |interpolation| Op::SetLayerInterpolation {
            comp,
            layer: id,
            interpolation,
            parked_flow,
        };
        let LayerKind::Sequence { clips } = &layer.kind else {
            return on_layer(interpolation);
        };
        let mut clips = clips.to_vec();
        for clip in clips.iter_mut().filter(|c| picks(c)) {
            clip.interpolation = interpolation.clone();
        }
        let on_clips = Op::SetSequenceClips {
            comp,
            layer: id,
            clips,
        };
        Op::Batch {
            ops: vec![on_clips, on_layer(layer.interpolation.clone())],
        }
    }

    /// The Flow parameters an edit should build on: the live ones, else the
    /// parked ones, else the defaults.
    fn live_flow_params(&self, layer: &Layer) -> lumit_core::retime::FlowParams {
        match policy(layer) {
            Interpolation::Flow(p) => p.clone(),
            _ => layer
                .parked_flow
                .as_deref()
                .cloned()
                .unwrap_or_else(Default::default),
        }
    }

    /// This layer's Flow group: the live one, else the parked one it would get
    /// back on, else the defaults — so the panel can show the controls it
    /// *would* have without the policy being Flow yet.
    #[frb(sync)]
    pub fn get_flow_params(&self) -> Result<BridgeFlowParams, BridgeError> {
        Ok(BridgeFlowParams::from_core(
            &self.live_flow_params(&self.item()?),
        ))
    }

    /// Write the Flow group. One undo step.
    ///
    /// Setting parameters *turns flow on* if it was off: the group is only
    /// reachable from a layer whose flow is live, and a write that silently did
    /// nothing would be worse than one that means what it says.
    #[frb(sync)]
    pub fn set_flow_params(&self, params: BridgeFlowParams) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let next = Interpolation::Flow(params.onto(&self.live_flow_params(&layer)));
        self.commit(self.policy_op(&layer, next, None))
    }

    /// The rate this clip is *interpreted* at for flow — the
    /// Flow group's Input rate, as a keyframeable scalar.
    ///
    /// `0` reads as **Auto**: adjacent source frames, the clip's own rate. Any
    /// positive rate below native conforms the clip, so flow brackets the
    /// source frames spaced `1/rate` apart and interpolates between *those*.
    ///
    /// Two quite different footage problems want this, from opposite ends.
    /// High-speed capture — a 600 fps phone clip — has neighbours under two
    /// thousandths of a second apart, so there is almost no motion to
    /// interpolate and slow-motion looks frozen. **Animation drawn on 2s or 3s**
    /// has the mirror problem: the same frame is held two or three times, so
    /// half the pairs flow between a frame and its own duplicate (no motion at
    /// all) and the rest carry double, which reads as judder rather than smooth
    /// slow motion. Conforming to the rate the animation was *drawn* at — 12 fps
    /// for 2s of 24, 8 fps for 3s — makes every bracket span real motion.
    ///
    /// Keyframeable because a scene's cadence is not always constant: anime
    /// commonly switches between 2s and 3s within a cut, and a ramp lets the
    /// conform follow it.
    #[frb(sync)]
    pub fn get_flow_input_rate(&self) -> Result<crate::api::effect::BridgeScalar, BridgeError> {
        let layer = self.item()?;
        let p = self.live_flow_params(&layer).input_fps;
        Ok(crate::api::effect::BridgeScalar::read_at(
            &p,
            layer.start_offset.0,
        ))
    }

    /// Write the Flow input rate. One undo step. Turns flow on if it was off,
    /// for the same reason [`Self::set_flow_params`] does.
    #[frb(sync)]
    pub fn set_flow_input_rate(
        &self,
        value: crate::api::effect::BridgeScalar,
    ) -> Result<(), BridgeError> {
        let layer = self.item()?;
        let mut params = self.live_flow_params(&layer);
        params.input_fps = value.written_on(&params.input_fps, layer.start_offset.0)?;
        self.commit(self.policy_op(&layer, Interpolation::Flow(params), None))
    }

    /// Whether flow is live on this layer — the switch-cluster toggle.
    #[frb(sync)]
    pub fn get_flow_enabled(&self) -> Result<bool, BridgeError> {
        Ok(matches!(policy(&self.item()?), Interpolation::Flow(_)))
    }

    /// Turn flow on or off. Off returns the layer to Nearest — the
    /// policy it had before flow is not recorded, and Nearest is the crisp
    /// default docs/04 §10 names.
    ///
    /// **Turning it off parks the Flow group, it does not discard it.** The
    /// parameters live inside the `Flow` variant of the policy, so while the
    /// policy is Nearest they wait in `Layer::parked_flow` and come back out
    /// when flow does: comparing a flow shot against the plain one is an
    /// ordinary thing to do and does not cost the tuning that got you there.
    /// Parked on the document, not in the view — it serialises and undoes with
    /// everything else, and both fields move in one op, so a single undo puts
    /// the policy and its tuning back together.
    #[frb(sync)]
    pub fn set_flow_enabled(&self, on: bool) -> Result<(), BridgeError> {
        if on == self.get_flow_enabled()? {
            return Ok(());
        }
        self.set_interpolation(if on {
            BridgeRetimeInterp::Flow
        } else {
            BridgeRetimeInterp::Nearest
        })
    }
}

/// What the Flow group's engine row has to say about the model engine
/// (docs/impl/addons.md §6.3).
#[frb(non_opaque)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeFlowEngineState {
    /// The chosen engine is the one painting. Nothing to say.
    Ready,
    /// No model runtime is installed, so no pack can run.
    RuntimeMissing,
    /// The runtime is installed and no synthesis pack is.
    PackMissing,
    /// The pack is installed and would not open or would not run. The row
    /// says so; the library's own sentence stays on this side.
    Failed,
    /// The layer's source is scene-linear float, which the model was not
    /// trained on, so the built-in engine painted the frame.
    FloatSource,
}

impl LayerReference {
    /// Whether the model engine is painting this layer, and what stands in its
    /// way when it is not.
    ///
    /// Asked of the layer rather than of the machine, because one of the
    /// answers is about the layer's own footage: a scene-linear source is
    /// something the model was never trained on, and the layer beside it on
    /// ordinary rushes is painted by the model all the same. A machine-wide
    /// answer would put one layer's sentence on another layer's row.
    ///
    /// Read on the row rather than polled: the answer changes when the user
    /// installs an addon or draws a frame, not while they scrub. The installed
    /// packs are a snapshot the store keeps in memory, taken again only when
    /// the addons folder changes, and the refusal is whatever the last frame
    /// that asked for a model recorded.
    ///
    /// Preview substitutes the built-in engine and the row says so; an export
    /// whose document names a model this machine cannot run refuses to start,
    /// and one whose model gives up part way abandons the file
    /// (docs/08 §3.1: an export never silently downgrades).
    #[frb(sync)]
    #[must_use]
    pub fn flow_engine_state(&self) -> BridgeFlowEngineState {
        if matches!(
            lumit_ml::runtime::status(),
            lumit_ml::runtime::RuntimeStatus::Missing
        ) {
            return BridgeFlowEngineState::RuntimeMissing;
        }
        if lumit_ml::synthesis::installed_identity().is_none() {
            return BridgeFlowEngineState::PackMissing;
        }
        match lumit_render::decode::synthesis_refusal(self.layer_id) {
            None => BridgeFlowEngineState::Ready,
            Some(lumit_render::decode::SynthesisRefusal::RuntimeMissing) => {
                BridgeFlowEngineState::RuntimeMissing
            }
            Some(lumit_render::decode::SynthesisRefusal::PackMissing) => {
                BridgeFlowEngineState::PackMissing
            }
            Some(lumit_render::decode::SynthesisRefusal::FloatSource) => {
                BridgeFlowEngineState::FloatSource
            }
            Some(lumit_render::decode::SynthesisRefusal::Failed(_)) => {
                BridgeFlowEngineState::Failed
            }
        }
    }
}

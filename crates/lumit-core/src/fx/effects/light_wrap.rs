//! Light wrap (docs/08 §3.28): the oldest trick in compositing.
//!
//! **In plain terms.** A keyed subject reads as pasted on because in a real
//! camera the light behind it spills round its edges.
//!
//! The background is a whole picture, not a number, so it arrives beside the
//! resolved op as this effect's aux slot: the render enumerates every
//! layer-input-taking effect in stack order and `run_ops` counts along the same
//! list, which is why Light wrap and Depth of field share one counter. An unset,
//! missing or cyclic Background leaves the slot empty and the effect is the
//! labelled no-op every layer-input effect follows.
//!
//! There is no CPU reference through the single-buffer dispatcher: the second
//! picture never reaches it, so `apply_cpu` keeps its identity default, exactly
//! as the old `Resolved::LightWrap` arm of `cpu::apply` was a passthrough. The
//! §1.6 oracle is [`crate::fx::cpu::light_wrap`], exercised directly from the
//! lumit-gpu test, which can upload a background.

use crate::fx::{registry::EffectDef, registry::EffectMetadata, schema::EffectSchema};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "light_wrap",
    label = "Light wrap",
    version = 1,
    category = Stylise,
    cost = Moderate,
    roi = PaddedPx(600.0),
    // The band is read off the foreground's own alpha, which only means
    // anything premultiplied.
    premultiplied = true,
)]
pub struct LightWrap {
    /// The plate whose light spills round the foreground's edge. Unset until the
    /// owner picks one — a labelled no-op. No `self_default`: a layer is
    /// never its own background, so starting pointed at itself would be a wrap of
    /// nothing.
    /// Decided by the render, so always `false` here: the picture arrives at the
    /// GPU pass as its aux slot.
    #[layer(self_default = false)]
    pub background: bool,

    /// px@comp, and the same distance twice: how far the wrap reaches
    /// inside the edge, and the radius the background is softened by.
    #[slider(min = 0.0, max = 200.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub width: f32,

    /// Gain on the spill before it is screened on. Open above for a
    /// deliberately hot wrap.
    #[slider(min = 0.0, max = 3.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub intensity: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

impl LightWrap {
    /// The width, gain and mix the kernel blends by, floored and clamped exactly
    /// as the old resolve arm did. The width arrives already scaled by the §2.3
    /// preview factor, so a half-resolution preview wraps by the same *visible*
    /// width the export will. Both render paths read this one method, so the CPU
    /// reference and the WGSL kernel cannot drift apart.
    pub fn packed(self) -> (f32, f32, f32) {
        (
            self.width.max(0.0),
            self.intensity.max(0.0),
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }
}

pub struct LightWrapDef;

impl EffectDef for LightWrapDef {
    fn schema(&self) -> &'static EffectSchema {
        &<LightWrap as EffectMetadata>::SCHEMA
    }
}

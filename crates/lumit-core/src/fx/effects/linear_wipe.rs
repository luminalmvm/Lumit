//! Linear wipe (docs/08 §3.46): a straight edge swept across the frame — AE's
//! Linear Wipe.
//!
//! **In plain terms.** A line is drawn across the picture and everything behind
//! it is taken away. Completion says how far the line has travelled, Wipe angle
//! which way it runs, and Feather how soft its edge is. Keyframe Completion from
//! 0 to 100 and you have a cut made out of a move.
//!
//! There is no centre, as in AE. The edge always sweeps the whole layer, so
//! where it pivots changes nothing.

use crate::fx::{
    cpu, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "linear_wipe",
    label = "Linear wipe",
    version = 2,
    category = Transition,
    cost = Trivial,
    roi = Exact,
    // The picture is scaled by a coverage, which is the premultiplied form of
    // "less of this pixel" — all four channels, no round trip (§3.34's
    // reasoning).
    premultiplied = true,
    // The matte scales the amount, inside the kernel (the owner's rule for
    // mattes); the generic strength dissolve does not also run.
    matte = (
        "matte",
        "scales Completion per pixel: the wipe is further along where the \
         matte is bright, so a grey ramp is a gradient wipe and a black \
         matte holds the frame back",
    ),
)]
pub struct LinearWipe {
    /// How far the edge has travelled, per cent. **50 by default, where AE's is
    /// 0**, for docs/08 §3.39's reason: an effect whose default state has
    /// removed nothing is an effect that has not been applied (§1.2).
    /// Closed 0..100: a wipe cannot be less than begun or more than
    /// complete, so the range is the parameter, and typing past either end
    /// would offer a picture that does not exist.
    #[bounded(min = 0.0, max = 100.0, default = 50.0, unit = Percent)]
    pub completion: f32,

    /// Which way the edge runs, degrees, **measured from straight up and
    /// turning clockwise** (AE's convention, and §3.43's). At 90° the edge is
    /// vertical and the left of the frame goes first; at 0° the top goes first.
    #[dial(label = "Wipe angle", default = 90.0, step = 15.0)]
    pub angle: f32,

    /// How soft the edge is, px@comp. Keeps AE's 0: Completion above already
    /// makes the effect visible, and a second divergence would be taste imposed
    /// on a control that has a right answer of its own.
    #[slider(min = 0.0, max = 500.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub feather: f32,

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

impl LinearWipe {
    /// The bundle both kernels consume (docs/impl/effect-registry.md §2.4). The
    /// one trigonometric pair is taken here, host-side, for §1.6's reason;
    /// `(sin θ, −cos θ)` is "from straight up, clockwise" on a raster whose y
    /// grows downward. The frame's extent along that direction is *not* here —
    /// it is a function of the raster, which the kernel knows and the host does
    /// not (§3.39's precedent).
    #[must_use]
    pub fn packed(self) -> cpu::LinearWipeParams {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        cpu::LinearWipeParams {
            normal: [sin, -cos],
            region: [0.0; 4],
            completion: (self.completion / 100.0).clamp(0.0, 1.0),
            // Floored so the hard-edged case is a step rather than a divide by
            // zero (docs/14 §4); neither path divides per pixel.
            band: self.feather.max(0.0).max(1e-3),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }

    #[must_use]
    pub fn packed_in(p: Params<'_>) -> cpu::LinearWipeParams {
        cpu::LinearWipeParams {
            region: crate::fx::schema::frame_rect(p).unwrap_or_default(),
            ..Self::read(p).packed()
        }
    }
}

pub struct LinearWipeDef;

impl EffectDef for LinearWipeDef {
    fn schema(&self) -> &'static EffectSchema {
        &<LinearWipe as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        cpu::linear_wipe(rgba, w, h, &LinearWipe::packed_in(p));
    }
}

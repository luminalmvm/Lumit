//! Mosaic (docs/08 §3.65): the frame in flat blocks — AE's Mosaic.
//!
//! **In plain terms.** The frame is cut into a grid of rectangles and each one
//! is painted a single colour, which is how a face gets anonymised, how a
//! transition pixelates out, and how anything gets a retro-console look.
//!
//! **Every block boundary is worked out in whole
//! numbers**, not by dividing a coordinate by a block width — a division that
//! comes out exact lands a pixel in different blocks on the CPU and the GPU,
//! which is the rule about a threshold arriving on a *coordinate* (§3.65).
//! The averaged mode is a true mean of every pixel in the block.

use crate::fx::{
    cpu, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "mosaic",
    label = "Mosaic",
    version = 1,
    category = Stylise,
    cost = Cheap,
    roi = FullFrame,
    // Averaging premultiplied colour is what compositing means, and the alpha is
    // blocked with it so a cut-out gets blocky edges rather than smooth ones
    // round a blocky middle.
    premultiplied = true,
)]
pub struct Mosaic {
    /// How many blocks span the frame's width. The default pair is near-square
    /// on a 16:9 frame; AE's is 10 by 10, which is not.
    #[counter(
        label = "Horizontal blocks",
        min = 1,
        max = 200,
        default = 24,
        hard_min = 1,
        hard_max = 2000,
        unit = Raw
    )]
    pub horizontal_blocks: i32,

    #[counter(
        label = "Vertical blocks",
        min = 1,
        max = 200,
        default = 14,
        hard_min = 1,
        hard_max = 2000,
        unit = Raw
    )]
    pub vertical_blocks: i32,

    /// On, the block takes the single colour of its centre pixel — crisper on
    /// graphic material, noisier on film. **Off by default, as AE's is**,
    /// because the mean is the picture people expect from a mosaic.
    #[toggle(label = "Sharp colours", default = false)]
    pub sharp_colours: bool,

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

impl Mosaic {
    #[must_use]
    pub fn packed(self) -> cpu::MosaicParams {
        cpu::MosaicParams {
            blocks: [
                self.horizontal_blocks.clamp(1, 2000),
                self.vertical_blocks.clamp(1, 2000),
            ],
            sharp: self.sharp_colours,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            frame: None,
        }
    }

    #[must_use]
    pub fn packed_in(p: Params<'_>) -> cpu::MosaicParams {
        let mut packed = Self::read(p).packed();
        packed.frame = crate::fx::schema::frame_rect(p).map(|r| r.map(|v| v.round() as i32));
        if let Some([_, _, across, down]) = packed.frame {
            let [n, m] = packed.blocks;
            packed.blocks = [n.min(across.max(1)), m.min(down.max(1))];
        }
        packed
    }
}

pub struct MosaicDef;

impl EffectDef for MosaicDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Mosaic as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        cpu::mosaic(rgba, w, h, &Mosaic::packed_in(p));
    }
}

use crate::fx::{
    cpu, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "contrast",
    label = "Contrast",
    version = 1,
    category = Colour,
    cost = Cheap,
    roi = Exact,
    // §2.2: an affine grade shifts matte edges.
    premultiplied = false,
)]
pub struct Contrast {
    /// Per cent about mid-grey: 0 = flat grey, 100 = neutral, 200 = doubled.
    /// Hard min 0 (no inversion); unbounded above. The response between those
    /// points is quadratic in the distance from 100, so the first few
    /// per cent are a nudge rather than a jump.
    #[slider(min = 0.0, max = 200.0, default = 100.0, hard_min = 0.0, unit = Percent)]
    pub contrast: f32,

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

impl Contrast {
    /// The factor the kernel multiplies by, and the mix, read by both render
    /// paths. The response is **quadratic** in the distance from neutral, and
    /// 100 % is the bit-exact identity both paths short-circuit on.
    pub fn packed(self) -> (f32, f32) {
        let t = self.contrast / 100.0 - 1.0;
        (
            (1.0 + t * t.abs()).max(0.0),
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }
}

pub struct ContrastDef;

impl EffectDef for ContrastDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Contrast as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], _w: u32, _h: u32, p: Params<'_>) {
        let (k, mix) = Contrast::read(p).packed();
        cpu::contrast(rgba, k, mix);
    }

    fn stays_on_art(&self) -> bool {
        true
    }
}

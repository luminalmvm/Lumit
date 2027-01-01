//! Channel blur (docs/08 §3.45): the separable gaussian of §3.8, four times
//! over, with a radius each for red, green, blue and alpha — AE's Channel Blur.

use crate::fx::{
    cpu, params::Params, registry::EffectDef, registry::EffectMetadata, schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "channel_blur",
    label = "Channel blur",
    version = 1,
    category = BlurSharpen,
    cost = Moderate,
    roi = PaddedPx(3000.0),
    premultiplied = true,
    matte = (
        "matte",
        "scales all four blur radii per pixel: white blurs each channel at \
         its full radius, grey narrower, black not at all",
    ),
)]
pub struct ChannelBlur {
    #[slider(
        label = "Red blur",
        min = 0.0,
        max = 500.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 2000.0,
        unit = Px
    )]
    pub red: f32,

    #[slider(
        label = "Green blur",
        min = 0.0,
        max = 500.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 2000.0,
        unit = Px
    )]
    pub green: f32,

    /// **The one channel with a non-zero default**, per docs/08 §1.2: a real
    /// sensor resolves blue worst, so softening blue alone is both this
    /// effect's commonest single use and instantly legible as "this did
    /// something" — and it is the cheapest honest default, since the other
    /// three channels are then untouched.
    #[slider(
        label = "Blue blur",
        min = 0.0,
        max = 500.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 2000.0,
        unit = Px
    )]
    pub blue: f32,

    #[slider(
        label = "Alpha blur",
        min = 0.0,
        max = 500.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 2000.0,
        unit = Px
    )]
    pub alpha: f32,

    /// On holds the border pixel outward, so a bright edge does not darken as
    /// the gather runs off the frame; off lets the frame edge fall away into
    /// transparency and the blur spread past it. AE's control is a switch and
    /// so is this one — not the three-way Edges enum, which Radial blur uses
    /// because it genuinely has three cases (docs/08 §3.45, §3.22's precedent).
    #[toggle(label = "Repeat edge pixels", default = true)]
    pub repeat_edge_pixels: bool,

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

impl ChannelBlur {
    /// The four radii in raster pixels, the edge policy and the mix.
    #[must_use]
    pub fn packed(self) -> ([f32; 4], u32, f32) {
        (
            [
                self.red.max(0.0),
                self.green.max(0.0),
                self.blue.max(0.0),
                self.alpha.max(0.0),
            ],
            // The shared edge codes (docs/08 §3.8): 1 Repeat, 0 Transparent.
            u32::from(self.repeat_edge_pixels),
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }
}

pub struct ChannelBlurDef;

impl EffectDef for ChannelBlurDef {
    fn schema(&self) -> &'static EffectSchema {
        &<ChannelBlur as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let (radii, edge, mix) = ChannelBlur::read(p).packed();
        cpu::channel_blur(rgba, w, h, radii, edge, mix);
    }

    fn spills(&self) -> bool {
        true
    }

    fn spread_px(&self, p: Params<'_>) -> [f32; 2] {
        let (radii, edge, mix) = ChannelBlur::read(p).packed();
        let reach = if edge == 0 && mix > 0.0 {
            cpu::blur_reach(radii.into_iter().fold(0.0, f32::max)) as f32
        } else {
            0.0
        };
        [reach, reach]
    }
}

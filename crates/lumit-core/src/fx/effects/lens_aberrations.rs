use crate::fx::{
    optics::seidel::{self, Seidel},
    params::Params,
    registry::EffectDef,
    registry::EffectMetadata,
    schema::EffectSchema,
};
use lumit_fx_macros::Effect;

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "lens_aberrations",
    label = "Lens aberrations",
    version = 1,
    category = BlurSharpen,
    cost = Moderate,
    roi = FullFrame,
)]
pub struct LensAberrations {
    #[slider(min = 0.0, max = 1.0, default = 0.2, hard_min = 0.0, hard_max = 4.0, unit = Raw)]
    pub spherical: f32,

    #[slider(
        label = "Spherical split",
        min = -1.0,
        max = 1.0,
        default = 0.0,
        hard_min = -1.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub spherical_split: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.5, hard_min = 0.0, hard_max = 4.0, unit = Raw)]
    pub coma: f32,

    #[choice(label = "Coma direction", options = ["Outward", "Inward"], default = 0)]
    pub coma_direction: u32,

    #[slider(min = 0.0, max = 1.0, default = 0.3, hard_min = 0.0, hard_max = 4.0, unit = Raw)]
    pub astigmatism: f32,

    #[choice(label = "Astigmatism axis", options = ["Radial", "Tangential"], default = 0)]
    pub astigmatism_axis: u32,

    #[slider(
        label = "Field curvature",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub field_curvature: f32,

    #[slider(min = 0.0, max = 16.0, default = 6.0, hard_min = 0.0, hard_max = 32.0, unit = Px)]
    pub size: f32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    #[slider(
        label = "F-stop",
        min = 0.95,
        max = 22.0,
        default = 2.8,
        hard_min = 0.5,
        hard_max = 64.0,
        unit = Raw
    )]
    pub fstop: f32,

    #[slider(min = 1.0, max = 2.0, default = 1.0, hard_min = 0.25, hard_max = 4.0, unit = Raw)]
    pub squeeze: f32,

    #[slider(min = 16.0, max = 48.0, default = 24.0, hard_min = 1.0, hard_max = 48.0, unit = Raw)]
    pub samples: f32,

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

impl LensAberrations {
    pub fn packed(self) -> Seidel {
        let [by_n3, by_n2, by_n] = seidel::fstop_scales(self.fstop);
        let size = self.size.max(0.0);
        let dir = if self.coma_direction == 1 { 1.0 } else { -1.0 };
        let astig = self.astigmatism.max(0.0) * size * by_n;
        let (astig_x, astig_y) = if self.astigmatism_axis == 1 {
            (astig, 0.0)
        } else {
            (0.0, astig)
        };
        let (pupil, count) = seidel::pupil(self.samples.round().max(1.0) as u32);
        Seidel {
            spherical: self.spherical.max(0.0) * size * by_n3,
            split: self.spherical_split.clamp(-1.0, 1.0),
            coma: dir * self.coma.max(0.0) * size * by_n2 / 3.0,
            astig_x,
            astig_y,
            field: self.field_curvature.max(0.0) * size * by_n,
            squeeze: self.squeeze.clamp(0.25, 4.0),
            pupil,
            count,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

pub struct LensAberrationsDef;

impl EffectDef for LensAberrationsDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[
            ("fstop", R::FStop),
            ("spherical", R::Spherical),
            ("coma", R::Coma),
            ("astigmatism", R::Astigmatism),
            ("field_curvature", R::FieldCurvature),
            ("squeeze", R::Stretch),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<LensAberrations as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        seidel::apply_cpu(rgba, w, h, &LensAberrations::read(p).packed());
    }
}

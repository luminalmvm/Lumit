use crate::fx::{
    cpu, optics::vignette, params::Params, registry::EffectDef, registry::EffectMetadata,
    schema::EffectSchema, schema::ParamGroup,
};
use lumit_fx_macros::Effect;

/// Vignette's controls.
///
/// Every distance here is read against the Roundness-blended metric
/// [`cpu::vignette`] derives from the raster's own `w`/`h`, so **nothing is
/// spatial**: the metric is already resolution-relative by construction, and a
/// value in it does not move when the raster does. That is why the effect
/// declares no `PctDiag`/`Px` parameter and why the old `rescale_px` listed it
/// among the arms that did nothing.
#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "vignette",
    label = "Vignette",
    version = 1,
    category = Colour,
    groups = VIGNETTE_GROUPS,
    cost = Cheap,
    roi = Exact,
)]
pub struct Vignette {
    #[choice(label = "Model", options = ["Classic", "Lens"], default = 0)]
    pub model: u32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    /// 0..1: the darkening strength; 0 is the neutral point (bit-exact
    /// passthrough, pinned by test).
    #[slider(min = 0.0, max = 1.0, default = 0.5, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub amount: f32,

    /// 0..1: how far from centre the clear area reaches, in the
    /// Roundness-blended distance metric below (1.0 = that metric's own
    /// reference edge).
    #[slider(min = 0.0, max = 1.0, default = 0.75, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub radius: f32,

    /// Feather width beyond Radius, in the same normalised metric. The metric is
    /// not capped at 1 (a distance reaches ~√2 at a corner under circular
    /// roundness), so Softness may exceed 1 for a wider feather: the
    /// hard ceiling is open, the slider reaches 2.
    #[slider(min = 0.0, max = 2.0, default = 0.5, hard_min = 0.0, unit = Raw)]
    pub softness: f32,

    /// 1 = circular (both axes read equal pixel distances as equal); 0 = follows
    /// the frame's own aspect ratio (an ellipse exactly reaching every edge at
    /// Radius 1).
    #[slider(min = 0.0, max = 1.0, default = 1.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub roundness: f32,

    /// Gamma on the black↔clear falloff (T16): 1 = the plain smoothstep, > 1
    /// rolls the dark in later then faster, < 1 earlier and gentler — a
    /// curve/levels on the darkening amount.
    #[slider(min = 0.2, max = 4.0, default = 1.0, hard_min = 0.05, unit = Raw)]
    pub ramp: f32,

    #[choice(options = ["Smooth", "Power"], default = 0)]
    pub curve: u32,

    #[slider(min = 0.0, max = 1.0, default = 1.0, hard_min = 0.0, hard_max = 2.0, unit = Raw)]
    pub natural: f32,

    #[slider(min = 0.0, max = 2.0, default = 0.36, hard_min = 0.0, hard_max = 10.0, unit = Raw)]
    pub falloff: f32,

    #[slider(min = 0.5, max = 2.0, default = 1.0, hard_min = 0.1, hard_max = 4.0, unit = Raw)]
    pub aspect: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub clip: f32,

    #[slider(
        label = "Clip radius",
        min = 0.0,
        max = 2.0,
        default = 0.9,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub clip_radius: f32,

    #[slider(
        label = "Clip centre",
        min = 0.0,
        max = 2.0,
        default = 0.7,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub clip_centre: f32,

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

impl Vignette {
    /// Amount, radius, softness, roundness, ramp and mix, clamped exactly as the
    /// old resolve arm clamped them (docs/impl/effect-registry.md §2.4): the
    /// three 0..1 dials cap at both ends, Softness floors at 0 and is open above,
    /// and Ramp floors at 0.05 so the falloff's exponent stays finite.
    /// Both render paths read this one method, so the CPU reference and the WGSL
    /// kernel cannot drift apart.
    pub fn packed(self) -> (f32, f32, f32, f32, f32, f32) {
        (
            self.amount.clamp(0.0, 1.0),
            self.radius.clamp(0.0, 1.0),
            self.softness.max(0.0),
            self.roundness.clamp(0.0, 1.0),
            self.ramp.max(0.05),
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }

    pub fn lens(self) -> Option<vignette::Lens> {
        (self.model == 1).then(|| vignette::Lens {
            natural: self.natural.clamp(0.0, 2.0),
            falloff: self.falloff.max(0.0),
            aspect: self.aspect.max(0.1),
            clip: vignette::clip_at_fstop(self.clip.clamp(0.0, 1.0), self.fstop.max(0.5)),
            reach: self.clip_radius.max(0.0),
            plateau: self.clip_centre.max(0.0),
        })
    }
}

pub const VIGNETTE_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "",
        params: &["amount", "radius", "softness", "roundness", "ramp", "curve"],
        collapsed: false,
        visible_when: Some(("model", &[0])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &[
            "natural",
            "falloff",
            "aspect",
            "clip",
            "clip_radius",
            "clip_centre",
            "fstop",
        ],
        collapsed: false,
        visible_when: Some(("model", &[1])),
        visible_when_lens_elements: None,
    },
];

#[must_use]
pub fn frame_in(p: Params<'_>, w: u32, h: u32) -> [f32; 4] {
    crate::fx::schema::frame_rect(p).unwrap_or([0.0, 0.0, w as f32, h as f32])
}

pub struct VignetteDef;

impl EffectDef for VignetteDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        use crate::fx::optics::state::LensRole as R;
        &[
            ("fstop", R::FStop),
            ("model", R::When(1.0)),
            ("natural", R::Natural),
            ("falloff", R::Falloff),
            ("aspect", R::Aspect),
            ("clip", R::Clip),
        ]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<Vignette as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let v = Vignette::read(p);
        let (amount, radius, softness, roundness, ramp, mix) = v.packed();
        match v.lens() {
            Some(lens) => vignette::apply_cpu_in(rgba, w, frame_in(p, w, h), &lens, mix),
            None => cpu::vignette_in(
                rgba,
                w,
                h,
                frame_in(p, w, h),
                amount,
                radius,
                softness,
                roundness,
                ramp,
                v.curve == 1,
                mix,
            ),
        }
    }

    // A vignette is nothing but where a pixel is, so a LUT keeps none of it.
    fn apply_cpu_pointwise(&self, _rgba: &mut [f32], _w: u32, _h: u32, _p: Params<'_>) {}
}

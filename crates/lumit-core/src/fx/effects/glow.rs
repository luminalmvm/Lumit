//! Glow (docs/08 §3.3): exposure-aware bloom in scene-linear light. A
//! bright-pass with a soft knee, a halo made from the leftover light (a
//! gaussian, or round exponentials once Falloff is up), and an additive
//! recombine.

use crate::fx::presets::{EffectPreset, PresetValue};
use crate::fx::{
    cpu, maths::normalise_tint_columns, params::Params, registry::EffectDef,
    registry::EffectMetadata, schema::EffectSchema, schema::EnabledCond, schema::EnabledWhen,
    schema::ParamGroup,
};
use crate::model::{EffectInstance, EffectParam, EffectValue};
use lumit_fx_macros::Effect;

/// The halo's fringe, folded into one twirl (P4). Six rows for a control that
/// is off on a fresh instance would otherwise push Intensity and Tint off the
/// bottom of the panel, and the fringe is the same set of controls the
/// Chromatic aberration effect carries, so it reads as that effect tucked
/// inside this one.
pub const GLOW_GROUPS: &[ParamGroup] = &[ParamGroup {
    label: "Chromatic aberration",
    params: &[
        "chromatic",
        "chromatic_angle",
        "chromatic_wavelength",
        "chromatic_samples",
        "chromatic_colour_1",
        "chromatic_colour_2",
        "chromatic_colour_3",
    ],
    collapsed: true,
    visible_when: None,
    visible_when_lens_elements: None,
}];

pub const GLOW_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen::switched("chromatic_samples", "chromatic_wavelength"),
    EnabledWhen {
        param: "edge_width",
        on: "glow_from",
        cond: EnabledCond::ChoiceIs(1),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "glow",
    label = "Glow",
    version = 1,
    enabled_when = GLOW_ENABLED_WHEN,
    category = Stylise,
    cost = Moderate,
    groups = GLOW_GROUPS,
    // Radius is raw px@comp, unbounded above, so a tight %-diag padding
    // cannot be declared statically across every comp resolution — full-frame is
    // the safe static bound (mirroring Chromatic aberration's own px@comp
    // parameter).
    roi = FullFrame,
    // The glow claims the injected Matte row inside its own maths — the matte
    // gates the bright pass, so it decides which pixels are *allowed to glow*,
    // not how much of a finished glow survives. The generic strength dissolve
    // does not also run.
    matte = (
        "matte",
        "gates which pixels may seed the halo, before the bright pass: light \
         only escapes from where the matte is bright, but it still spills \
         outward across dark matte — which fading the finished glow cannot do",
    ),
)]
pub struct Glow {
    #[choice(label = "Glow from", options = ["Bright areas", "Edges"], default = 0)]
    pub glow_from: u32,

    #[slider(min = 0.0, max = 20.0, default = 2.0, hard_min = 0.0, hard_max = 100.0, unit = Px)]
    pub edge_width: f32,

    /// Linear-light value above which pixels bloom. The one-sided hard range
    /// made concrete: clamped at zero below, unbounded above — HDR values
    /// beyond the slider are legal and glow harder (§2.1). Default 0.8 so
    /// highlights just shy of white already bloom on a fresh instance.
    #[slider(min = 0.0, max = 4.0, default = 0.8, hard_min = 0.0, unit = Raw)]
    pub threshold: f32,

    #[choice(
        label = "Threshold on",
        options = ["Brightest channel", "Each channel"],
        default = 0
    )]
    pub threshold_on: u32,

    /// How gradually a pixel starts to bloom (§3.3 step 1): a share of the
    /// Threshold below it, or with Each channel a width ±knee around it. The id
    /// stays `knee` — a stable identifier, addressed by expressions and saved
    /// projects — while the panel reads "Softness".
    #[slider(
        label = "Softness",
        min = 0.0,
        max = 1.0,
        default = 0.25,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub knee: f32,

    /// px@comp (§2.3): the halo gaussian's half-width in real pixels,
    /// clamped at zero below and unbounded above, so a wide bloom is a matter of
    /// typing a larger number rather than hitting a cap. Declared `Px`, so the
    /// resolve step scales it by the preview factor and the generic rescale moves
    /// it again — what the old arm and `rescale_px` did between them.
    #[slider(
        min = 0.0,
        max = 200.0,
        default = 24.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub radius: f32,

    /// The shape of the halo's light. **Zero is the gaussian, while Core is 0.**
    /// Above zero the halo is built from round exponentials instead, which
    /// fall away from a bright core and never stop at a hard edge, and higher
    /// sends more of the light further out (see `cpu::glow::glow_octaves`). Open
    /// above the slider, though past 8 it changes little.
    #[slider(min = 0.0, max = 8.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub falloff: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.5, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub core: f32,

    /// Per cent of Radius: how far the finished halo's channels are pulled apart
    /// radially before it is added back, so a wide bloom breaks into colour
    /// toward the corners. The picture under it is untouched. 0 reads no taps.
    /// Labelled Amount because the twirl it sits in is the one that says
    /// chromatic aberration.
    #[slider(
        label = "Amount",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub chromatic: f32,

    /// Degrees: the direction the fringe is displaced in, the first colour one
    /// way and the third the other. The offset is the same everywhere in the
    /// frame, so the colour lands on the bloom's own edges rather than growing
    /// with distance from the middle of the picture.
    #[slider(
        label = "Angle",
        min = -180.0,
        max = 180.0,
        default = 0.0,
        hard_min = -3600.0,
        hard_max = 3600.0,
        unit = Degrees
    )]
    pub chromatic_angle: f32,

    /// The fringe's quality tier, the same fork Chromatic aberration and RGB
    /// split carry: off (and absent on older projects) is the three tinted
    /// radial taps, on is `chromatic_samples` spectral taps for a smooth rainbow
    /// rather than three coloured ghosts.
    #[toggle(label = "Wavelength", default = false)]
    pub chromatic_wavelength: bool,

    /// Wavelength's tap count, rounded and clamped to 3..=64. Ignored while
    /// Wavelength is off.
    #[slider(
        label = "Samples",
        min = 3.0,
        max = 64.0,
        default = 16.0,
        hard_min = 3.0,
        hard_max = 64.0,
        unit = Raw
    )]
    pub chromatic_samples: f32,

    /// The three taps' colours, at fractions −1 / 0 / +1 along Angle. Defaults red, green and blue give the classic split, red pushed
    /// along Angle and blue against it. Classic normalises them per channel, so only the
    /// misaligned part takes the colour. Wavelength reads them as authored and
    /// runs the gradient between them.
    #[colour(label = "Colour 1", default = [1.0, 0.0, 0.0, 1.0])]
    pub chromatic_colour_1: [f32; 4],

    #[colour(label = "Colour 2", default = [0.0, 1.0, 0.0, 1.0])]
    pub chromatic_colour_2: [f32; 4],

    #[colour(label = "Colour 3", default = [0.0, 0.0, 1.0, 1.0])]
    pub chromatic_colour_3: [f32; 4],

    /// Gain on the added halo; 0 is the effect's neutral point (bit-exact
    /// passthrough, pinned by test).
    #[slider(min = 0.0, max = 10.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub intensity: f32,

    /// The halo's colour, scene-linear — HDR tints are legal.
    #[colour(default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub tint: [f32; 4],

    /// How much of the top of the glow bends towards white instead of
    /// clipping, so a hot core fades out rather than ending in a hard edge.
    /// 0 is off.
    #[slider(min = 0.0, max = 1.0, default = 0.5, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub rolloff: f32,

    /// On keeps the halo inside the layer's own picture, holding its strength
    /// along the edge. Off lets it spread past the edge, which is what a shape
    /// or a line of text wants: their picture is only as big as the art, and a
    /// glow held inside it never shows.
    #[toggle(label = "Repeat edge pixels", default = true)]
    pub repeat_edge_pixels: bool,

    #[toggle(label = "Halo only", default = false)]
    pub halo_only: bool,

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

impl Glow {
    /// The halo's shape, threshold, knee, intensity, tint and mix, clamped
    /// exactly as the old resolve arm clamped them (docs/impl/effect-registry.md
    /// §2.4). The radius arrives already scaled by the §2.3 preview factor, so
    /// this only floors it, the same `.max(0.0)` the arm applied to the same
    /// product. The fringe is taken as a fraction of that same scaled radius, so
    /// it follows the halo it sits on into a preview. Both render
    /// paths read this one method, so the CPU reference and the WGSL kernel
    /// cannot drift apart.
    pub fn packed(self) -> (cpu::GlowHalo, f32, f32, f32, [f32; 4], f32) {
        let radius_px = self.radius.max(0.0);
        let falloff = self.falloff.max(0.0);
        let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
        let tints = [
            rgb(self.chromatic_colour_1),
            rgb(self.chromatic_colour_2),
            rgb(self.chromatic_colour_3),
        ];
        (
            cpu::GlowHalo {
                radius_px,
                falloff,
                core: self.core.clamp(0.0, 1.0),
                whole_colour: self.threshold_on == 0,
                chromatic_px: radius_px * (self.chromatic / 100.0).clamp(0.0, 1.0),
                // Classic normalises per channel, so only the misaligned
                // fringes take the colours. Wavelength reads them as authored,
                // because the gradient runs between them. The same split
                // Chromatic aberration's own pack makes.
                fringe_tints: if self.chromatic_wavelength {
                    tints
                } else {
                    normalise_tint_columns(tints)
                },
                fringe_angle_deg: self.chromatic_angle,
                fringe_wavelength: self.chromatic_wavelength,
                // Rounded in f64, as every other spectral pack rounds it.
                fringe_samples: f64::from(self.chromatic_samples).round() as i32,
                rolloff: self.rolloff.clamp(0.0, 1.0),
                halo_only: self.halo_only,
                edge: (self.glow_from == 1 && self.edge_width > 0.0)
                    .then(|| cpu::glow::GlowEdge::of(self.edge_width)),
            },
            self.threshold.max(0.0),
            self.knee.clamp(0.0, 1.0),
            self.intensity.max(0.0),
            self.tint,
            (self.mix / 100.0).clamp(0.0, 1.0),
        )
    }

    #[must_use]
    pub fn reach_px(self) -> f32 {
        let (halo, ..) = self.packed();
        let ratio = 1.0 - 1.0 / (1.0 + halo.falloff);
        halo.radius_px * (0.5 * cpu::glow::GLOW_GAUSS_REACH + 18.0 * ratio)
            + halo.chromatic_px
            + halo.edge.map_or(0.0, |e| e.step as f32)
    }
}

pub fn plain_look() -> [(&'static str, EffectValue); 5] {
    let plain = |v| EffectValue::Float(crate::anim::Property::fixed(v));
    [
        ("threshold_on", EffectValue::Choice(1)),
        ("knee", plain(0.5)),
        ("falloff", plain(0.0)),
        ("core", plain(0.0)),
        ("rolloff", plain(0.0)),
    ]
}

pub(crate) fn keep_saved_look(e: &mut EffectInstance) {
    if e.effect.match_name != "glow" || e.param("threshold_on").is_some() {
        return;
    }
    for (id, was) in plain_look() {
        if e.param(id).is_none() {
            e.params.push(EffectParam::new(id, was));
        }
    }
}

pub struct GlowDef;

impl EffectDef for GlowDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Glow as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        use PresetValue::{Choice, Float};
        &[EffectPreset {
            name: "Edge glow",
            values: &[
                ("glow_from", Choice(1)),
                ("threshold", Float(0.6)),
                ("knee", Float(0.8)),
                ("radius", Float(40.0)),
                ("intensity", Float(1.5)),
            ],
            scope: None,
        }]
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let (halo, threshold, knee, intensity, tint, mix) = Glow::read(p).packed();
        // No matte through the single-buffer dispatcher: it carries one
        // picture, and this effect's matte is a second one (the rule the depth
        // pass and the LUT already follow). The §1.6 oracle for the matted path
        // is `cpu::glow_shaped` called directly from the lumit-gpu test, which
        // can upload it.
        cpu::glow_shaped(
            rgba,
            w,
            h,
            &halo,
            threshold,
            knee,
            intensity,
            tint,
            mix,
            &[],
        );
    }

    fn spread_px(&self, p: Params<'_>) -> [f32; 2] {
        let glow = Glow::read(p);
        let (_, _, _, intensity, _, mix) = glow.packed();
        if glow.repeat_edge_pixels || intensity <= 0.0 || mix <= 0.0 {
            return [0.0, 0.0];
        }
        [glow.reach_px(); 2]
    }
}

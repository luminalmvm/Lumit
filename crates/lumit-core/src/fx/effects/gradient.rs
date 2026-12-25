//! Gradient (docs/08 §3.35): a linear, radial or angle ramp of two to five colours, with scatter.
//!
//! **In plain terms.** Two points and two colours. Everything on the line
//! through the first point is the first colour, everything at the second point
//! is the second, and in between the two are mixed by how far along you are —
//! or, in Radial, by how far *out*. Scatter jiggles that distance by a hair per
//! pixel, which is the standard cure for the contour rings a long, shallow ramp
//! shows on an 8-bit display.

use crate::anim::Property;
use crate::fx::{
    cpu, params::ParamId, params::Params, registry::EffectDef, registry::EffectMetadata,
    schema::EffectSchema, schema::ParamGroup,
};
use crate::model::{EffectInstance, EffectValue};
use lumit_fx_macros::Effect;

/// Set on a Gradient, and a Gradient overlay style, whose layer is in a comp
/// that blends in display: its colours mix as display values. Never a panel
/// row: the comp decides it.
pub const DERIVED_DISPLAY: ParamId = ParamId::new("derived.display");

/// Whether a resolved Gradient mixes its colours as display values.
#[must_use]
pub fn in_display(p: Params<'_>) -> bool {
    p.int(DERIVED_DISPLAY, 0) != 0
}

/// Each colour in between shows only once Colours counts it, and the
/// highlight only on a radial ramp.
pub const GRADIENT_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "",
        params: &["highlight", "highlight_angle"],
        collapsed: false,
        visible_when: Some(("shape", &[1])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &["colour_2", "position_2"],
        collapsed: false,
        visible_when: Some(("colours", &[1, 2, 3])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &["colour_3", "position_3"],
        collapsed: false,
        visible_when: Some(("colours", &[2, 3])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &["colour_4", "position_4"],
        collapsed: false,
        visible_when: Some(("colours", &[3])),
        visible_when_lens_elements: None,
    },
];

/// Gradient's controls.
///
/// The two points are px@comp (§2.3), declared `Px` so the resolve step converts
/// them to the raster in play and
/// [`ResolvedStack::rescale_spatial`](crate::fx::params::ResolvedStack::rescale_spatial)
/// moves them **together** if the stack is reused at another size — a
/// ramp that slid when the preview resolution changed would be a ramp nobody
/// could grade against.
#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "gradient",
    label = "Gradient",
    // 2: the colours' alpha comes through (`migrate_v1`).
    version = 2,
    category = Generate,
    cost = Cheap,
    roi = Exact,
    // The ramp replaces the frame outright, so nothing of the input's colour is
    // read and there is nothing to unpremultiply (§2.2).
    premultiplied = true,
    seeded = true,
    groups = GRADIENT_GROUPS,
)]
pub struct Gradient {
    /// Linear projects onto the axis; Radial measures distance from Start, with
    /// End sitting on the outer edge; Angle sweeps round Start, clockwise from
    /// End.
    #[choice(options = ["Linear", "Radial", "Angle"], default = 0)]
    pub shape: u32,

    /// px@comp. The default pair runs top-to-bottom down a 1080p frame.
    #[slider(label = "Start x", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub start_x: f32,

    /// px@comp; see [`start_x`](Self::start_x).
    #[slider(label = "Start y", min = 0.0, max = 2160.0, default = 0.0, unit = Px)]
    pub start_y: f32,

    /// px@comp; see [`start_x`](Self::start_x).
    #[slider(label = "End x", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub end_x: f32,

    /// px@comp; see [`start_x`](Self::start_x).
    #[slider(label = "End y", min = 0.0, max = 2160.0, default = 1080.0, unit = Px)]
    pub end_y: f32,

    /// The colour at Start. Scene-linear and open above 1 (§2.1). Its alpha
    /// comes through, so a ramp can fade to clear.
    #[colour(label = "Start colour", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub start_colour: [f32; 4],

    #[colour(label = "End colour", default = [0.0, 0.0, 0.0, 1.0], max = 4.0)]
    pub end_colour: [f32; 4],

    /// Per cent of the radius: how far a radial ramp's bright centre sits
    /// off Start, for a sphere lit from one side. 0 is centred.
    #[slider(
        label = "Highlight length",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -100.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub highlight: f32,

    /// Which way the highlight sits, degrees clockwise from the line to End.
    #[dial(label = "Highlight angle", default = 0.0, step = 15.0)]
    pub highlight_angle: f32,

    /// How many colours the ramp runs through: Start colour, the colours
    /// in between, End colour.
    #[choice(label = "Colours", options = ["Two", "Three", "Four", "Five"], default = 0)]
    pub colours: u32,

    #[choice(label = "Colour mixing", options = ["Project", "OKLab", "OKLCh", "RGB"], default = 0)]
    pub colour_mixing: u32,

    #[colour(label = "Colour 2", default = [1.0, 0.5, 0.0, 1.0], max = 4.0)]
    pub colour_2: [f32; 4],

    /// Where Colour 2 sits along the ramp, per cent.
    #[slider(
        label = "Colour 2 position",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub position_2: f32,

    #[colour(label = "Colour 3", default = [0.0, 0.5, 1.0, 1.0], max = 4.0)]
    pub colour_3: [f32; 4],

    /// Where Colour 3 sits, per cent.
    #[slider(
        label = "Colour 3 position",
        min = 0.0,
        max = 100.0,
        default = 75.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub position_3: f32,

    #[colour(label = "Colour 4", default = [0.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub colour_4: [f32; 4],

    /// Where Colour 4 sits, per cent.
    #[slider(
        label = "Colour 4 position",
        min = 0.0,
        max = 100.0,
        default = 90.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub position_4: f32,

    /// Where the ramp is painted, as the Siceliot gradients say it. Inside
    /// layer: only where the layer has pixels, at their coverage, so a clear
    /// part stays clear whatever the Blend (the Gradient overlay style's
    /// clipping). Whole frame, the default and the picture this effect always
    /// drew: the ramp fills the layer and makes it opaque.
    #[choice(label = "Paint", options = ["Inside layer", "Whole frame"], default = 1)]
    pub paint: u32,

    /// Per cent: how far a pixel's position along the ramp may be dithered. A
    /// few per cent breaks banding without softening the ramp's ends.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub scatter: f32,

    #[seed]
    pub seed: u32,

    /// The host-uniform Mix every effect ends with (docs/08 §1.5), per cent —
    /// where an imported AE Ramp's "Blend with original" lands.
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

impl Gradient {
    /// The bundle both kernels consume (docs/impl/effect-registry.md §2.4).
    ///
    /// The axis's numbers are worked out once, by
    /// [`GradientParams::aimed`](cpu::gradient::GradientParams::aimed). The two
    /// points arrive already scaled to the raster by the declared `Px` unit.
    /// Both render paths read this one method, so the CPU reference and the
    /// WGSL kernel cannot drift apart.
    #[must_use]
    pub fn packed(self) -> cpu::gradient::GradientParams {
        let axis = [self.end_x - self.start_x, self.end_y - self.start_y];
        cpu::gradient::GradientParams {
            shape: self.shape.min(cpu::gradient::ANGLE),
            c0: self.start_colour,
            c1: self.end_colour,
            scatter: (self.scatter / 100.0).clamp(0.0, 1.0),
            seed: self.seed,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            // Whole frame floods the frame (§2.2's opaque write), the picture
            // this effect always drew; Inside layer clips the ramp to the
            // layer's coverage, as the Gradient overlay style does.
            clip_to_alpha: self.paint == 0,
            mids: self.colours.min(3),
            mid: self.mids(),
            mid_alpha: [self.colour_2[3], self.colour_3[3], self.colour_4[3]],
            focal: cpu::gradient::focal(axis, self.highlight, self.highlight_angle),
            blend: crate::oklab::chosen(self.colour_mixing, crate::oklab::OKLAB),
            ..cpu::gradient::GradientParams::aimed([self.start_x, self.start_y], axis)
        }
    }

    /// The colours between Start colour and End colour, each with its place
    /// along the ramp (0..1) in the last lane. Kept in order: a colour placed
    /// before the one ahead of it sits where that one does.
    fn mids(self) -> [[f32; 4]; 3] {
        let mut at = 0.0f32;
        [
            (self.colour_2, self.position_2),
            (self.colour_3, self.position_3),
            (self.colour_4, self.position_4),
        ]
        .map(|(c, pos)| {
            at = (pos / 100.0).max(at).min(1.0);
            [c[0], c[1], c[2], at]
        })
    }
}

/// A Gradient saved before its colours' alpha came through drew every colour
/// solid, whatever its alpha said. Each colour's alpha is made full, so the
/// picture stays exactly as it was.
pub(crate) fn migrate_v1(e: &mut EffectInstance) {
    if e.effect.match_name != "gradient" || e.effect.version >= 2 {
        return;
    }
    e.effect.version = 2;
    for p in &mut e.params {
        if let EffectValue::Colour(c) = &mut p.value {
            c[3] = Property::fixed(1.0);
        }
    }
}

pub struct GradientDef;

impl EffectDef for GradientDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Gradient as EffectMetadata>::SCHEMA
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        let mut g = Gradient::read(p).packed().in_display(in_display(p));
        g.origin = crate::fx::schema::frame_origin(p);
        cpu::gradient::gradient(rgba, w, h, &g);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain() -> Gradient {
        Gradient {
            colour_mixing: crate::oklab::CHOSEN_RGB,
            ..Gradient::read(Params::EMPTY)
        }
    }

    #[test]
    fn three_colours_pass_through_the_middle_one() {
        let g = Gradient {
            colours: 1,
            start_colour: [1.0; 4],
            colour_2: [1.0, 0.5, 0.0, 1.0],
            end_colour: [1.0; 4],
            ..plain()
        }
        .packed();
        assert_eq!(cpu::gradient::gradient_ramp(&g, 0.5), [1.0, 0.5, 0.0, 1.0]);
        assert_eq!(cpu::gradient::gradient_ramp(&g, 0.0), [1.0; 4]);
        assert_eq!(cpu::gradient::gradient_ramp(&g, 1.0), [1.0; 4]);
        let quarter = cpu::gradient::gradient_ramp(&g, 0.25);
        assert!((quarter[1] - 0.75).abs() < 1e-6);
        let two = Gradient {
            colours: 0,
            ..plain()
        }
        .packed();
        assert_eq!(
            cpu::gradient::gradient_ramp(&two, 0.5),
            [0.5, 0.5, 0.5, 1.0]
        );
    }
}

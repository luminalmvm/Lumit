use crate::fx::presets::{
    EffectPreset, PresetValue::Choice, PresetValue::Colour, PresetValue::Float,
};
use crate::fx::{
    optics::psf, optics::scatter, params::Params, registry::EffectDef, registry::EffectMetadata,
    schema::EffectSchema, schema::EnabledCond, schema::EnabledWhen, schema::ParamGroup,
};
use lumit_fx_macros::Effect;

pub const LENS_SCATTER_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "Light",
        params: &[
            "light_stops",
            "threshold",
            "threshold_on",
            "knee",
            "response",
        ],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Glow",
        params: &[
            "glow",
            "glow_size",
            "glow_falloff",
            "glow_reach",
            "squeeze",
            "glow_core",
            "glow_wing",
            "glow_spread",
        ],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Filter",
        params: &["filter", "filter_size", "filter_falloff", "filter_tint"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Streaks",
        params: &[
            "streak",
            "streak_length",
            "streak_falloff",
            "streak_thickness",
            "streak_count",
            "streak_direction",
            "streak_angle",
            "streak_tint",
            "streak_rainbow",
        ],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Lens map",
        params: &[
            "map",
            "map_layer",
            "map_amount",
            "map_quality",
            "map_core",
            "map_scale",
            "map_rotation",
            "map_squeeze",
        ],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
];

pub const MAP_FROM_LAYER: u32 = psf::BUILTINS + 1;

pub const LENS_SCATTER_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "streak_angle",
        on: "streak_direction",
        cond: EnabledCond::ChoiceIs(0),
    },
    EnabledWhen {
        param: "map_layer",
        on: "map",
        cond: EnabledCond::ChoiceIs(MAP_FROM_LAYER),
    },
    EnabledWhen {
        param: "map_amount",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "map_quality",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "map_core",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "map_scale",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "map_rotation",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "map_squeeze",
        on: "map",
        cond: EnabledCond::ChoiceIsNot(0),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "lens_scatter",
    label = "Lens scatter",
    version = 1,
    category = Stylise,
    cost = Moderate,
    groups = LENS_SCATTER_GROUPS,
    enabled_when = LENS_SCATTER_ENABLED_WHEN,
    roi = FullFrame,
    matte = (
        "matte",
        "gates which pixels may scatter, before the light is measured: light \
         only leaves from where the matte is bright, but it still lands across \
         dark matte"
    ),
)]
pub struct LensScatter {
    #[slider(min = 0.0, max = 2.0, default = 1.0, hard_min = 0.0, hard_max = 10.0, unit = Raw)]
    pub amount: f32,

    #[toggle(label = "Ignore camera lens", default = false)]
    pub ignore_camera: bool,

    #[slider(
        label = "Brightness",
        min = 0.0,
        max = 6.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 16.0,
        unit = Raw
    )]
    pub light_stops: f32,

    #[slider(min = 0.0, max = 4.0, default = 1.0, hard_min = 0.0, unit = Raw)]
    pub threshold: f32,

    #[choice(
        label = "Threshold on",
        options = ["Brightest channel", "Weakest channel"],
        default = 0
    )]
    pub threshold_on: u32,

    #[slider(min = 0.0, max = 2.0, default = 0.5, hard_min = 0.0, unit = Raw)]
    pub knee: f32,

    #[slider(min = 0.25, max = 2.0, default = 1.0, hard_min = 0.0, hard_max = 4.0, unit = Raw)]
    pub response: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.25, hard_min = 0.0, hard_max = 10.0, unit = Raw)]
    pub glow: f32,

    #[slider(
        label = "Size",
        min = 0.0,
        max = 64.0,
        default = 4.0,
        hard_min = 0.0,
        hard_max = 4096.0,
        unit = Px
    )]
    pub glow_size: f32,

    #[slider(
        label = "Falloff",
        min = 0.5,
        max = 6.0,
        default = 2.0,
        hard_min = 0.1,
        hard_max = 16.0,
        unit = Raw
    )]
    pub glow_falloff: f32,

    #[slider(
        label = "Reach",
        min = 1.0,
        max = 100.0,
        default = 25.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub glow_reach: f32,

    #[slider(min = 1.0, max = 2.0, default = 1.0, hard_min = 1.0, hard_max = 4.0, unit = Raw)]
    pub squeeze: f32,

    #[colour(label = "Core", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub glow_core: [f32; 4],

    #[colour(label = "Wing", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub glow_wing: [f32; 4],

    #[slider(
        label = "Spread",
        min = -1.0,
        max = 1.0,
        default = 0.0,
        hard_min = -4.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub glow_spread: f32,

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 1.0, unit = Raw)]
    pub filter: f32,

    #[slider(
        label = "Size",
        min = 0.0,
        max = 64.0,
        default = 8.0,
        hard_min = 0.0,
        hard_max = 4096.0,
        unit = Px
    )]
    pub filter_size: f32,

    #[slider(
        label = "Falloff",
        min = 0.5,
        max = 6.0,
        default = 3.0,
        hard_min = 0.1,
        hard_max = 16.0,
        unit = Raw
    )]
    pub filter_falloff: f32,

    #[colour(label = "Tint", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub filter_tint: [f32; 4],

    #[slider(min = 0.0, max = 1.0, default = 0.0, hard_min = 0.0, hard_max = 10.0, unit = Raw)]
    pub streak: f32,

    #[slider(
        label = "Length",
        min = 1.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub streak_length: f32,

    #[slider(
        label = "Falloff",
        min = 0.5,
        max = 4.0,
        default = 1.0,
        hard_min = 0.5,
        hard_max = 16.0,
        unit = Raw
    )]
    pub streak_falloff: f32,

    #[slider(
        label = "Thickness",
        min = 0.0,
        max = 16.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 64.0,
        unit = Px
    )]
    pub streak_thickness: f32,

    #[counter(
        label = "Count",
        min = 1,
        max = 6,
        default = 2,
        hard_min = 1,
        hard_max = 6,
        unit = Raw
    )]
    pub streak_count: i32,

    #[choice(
        label = "Direction",
        options = ["Fixed", "Radial", "Tangential"],
        default = 0
    )]
    pub streak_direction: u32,

    #[dial(label = "Angle", default = 0.0, step = 15.0)]
    pub streak_angle: f32,

    #[colour(label = "Tint", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub streak_tint: [f32; 4],

    #[slider(
        label = "Rainbow",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub streak_rainbow: f32,

    #[choice(
        label = "Map",
        options = [
            "None",
            "Five blades",
            "Six blades",
            "Nine blades",
            "Sunburst",
            "Smudged",
            "Haze",
            "Diffusion filter",
            "Cross screen",
            "Oval",
            "Oval with streak",
            "From layer"
        ],
        default = 0
    )]
    pub map: u32,

    #[layer(label = "Map layer", self_default = false)]
    pub map_layer: bool,

    #[slider(
        label = "Amount",
        min = 0.0,
        max = 1.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub map_amount: f32,

    #[choice(label = "Quality", options = ["Quarter", "Half", "Full"], default = 0)]
    pub map_quality: u32,

    #[slider(
        label = "Skip core",
        min = 0.0,
        max = 32.0,
        default = 4.0,
        hard_min = 0.0,
        hard_max = 1024.0,
        unit = Px
    )]
    pub map_core: f32,

    #[slider(
        label = "Scale",
        min = 0.1,
        max = 4.0,
        default = 1.0,
        hard_min = 0.01,
        hard_max = 16.0,
        unit = Raw
    )]
    pub map_scale: f32,

    #[dial(label = "Rotation", default = 0.0, step = 15.0)]
    pub map_rotation: f32,

    #[slider(
        label = "Squeeze",
        min = 0.5,
        max = 2.0,
        default = 1.0,
        hard_min = 0.25,
        hard_max = 4.0,
        unit = Raw
    )]
    pub map_squeeze: f32,

    #[toggle(default = false)]
    pub fireflies: bool,

    #[choice(options = ["Result", "Scatter only"], default = 0)]
    pub display: u32,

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

impl LensScatter {
    pub fn packed(self, w: u32, h: u32) -> scatter::Scatter {
        self.packed_across(w, h, w as f32)
    }

    pub fn packed_in(self, p: Params<'_>, w: u32, h: u32) -> scatter::Scatter {
        let [_, _, across, _] = super::vignette::frame_in(p, w, h);
        self.packed_across(w, h, across)
    }

    fn packed_across(self, w: u32, h: u32, across: f32) -> scatter::Scatter {
        let rgb = |c: [f32; 4]| [c[0], c[1], c[2]];
        let amount = self.amount.max(0.0);
        let glow = scatter::Shape {
            core: self.glow_size.max(0.0),
            falloff: self.glow_falloff.max(0.1),
            core_tint: rgb(self.glow_core),
            wing_tint: rgb(self.glow_wing),
            spread: self.glow_spread.clamp(-4.0, 4.0),
        };
        let filter = scatter::Shape {
            core: self.filter_size.max(0.0),
            falloff: self.filter_falloff.max(0.1),
            core_tint: [1.0; 3],
            wing_tint: [1.0; 3],
            spread: 0.0,
        };
        let reach = f64::from(self.glow_reach.max(0.0)) / 100.0 * f64::from(across);
        let squeeze = self.squeeze.clamp(1.0, 4.0);
        scatter::Scatter {
            light: scatter::Light {
                stops: self.light_stops.clamp(0.0, 16.0),
                threshold: self.threshold.max(0.0),
                knee: self.knee.max(0.0),
                response: self.response.clamp(0.0, 4.0),
                weakest: self.threshold_on == 1,
            },
            glow: amount * self.glow.max(0.0),
            filter: (amount * self.filter.max(0.0)).min(1.0),
            filter_tint: rgb(self.filter_tint),
            fireflies: self.fireflies,
            scatter_only: self.display == 1,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
            levels: scatter::levels(&glow, &filter, reach, f64::from(squeeze), w, h),
            streaks: scatter::streaks(&scatter::StreakShape {
                amount: amount * self.streak.max(0.0),
                length: self.streak_length.max(0.0) / 100.0 * across,
                falloff: self.streak_falloff,
                thickness: self.streak_thickness,
                count: self.streak_count.clamp(1, 6) as u32,
                mode: self.streak_direction,
                angle: self.streak_angle,
                tint: rgb(self.streak_tint),
                rainbow: self.streak_rainbow,
                squeeze,
            }),
            map: self.map_spread(amount * self.map_amount.max(0.0), w, h, across),
        }
    }

    fn map_spread(&self, amount: f32, w: u32, h: u32, across: f32) -> Option<psf::Map> {
        if self.map == 0 || self.map > MAP_FROM_LAYER || amount.is_nan() || amount <= 0.0 {
            return None;
        }
        let scale = self.map_scale.max(0.01);
        let (source, src, centre, pps) = if self.map == MAP_FROM_LAYER {
            let centre = [w as f32 * 0.5 - 0.5, h as f32 * 0.5 - 0.5];
            (psf::Source::Layer, [w, h], centre, scale)
        } else {
            let size = psf::SIZE as f32;
            let pps = psf::FOOTPRINT * across * scale / size;
            (
                psf::Source::Builtin(self.map),
                [psf::SIZE; 2],
                [size * 0.5; 2],
                pps,
            )
        };
        Some(psf::Map {
            amount,
            source,
            at: psf::placement(
                w,
                h,
                self.map_quality,
                src,
                centre,
                pps,
                self.map_rotation,
                self.map_squeeze,
                self.map_core,
            ),
        })
    }
}

pub struct LensScatterDef;

impl EffectDef for LensScatterDef {
    fn follows_lens(
        &self,
        _: &crate::model::EffectInstance,
    ) -> &'static [(&'static str, crate::fx::optics::state::LensRole)] {
        &[("squeeze", crate::fx::optics::state::LensRole::BloomSqueeze)]
    }

    fn schema(&self) -> &'static EffectSchema {
        &<LensScatter as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        LENS_SCATTER_PRESETS
    }

    fn apply_cpu(&self, rgba: &mut [f32], w: u32, h: u32, p: Params<'_>) {
        scatter::apply(rgba, w, h, &LensScatter::read(p).packed_in(p, w, h), &[]);
    }
}

pub const LENS_SCATTER_PRESETS: &[EffectPreset] = &[
    EffectPreset {
        scope: None,
        name: "Gentle bloom",
        values: &[
            ("glow", Float(0.15)),
            ("glow_size", Float(6.0)),
            ("glow_falloff", Float(2.5)),
            ("glow_reach", Float(20.0)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Hot core",
        values: &[
            ("threshold", Float(1.5)),
            ("glow", Float(0.4)),
            ("glow_size", Float(2.0)),
            ("glow_falloff", Float(4.0)),
            ("glow_reach", Float(10.0)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Wide wings",
        values: &[
            ("glow", Float(0.3)),
            ("glow_size", Float(8.0)),
            ("glow_falloff", Float(1.3)),
            ("glow_reach", Float(70.0)),
            ("glow_wing", Colour([0.8, 0.85, 1.0, 1.0])),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Signage",
        values: &[
            ("light_stops", Float(1.0)),
            ("threshold", Float(0.7)),
            ("glow", Float(0.6)),
            ("glow_size", Float(5.0)),
            ("glow_falloff", Float(1.8)),
            ("glow_reach", Float(30.0)),
            ("glow_spread", Float(0.35)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "City lights",
        values: &[
            ("light_stops", Float(2.0)),
            ("threshold", Float(0.9)),
            ("knee", Float(0.3)),
            ("glow", Float(0.25)),
            ("glow_size", Float(3.0)),
            ("glow_falloff", Float(2.2)),
            ("map", Choice(2)),
            ("map_amount", Float(0.35)),
            ("map_core", Float(3.0)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Tungsten spill",
        values: &[
            ("glow", Float(0.35)),
            ("glow_size", Float(6.0)),
            ("glow_falloff", Float(1.8)),
            ("glow_core", Colour([1.0, 0.82, 0.6, 1.0])),
            ("glow_wing", Colour([1.0, 0.6, 0.3, 1.0])),
            ("glow_spread", Float(0.25)),
            ("filter", Float(0.1)),
            ("filter_tint", Colour([1.0, 0.85, 0.7, 1.0])),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Cold mist",
        values: &[
            ("glow", Float(0.25)),
            ("glow_size", Float(10.0)),
            ("glow_falloff", Float(1.5)),
            ("glow_core", Colour([0.9, 0.95, 1.0, 1.0])),
            ("glow_wing", Colour([0.6, 0.75, 1.0, 1.0])),
            ("glow_spread", Float(-0.4)),
            ("filter", Float(0.25)),
            ("filter_size", Float(24.0)),
            ("filter_falloff", Float(2.0)),
            ("filter_tint", Colour([0.85, 0.92, 1.0, 1.0])),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Soft focus",
        values: &[
            ("glow", Float(0.2)),
            ("filter", Float(0.55)),
            ("filter_size", Float(20.0)),
            ("filter_falloff", Float(2.2)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Horizontal flare",
        values: &[
            ("glow", Float(0.15)),
            ("squeeze", Float(1.5)),
            ("streak", Float(0.45)),
            ("streak_length", Float(70.0)),
            ("streak_falloff", Float(1.2)),
            ("streak_thickness", Float(2.0)),
            ("streak_count", Float(1.0)),
            ("streak_tint", Colour([0.45, 0.65, 1.0, 1.0])),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Four-point star",
        values: &[
            ("glow", Float(0.15)),
            ("streak", Float(0.3)),
            ("streak_length", Float(20.0)),
            ("streak_falloff", Float(1.5)),
            ("streak_angle", Float(45.0)),
            ("streak_rainbow", Float(0.2)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Stopped down",
        values: &[
            ("glow", Float(0.12)),
            ("glow_size", Float(2.0)),
            ("map", Choice(4)),
            ("map_amount", Float(0.5)),
            ("map_core", Float(3.0)),
        ],
    },
    EffectPreset {
        scope: None,
        name: "Strong diffusion",
        values: &[
            ("glow", Float(0.3)),
            ("glow_size", Float(6.0)),
            ("glow_falloff", Float(1.6)),
            ("filter", Float(0.85)),
            ("filter_size", Float(32.0)),
            ("filter_falloff", Float(1.6)),
            ("map", Choice(7)),
            ("map_amount", Float(0.3)),
        ],
    },
];

use crate::fx::params::Value;
use crate::fx::presets::EffectPreset;
use crate::fx::schema::{EnabledCond, EnabledWhen, ParamGroup};
use crate::fx::{
    params::ParamId, registry::EffectDef, registry::EffectMetadata, registry::ResolveCx,
    schema::EffectSchema,
};
use crate::model::{Composition, EffectInstance, Layer};
use lumit_fx_macros::Effect;

mod presets;
#[cfg(test)]
mod tests;

pub const MATCH_NAME: &str = "cloud";

const QUALITY_OPTIONS: &[&str] = &["Draft", "Normal", "High", "Ultra"];

const fn group(
    label: &'static str,
    collapsed: bool,
    params: &'static [&'static str],
) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const GROUPS: &[ParamGroup] = &[
    group(
        "Clouds",
        false,
        &["coverage", "cloud_size", "height", "altitude", "density"],
    ),
    group(
        "Shape",
        true,
        &[
            "towering",
            "variety",
            "rounding",
            "billows",
            "hardness",
            "soft_base",
            "anvil",
            "wisps",
            "detail",
            "detail_size",
            "fine_detail",
        ],
    ),
    group(
        "Pattern",
        true,
        &[
            "coverage_map",
            "patchiness",
            "ripples",
            "streaks",
            "streak_direction",
            "seed",
        ],
    ),
    group("High cloud", true, &["high_cloud", "high_cloud_height"]),
    group(
        "Light",
        false,
        &["sun_direction", "sun_elevation", "sun_colour", "contrast"],
    ),
    group(
        "Sky light",
        true,
        &["sky_light", "sky_colour", "silver_lining", "softness"],
    ),
    group(
        "Motion",
        true,
        &["wind_speed", "wind_direction", "evolution"],
    ),
    group("Quality", true, &["quality", "endless", "fade_distance"]),
];

const fn when(param: &'static str, on: &'static str, cond: EnabledCond) -> EnabledWhen {
    EnabledWhen { param, on, cond }
}

const ENABLED_WHEN: &[EnabledWhen] = &[
    when("height", "endless", EnabledCond::BoolIs(true)),
    when("altitude", "endless", EnabledCond::BoolIs(true)),
    when("high_cloud", "endless", EnabledCond::BoolIs(true)),
    when("high_cloud_height", "high_cloud", EnabledCond::NotNought),
    when("streak_direction", "streaks", EnabledCond::NotNought),
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "cloud",
    label = "Cloud",
    version = 1,
    category = Generate,
    cost = Heavy,
    roi = FullFrame,
    premultiplied = true,
    matte = false,
    seeded = true,
    groups = GROUPS,
    enabled_when = ENABLED_WHEN,
)]
pub struct Cloud {
    #[slider(
        label = "Coverage",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub coverage: f32,
    #[slider(
        label = "Cloud size",
        min = 100.0,
        max = 20000.0,
        default = 3000.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub cloud_size: f32,
    #[slider(
        label = "Height",
        min = 0.0,
        max = 20000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub height: f32,
    #[slider(
        label = "Altitude",
        min = 0.0,
        max = 40000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub altitude: f32,
    #[slider(
        label = "Density",
        min = 0.0,
        max = 200.0,
        default = 50.0,
        hard_min = 0.0,
        unit = Raw
    )]
    pub density: f32,
    #[slider(
        label = "Towering",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub towering: f32,
    #[slider(
        label = "Height variety",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub variety: f32,
    #[slider(
        label = "Rounding",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub rounding: f32,
    #[slider(
        label = "Billows",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub billows: f32,
    #[slider(
        label = "Hardness",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hardness: f32,
    #[slider(
        label = "Soft base",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub soft_base: f32,
    #[slider(
        label = "Anvil",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub anvil: f32,
    #[slider(
        label = "Wisps",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub wisps: f32,
    #[slider(
        label = "Detail",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub detail: f32,
    #[slider(
        label = "Detail size",
        min = 10.0,
        max = 4000.0,
        default = 400.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub detail_size: f32,
    #[slider(
        label = "Fine detail",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub fine_detail: f32,
    #[layer(label = "Coverage map", self_default = false)]
    pub coverage_map: bool,
    #[slider(
        label = "Patchiness",
        min = 0.0,
        max = 100.0,
        default = 70.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub patchiness: f32,
    #[slider(
        label = "Ripples",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub ripples: f32,
    #[slider(
        label = "Streaks",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub streaks: f32,
    #[dial(label = "Streak direction", default = 0.0)]
    pub streak_direction: f32,
    #[counter(label = "Seed", min = 0, max = 9999, default = 0, hard_min = 0, unit = Raw)]
    pub seed: i32,
    #[slider(
        label = "High cloud",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub high_cloud: f32,
    #[slider(
        label = "High cloud height",
        min = 0.0,
        max = 40000.0,
        default = 8000.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub high_cloud_height: f32,
    #[dial(label = "Sun direction", default = 20.0)]
    pub sun_direction: f32,
    #[slider(
        label = "Sun elevation",
        min = -10.0,
        max = 90.0,
        default = 20.0,
        hard_min = -90.0,
        hard_max = 90.0,
        unit = Raw
    )]
    pub sun_elevation: f32,
    #[colour(label = "Sun colour", default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub sun_colour: [f32; 4],
    #[slider(
        label = "Contrast",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub contrast: f32,
    #[slider(
        label = "Sky light",
        min = 0.0,
        max = 200.0,
        default = 100.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub sky_light: f32,
    #[colour(label = "Sky colour", default = [0.12, 0.17, 0.28, 1.0], max = 4.0)]
    pub sky_colour: [f32; 4],
    #[slider(
        label = "Silver lining",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub silver_lining: f32,
    #[slider(
        label = "Softness",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub softness: f32,
    #[slider(
        label = "Wind speed",
        min = 0.0,
        max = 2000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub wind_speed: f32,
    #[dial(label = "Wind direction", default = 0.0)]
    pub wind_direction: f32,
    #[slider(
        label = "Evolution",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        unit = Raw
    )]
    pub evolution: f32,
    #[choice(label = "Quality", options = QUALITY_OPTIONS, default = 1)]
    pub quality: u32,
    #[toggle(label = "Endless", default = true)]
    pub endless: bool,
    #[slider(
        label = "Fade distance",
        min = 0.0,
        max = 200000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub fade_distance: f32,
}

impl Cloud {
    pub const DERIVED_WIND: ParamId = ParamId::new("derived.wind");
}

pub struct CloudDef;

impl EffectDef for CloudDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Cloud as EffectMetadata>::SCHEMA
    }

    fn presets(&self) -> &'static [EffectPreset] {
        presets::PRESETS
    }

    fn fit_to_frame(&self, fresh: &mut EffectInstance, _width: f64, _height: f64) {
        presets::set(fresh, presets::FRESH);
    }

    fn is_image_op(&self) -> bool {
        false
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        let shown = (cx.lt - cx.context.comp_time, cx.lt);
        if let Some(rate) = (cx.inst).mean_rate("wind_speed", shown, cx.context.clone()) {
            push(Cloud::DERIVED_WIND, Value::Float(rate as f32));
        }
    }
}

#[must_use]
pub fn is_cloud(e: &EffectInstance) -> bool {
    e.enabled && e.effect.match_name == MATCH_NAME
}

#[must_use]
pub fn on_layer(layer: &Layer) -> Option<&EffectInstance> {
    if !layer.switches.three_d || !layer.switches.fx {
        return None;
    }
    layer.effects.iter().find(|e| is_cloud(e))
}

#[must_use]
pub fn coverage_map<'a>(
    comp: &'a Composition,
    cloud: &Layer,
    e: &EffectInstance,
) -> Option<&'a Layer> {
    let id = e.layer_ref("coverage_map").filter(|id| *id != cloud.id)?;
    comp.layers.iter().find(|l| l.id == id)
}

#[must_use]
pub fn map_layers(comp: &Composition) -> Vec<uuid::Uuid> {
    comp.layers
        .iter()
        .filter_map(|l| Some(coverage_map(comp, l, on_layer(l)?)?.id))
        .collect()
}

#[must_use]
pub fn shows_gas(rows: &Cloud, opacity: f32) -> bool {
    rows.coverage > 0.0 && rows.density > 0.0 && opacity > 0.0
}

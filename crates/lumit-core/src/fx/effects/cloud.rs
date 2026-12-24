use crate::fx::params::Value;
use crate::fx::schema::{EnabledWhen, ParamGroup};
use crate::fx::{
    params::ParamId, registry::EffectDef, registry::EffectMetadata, registry::ResolveCx,
    schema::EffectSchema,
};
use crate::model::{Composition, EffectInstance, Layer};
use lumit_fx_macros::Effect;

pub const MATCH_NAME: &str = "cloud";

const QUALITY_OPTIONS: &[&str] = &["Draft", "Normal", "High", "Ultra"];

const fn group(label: &'static str, params: &'static [&'static str]) -> ParamGroup {
    ParamGroup {
        label,
        params,
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    }
}

const GROUPS: &[ParamGroup] = &[
    group(
        "Shape",
        &[
            "coverage",
            "coverage_map",
            "cloud_size",
            "towering",
            "rounding",
            "billows",
            "hardness",
            "detail",
            "detail_size",
            "density",
            "seed",
        ],
    ),
    group("Motion", &["wind_speed", "wind_direction", "evolution"]),
    group(
        "Light",
        &[
            "sun_direction",
            "sun_elevation",
            "sky_light",
            "sky_colour",
            "silver_lining",
            "softness",
        ],
    ),
    group("Quality", &["quality", "endless", "fade_distance"]),
];

const ENABLED_WHEN: &[EnabledWhen] = &[];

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
    #[layer(label = "Coverage map", self_default = false)]
    pub coverage_map: bool,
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
        label = "Density",
        min = 0.0,
        max = 200.0,
        default = 50.0,
        hard_min = 0.0,
        unit = Raw
    )]
    pub density: f32,
    #[counter(label = "Seed", min = 0, max = 9999, default = 0, hard_min = 0, unit = Raw)]
    pub seed: i32,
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

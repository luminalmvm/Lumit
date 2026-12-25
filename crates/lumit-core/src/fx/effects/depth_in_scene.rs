use crate::fx::{
    builtins::CHANNEL_OPTIONS, params::ParamId, params::Value, registry::EffectDef,
    registry::EffectMetadata, registry::ResolveCx, schema::EffectSchema, schema::EnabledCond,
    schema::EnabledWhen,
};
use lumit_fx_macros::Effect;

pub const DEPTH_IN_SCENE: &str = "depth_in_scene";

pub const KIND_METRES: u32 = 1;

const ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "depth_channel",
        on: "depth_is",
        cond: EnabledCond::ChoiceIsNot(KIND_METRES),
    },
    EnabledWhen {
        param: "depth_invert",
        on: "depth_is",
        cond: EnabledCond::ChoiceIs(0),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "depth_in_scene",
    label = "Depth in scene",
    version = 1,
    category = Utility,
    cost = Cheap,
    roi = FullFrame,
    premultiplied = true,
    matte = false,
    enabled_when = ENABLED_WHEN,
)]
pub struct DepthInScene {
    #[layer(label = "Depth", self_default = false)]
    pub depth: bool,

    #[choice(
        options = ["Auto", "Metres", "White far", "White near", "1 over distance"],
        default = 1
    )]
    pub depth_is: u32,

    #[choice(options = *CHANNEL_OPTIONS, default = 2)]
    pub depth_channel: u32,

    #[toggle(label = "Invert", default = false)]
    pub depth_invert: bool,

    #[slider(
        label = "Nearest (m)",
        min = 0.1,
        max = 20.0,
        default = 0.5,
        hard_min = 0.01,
        unit = Raw
    )]
    pub near_m: f32,

    #[slider(
        label = "Farthest (m)",
        min = 1.0,
        max = 1000.0,
        default = 30.0,
        hard_min = 0.02,
        unit = Raw
    )]
    pub far_m: f32,

    #[toggle(label = "Measured from the camera point", default = false)]
    pub depth_from_point: bool,
}

impl DepthInScene {
    pub const DERIVED_PX_PER_METRE: ParamId = ParamId::new("derived.px_per_metre");
}

pub struct DepthInSceneDef;

impl EffectDef for DepthInSceneDef {
    fn schema(&self) -> &'static EffectSchema {
        &<DepthInScene as EffectMetadata>::SCHEMA
    }

    fn depth_inputs(&self) -> &'static [&'static str] {
        &["depth"]
    }

    fn depth_takes_a_pass(&self) -> bool {
        true
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        let context = &cx.context;
        let ppm = context
            .comp
            .and_then(|id| context.document.comp(id))
            .map_or(
                crate::camera_options::CameraOptions::DEFAULT_PX_PER_METRE,
                |comp| comp.px_per_metre(context.comp_time),
            );
        push(DepthInScene::DERIVED_PX_PER_METRE, Value::Float(ppm as f32));
    }
}

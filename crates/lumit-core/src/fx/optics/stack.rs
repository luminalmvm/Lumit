use crate::model::EffectInstance;

const ORDER: [&str; 9] = [
    "lens_distort",
    "dof_pro",
    "lens_aberrations",
    "chromatic_aberration",
    "vignette",
    "lens_flare",
    "lens_dirt",
    "lens_scatter",
    "camera_sensor",
];

pub fn presets() -> Vec<(&'static str, Vec<EffectInstance>)> {
    let stack = ORDER
        .iter()
        .filter_map(|id| crate::fx::builtins::instantiate_for_raster(id, 1920.0, 1080.0))
        .map(|mut inst| {
            inst.enabled = false;
            inst
        })
        .collect();
    vec![("Lens stack", stack)]
}

use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalLayer {
    #[layer(label = "Emitter layer")]
    pub physical_emitter_layer: bool,

    #[choice(label = "Map placement", options = *crate::fx::builtins::MAP_PLACEMENT_OPTIONS, default = 0)]
    pub density_placement: u32,

    #[choice(label = "Resolution", options = ["Standard", "High", "Very high"], default = 0)]
    pub emitter_resolution: u32,

    #[choice(label = "Emit from", options = ["Alpha", "Brightness", "Dark"], default = 0)]
    pub layer_reads: u32,

    #[slider(
        label = "Threshold",
        min = 0.0,
        max = 0.99,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 0.99,
        unit = Raw
    )]
    pub emit_threshold: f32,

    #[slider(
        label = "Contrast",
        min = 0.1,
        max = 8.0,
        default = 1.0,
        hard_min = 0.1,
        hard_max = 8.0,
        unit = Raw
    )]
    pub emit_contrast: f32,

    #[slider(
        label = "Layer colour",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub layer_colour: f32,

    #[choice(label = "Show the layer", options = ["Off", "On", "Wearing away"], default = 0)]
    pub show_layer: u32,

    #[slider(
        label = "Wear softness",
        min = 0.01,
        max = 1.0,
        default = 0.15,
        hard_min = 0.01,
        hard_max = 1.0,
        unit = Raw
    )]
    pub wear_softness: f32,

    #[choice(label = "Sweep from", options = ["Off", "Left", "Right", "Top", "Bottom"], default = 0)]
    pub sweep_from: u32,

    #[slider(
        label = "Sweep width",
        min = 0.01,
        max = 1.0,
        default = 0.25,
        hard_min = 0.01,
        hard_max = 1.0,
        unit = Raw
    )]
    pub sweep_width: f32,
}

pub const LAYER_ROWS: &[&str] = &[
    "physical_emitter_layer",
    "density_placement",
    "emitter_resolution",
    "layer_reads",
    "emit_threshold",
    "emit_contrast",
    "layer_colour",
    "show_layer",
    "wear_softness",
    "sweep_from",
    "sweep_width",
];

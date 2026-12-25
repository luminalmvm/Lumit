use crate::fx::phys::palette;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct Overall {
    #[slider(
        label = "Overall amount",
        min = 0.0,
        max = 400.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 10000.0,
        unit = Percent
    )]
    pub overall_amount: f32,

    #[slider(
        label = "Overall speed",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub overall_launch_speed: f32,

    #[slider(
        label = "Overall life",
        min = 10.0,
        max = 400.0,
        default = 100.0,
        hard_min = 1.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub overall_life: f32,

    #[slider(
        label = "Overall spread",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub overall_spread: f32,

    #[slider(
        label = "Overall size",
        min = 10.0,
        max = 500.0,
        default = 100.0,
        hard_min = 1.0,
        hard_max = 10000.0,
        unit = Percent
    )]
    pub overall_particle_size: f32,

    #[choice(label = "Overall colours", options = *palette::OPTIONS, default = 0)]
    pub overall_colours: u32,

    #[slider(
        label = "Overall hue",
        min = -180.0,
        max = 180.0,
        default = 0.0,
        hard_min = -180.0,
        hard_max = 180.0,
        unit = Degrees
    )]
    pub overall_hue: f32,

    #[slider(
        label = "Overall heat",
        min = -1000.0,
        max = 1500.0,
        default = 0.0,
        hard_min = -3000.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub overall_heat: f32,

    #[slider(
        label = "Overall brightness",
        min = -4.0,
        max = 4.0,
        default = 0.0,
        hard_min = -12.0,
        hard_max = 12.0,
        unit = Raw
    )]
    pub overall_brightness: f32,
}

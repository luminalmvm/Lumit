use lumit_fx_macros::Rows;

pub const QUALITY: &[&str] = &["Low", "Medium", "High", "Very high"];

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalTime {
    #[slider(
        label = "Simulation speed",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub simulation_speed: f32,

    #[slider(
        label = "Keep blur length",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub real_time_blur: f32,

    #[slider(
        label = "Shutter phase",
        min = -360.0,
        max = 360.0,
        default = -90.0,
        hard_min = -360.0,
        hard_max = 360.0,
        unit = Degrees
    )]
    pub shutter_offset: f32,

    #[choice(label = "Blur quality", options = *QUALITY, default = 2)]
    pub blur_quality: u32,

    #[slider(
        label = "Step rate",
        min = 120.0,
        max = 20000.0,
        default = 1200.0,
        hard_min = 120.0,
        hard_max = 20000.0,
        unit = Raw
    )]
    pub step_rate: f32,

    #[toggle(label = "Smart steps", default = true)]
    pub adaptive_steps: bool,

    #[slider(
        label = "World scale",
        min = 50.0,
        max = 5000.0,
        default = 600.0,
        hard_min = 1.0,
        hard_max = 100_000.0,
        unit = Px
    )]
    pub pixels_per_metre: f32,
}

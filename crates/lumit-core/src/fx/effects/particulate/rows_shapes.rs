use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalShapes {
    #[slider(
        label = "Circle spin",
        min = -5.0,
        max = 5.0,
        default = 0.0,
        hard_min = -100.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub circle_spin: f32,

    #[slider(
        label = "Launch outward",
        min = -100.0,
        max = 100.0,
        default = 15.0,
        hard_min = -2000.0,
        hard_max = 2000.0,
        unit = Percent
    )]
    pub circle_push: f32,

    #[slider(
        label = "Launch forward",
        min = -5.0,
        max = 5.0,
        default = 0.0,
        hard_min = -20.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub circle_lift: f32,

    #[slider(
        label = "Opening time",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub opening_time: f32,

    #[slider(
        label = "Opening turns",
        min = 0.0,
        max = 6.0,
        default = 2.5,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub opening_turns: f32,

    #[counter(
        label = "Bright points",
        min = 0,
        max = 16,
        default = 0,
        hard_min = 0,
        hard_max = 64,
        unit = Raw
    )]
    pub bright_points: i32,

    #[slider(
        label = "Bright point width",
        min = 0.01,
        max = 1.0,
        default = 0.15,
        hard_min = 0.01,
        hard_max = 1.0,
        unit = Raw
    )]
    pub bright_point_width: f32,

    #[slider(
        label = "Launch along surface",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub launch_along_surface: f32,

    #[toggle(label = "Dome", default = false)]
    pub dome: bool,

    #[slider(
        label = "Sphere fill time",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub dome_rise_time: f32,

    #[slider(
        label = "Sphere grow time",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub grow_time: f32,

    #[slider(
        label = "Shot time",
        min = 0.01,
        max = 3.0,
        default = 0.25,
        hard_min = 0.01,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub shot_time: f32,

    #[slider(
        label = "Shot wobble",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100_000.0,
        unit = Px
    )]
    pub shot_wobble: f32,

    #[slider(
        label = "Burst at launch",
        min = 0.0,
        max = 2000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Raw
    )]
    pub launch_burst: f32,

    #[slider(
        label = "Burst at impact",
        min = 0.0,
        max = 2000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Raw
    )]
    pub impact_burst: f32,

    #[slider(
        label = "Shot burst speed",
        min = 0.0,
        max = 10000.0,
        default = 3600.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub shot_burst_speed: f32,
}

pub const SHAPE_ROWS: &[&str] = &[
    "circle_spin",
    "circle_push",
    "circle_lift",
    "opening_time",
    "opening_turns",
    "bright_points",
    "bright_point_width",
    "launch_along_surface",
    "dome",
    "dome_rise_time",
    "grow_time",
];

pub const SHOT_ROWS: &[&str] = &[
    "shot_time",
    "shot_wobble",
    "launch_burst",
    "impact_burst",
    "shot_burst_speed",
];

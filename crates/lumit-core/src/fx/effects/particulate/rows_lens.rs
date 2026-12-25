use lumit_fx_macros::Rows;

pub const DOF_CAMERA: u32 = 0;
pub const DOF_OWN: u32 = 1;
pub const DOF_LEAVE: u32 = 2;
pub const SHOW_DEPTH: u32 = 1;
pub const SHOW_MOTION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalLens {
    #[choice(
        label = "Depth of field",
        options = ["Camera", "Own lens", "Leave to lens effects"],
        default = 0
    )]
    pub depth_of_field: u32,

    #[slider(
        label = "F-stop",
        min = 1.0,
        max = 22.0,
        default = 2.8,
        hard_min = 0.5,
        hard_max = 128.0,
        unit = Raw
    )]
    pub lens_f_stop: f32,

    #[slider(
        label = "Focus distance",
        min = 10.0,
        max = 300.0,
        default = 100.0,
        hard_min = 1.0,
        hard_max = 10_000.0,
        unit = Percent
    )]
    pub lens_focus: f32,

    #[counter(
        label = "Blades",
        min = 0,
        max = 12,
        default = 0,
        hard_min = 0,
        hard_max = 12,
        unit = Raw
    )]
    pub disc_blades: i32,

    #[slider(
        label = "Blade rotation",
        min = 0.0,
        max = 180.0,
        default = 15.0,
        hard_min = 0.0,
        hard_max = 180.0,
        unit = Degrees
    )]
    pub disc_rotation: f32,

    #[slider(
        label = "Roundness",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_roundness: f32,

    #[slider(
        label = "Squeeze",
        min = 0.2,
        max = 5.0,
        default = 1.0,
        hard_min = 0.2,
        hard_max = 5.0,
        unit = Raw
    )]
    pub disc_squeeze: f32,

    #[slider(
        label = "Edge squash",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_cat_eye: f32,

    #[slider(
        label = "Rim brightness",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_rim: f32,

    #[slider(
        label = "Rings",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_rings: f32,

    #[slider(
        label = "Colour fringing",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_fringe: f32,

    #[slider(
        label = "Blur swirl",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub disc_swirl: f32,

    #[choice(label = "Display", options = ["Final", "Depth", "Motion"], default = 0)]
    pub display: u32,
}

pub const LENS_ROWS: &[&str] = &[
    "depth_of_field",
    "lens_f_stop",
    "lens_focus",
    "disc_blades",
    "disc_rotation",
    "disc_roundness",
    "disc_squeeze",
    "disc_cat_eye",
    "disc_rim",
    "disc_rings",
    "disc_fringe",
    "disc_swirl",
    "display",
];

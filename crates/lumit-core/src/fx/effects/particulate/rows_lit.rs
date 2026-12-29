use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalLit {
    #[slider(
        label = "Floor glow",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub floor_glow: f32,

    #[slider(
        label = "Floor brightness",
        min = 0.0,
        max = 1.0,
        default = 0.35,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub floor_albedo: f32,

    #[slider(
        label = "Floor glow size",
        min = 60.0,
        max = 12000.0,
        default = 3600.0,
        hard_min = 60.0,
        hard_max = 600_000.0,
        unit = Px
    )]
    pub floor_glow_size: f32,

    #[slider(
        label = "Floor glow softness",
        min = 0.0,
        max = 600.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 60_000.0,
        unit = Px
    )]
    pub floor_glow_softness: f32,

    #[slider(
        label = "Floor glow smoothing",
        min = 0.0,
        max = 2.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 2.0,
        unit = Seconds
    )]
    pub floor_glow_smoothing: f32,

    #[slider(
        label = "Glow on layers",
        min = 0.0,
        max = 10.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub layer_glow: f32,
    #[slider(
        label = "Backlit brightness",
        min = -0.95,
        max = 0.95,
        default = 0.6,
        hard_min = -0.95,
        hard_max = 0.95,
        unit = Raw
    )]
    pub forward_scatter: f32,

    #[slider(
        label = "Grey jitter",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub grey_spread: f32,

    #[colour(label = "Light colour", default = [1.0, 1.0, 1.0, 1.0], max = 1.0)]
    pub lamp_tint: [f32; 4],

    #[toggle(label = "Composition lights", default = false)]
    pub composition_lights: bool,

    #[slider(
        label = "Shades itself",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub self_shadowing: f32,

    #[slider(
        label = "Sheen",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub sheen: f32,

    #[slider(
        label = "Sheen sharpness",
        min = 4.0,
        max = 1000.0,
        default = 300.0,
        hard_min = 4.0,
        hard_max = 5000.0,
        unit = Raw
    )]
    pub sheen_focus: f32,

    #[slider(
        label = "Beam width",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 600_000.0,
        unit = Px
    )]
    pub beam_width: f32,

    #[slider(
        label = "Beam edge softness",
        min = 0.0,
        max = 1.0,
        default = 0.3,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub beam_edge: f32,

    #[slider(
        label = "Beam streaks",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub beam_streaks: f32,

    #[slider(
        label = "Light distance",
        min = 0.0,
        max = 3000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 600_000.0,
        unit = Px
    )]
    pub beam_lamp: f32,

    #[slider(
        label = "Beam offset x",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub beam_offset_x: f32,

    #[slider(
        label = "Beam offset y",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub beam_offset_y: f32,

    #[slider(
        label = "Beam offset z",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub beam_offset_z: f32,
}

pub const LIT_ROWS: &[&str] = &[
    "forward_scatter",
    "grey_spread",
    "lamp_tint",
    "composition_lights",
    "self_shadowing",
    "sheen",
    "sheen_focus",
    "beam_width",
    "beam_edge",
    "beam_streaks",
    "beam_lamp",
    "beam_offset_x",
    "beam_offset_y",
    "beam_offset_z",
    "light_x",
    "light_y",
    "light_z",
];

pub const FLOOR_LIGHT_ROWS: &[&str] = &[
    "floor_glow",
    "floor_albedo",
    "floor_glow_size",
    "floor_glow_softness",
    "floor_glow_smoothing",
    "layer_glow",
];

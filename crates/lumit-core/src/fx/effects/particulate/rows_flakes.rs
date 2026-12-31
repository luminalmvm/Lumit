use lumit_fx_macros::Rows;

pub const FLAKES: u32 = 1;
pub const SPRITE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalFlakes {
    #[choice(label = "Particle shape", options = ["Round", "Flakes", "Sprite"], default = 0)]
    pub particle_shape: u32,

    #[choice(label = "Flake", options = ["Cinders", "Card", "Petals", "Leaves", "Snow", "Bubbles"], default = 0)]
    pub flake: u32,

    #[slider(
        label = "Flake turn frequency",
        min = 0.0,
        max = 5.0,
        default = 0.7,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub flake_spin: f32,

    #[slider(
        label = "Flutter",
        min = 0.0,
        max = 1.0,
        default = 0.7,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub flake_flutter: f32,

    #[slider(
        label = "Tumbling",
        min = 0.0,
        max = 1.0,
        default = 0.2,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub flake_tumble: f32,

    #[slider(
        label = "Glide",
        min = 0.0,
        max = 600.0,
        default = 240.0,
        hard_min = 0.0,
        hard_max = 3000.0,
        unit = Px
    )]
    pub flake_glide: f32,

    #[choice(label = "Flight", options = ["Simple", "Lifted"], default = 0)]
    pub flight: u32,

    #[slider(
        label = "Flake weight",
        min = 1.0,
        max = 300.0,
        default = 40.0,
        hard_min = 1.0,
        hard_max = 2000.0,
        unit = Raw
    )]
    pub flake_weight: f32,

    #[choice(label = "Flake facing", options = ["Free", "Along the path", "Face on"], default = 0)]
    pub flake_orientation: u32,
}

pub const FLAKE_ROWS: &[&str] = &[
    "flake",
    "flake_spin",
    "flake_flutter",
    "flake_tumble",
    "flake_glide",
    "flight",
    "flake_weight",
    "flake_orientation",
];

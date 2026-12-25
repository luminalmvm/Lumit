use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalColour {
    #[slider(
        label = "Light direction x",
        min = -1.0,
        max = 1.0,
        default = -0.3,
        unit = Raw
    )]
    pub light_x: f32,

    #[slider(
        label = "Light direction y",
        min = -1.0,
        max = 1.0,
        default = 1.0,
        unit = Raw
    )]
    pub light_y: f32,

    #[slider(
        label = "Light direction z",
        min = -1.0,
        max = 1.0,
        default = 0.5,
        unit = Raw
    )]
    pub light_z: f32,

    #[colour(label = "Birth colour", default = [0.85, 1.0, 1.0, 1.0], max = 4.0)]
    pub birth_colour: [f32; 4],

    #[colour(label = "Second colour", default = [0.3, 0.85, 1.0, 1.0], max = 4.0)]
    pub second_colour: [f32; 4],

    #[colour(label = "Third colour", default = [0.12, 0.42, 1.0, 1.0], max = 4.0)]
    pub third_colour: [f32; 4],

    #[colour(label = "Death colour", default = [0.22, 0.1, 0.65, 1.0], max = 4.0)]
    pub death_colour: [f32; 4],

    #[slider(
        label = "Second colour at",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub second_colour_at: f32,

    #[slider(
        label = "Third colour at",
        min = 0.0,
        max = 100.0,
        default = 70.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub third_colour_at: f32,

    #[slider(
        label = "Brightness",
        min = -6.0,
        max = 6.0,
        default = -4.0,
        hard_min = -12.0,
        hard_max = 12.0,
        unit = Raw
    )]
    pub brightness: f32,

    #[slider(
        label = "Whiten",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub hot_centre: f32,

    #[slider(
        label = "White-hot cores",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub white_hot: f32,

    #[slider(
        label = "Glow",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub glow: f32,

    #[slider(
        label = "Glow size",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub glow_size: f32,

    #[toggle(label = "Automatic fade", default = true)]
    pub own_fade: bool,

    #[slider(
        label = "Heat",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub temperature: f32,

    #[slider(
        label = "Hotter while burning",
        min = -1000.0,
        max = 1000.0,
        default = 300.0,
        hard_min = -3000.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub burning_offset: f32,

    #[slider(
        label = "Cooling",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub cool_rate: f32,

    #[colour(label = "Flame tint", default = [1.0, 0.08, 0.05, 1.0], max = 4.0)]
    pub flame_tint: [f32; 4],

    #[slider(
        label = "Flame tint amount",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub tint_amount: f32,

    #[slider(
        label = "Twinkle",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub twinkle: f32,

    #[slider(
        label = "Twinkle rate",
        min = 0.0,
        max = 100.0,
        default = 25.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub twinkle_rate: f32,

    #[slider(
        label = "Lit at once",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub lit_share: f32,

    #[slider(
        label = "Tumble flash",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub tumble_flash: f32,

    #[slider(
        label = "Tumble rate",
        min = 0.0,
        max = 200.0,
        default = 6.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Raw
    )]
    pub tumble_rate: f32,

    #[slider(
        label = "Speed tint",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub speed_tint_amount: f32,

    #[colour(label = "Slow colour", default = [1.0, 0.22, 0.04, 1.0], max = 4.0)]
    pub slow_colour: [f32; 4],

    #[colour(label = "Fast colour", default = [0.55, 0.8, 1.0, 1.0], max = 4.0)]
    pub fast_colour: [f32; 4],

    #[slider(
        label = "Speed brightness",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -100.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub speed_brightness: f32,

    #[slider(
        label = "Slow speed",
        min = 0.0,
        max = 3000.0,
        default = 300.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub slow_speed: f32,

    #[slider(
        label = "Fast speed",
        min = 0.0,
        max = 10000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub fast_speed: f32,
}

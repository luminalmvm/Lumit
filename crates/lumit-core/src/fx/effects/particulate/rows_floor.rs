use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalFloor {
    #[toggle(label = "Floor", default = false)]
    pub floor_on: bool,

    #[slider(
        label = "Floor height",
        min = 0.0,
        max = 2160.0,
        default = 1080.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub floor_height: f32,

    #[choice(label = "On contact", options = *crate::fx::points::Contact::OPTIONS, default = 0)]
    pub physical_on_contact: u32,

    #[slider(
        label = "Bounce",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub floor_bounce: f32,

    #[slider(
        label = "Bounce jitter",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub floor_bounce_jitter: f32,

    #[slider(
        label = "Friction",
        min = 0.0,
        max = 100.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub floor_friction: f32,

    #[slider(
        label = "Bounce scatter",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub floor_roughness: f32,

    #[slider(
        label = "Shatter chance",
        min = 0.0,
        max = 100.0,
        default = 25.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub shatter: f32,

    #[slider(
        label = "Shatter pieces",
        min = 1.0,
        max = 12.0,
        default = 3.0,
        hard_min = 1.0,
        hard_max = 32.0,
        unit = Raw
    )]
    pub fragments: f32,

    #[slider(
        label = "Cool on contact",
        min = 0.0,
        max = 10.0,
        default = 1.5,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub cool_on_contact: f32,
}

pub const FLOOR_ROWS: &[&str] = &[
    "floor_on",
    "floor_height",
    "physical_on_contact",
    "floor_bounce",
    "floor_bounce_jitter",
    "floor_friction",
    "floor_roughness",
    "shatter",
    "fragments",
    "cool_on_contact",
];

use crate::fx::schema::{EnabledCond, EnabledWhen};
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalEvents {
    #[choice(
        label = "Event",
        options = ["None", "On contact", "On death", "At an age"],
        default = 0
    )]
    pub event: u32,

    #[slider(
        label = "Event age",
        min = 0.0,
        max = 3.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub event_age: f32,

    #[slider(
        label = "Event particles",
        min = 0.0,
        max = 16.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 64.0,
        unit = Raw
    )]
    pub event_particles: f32,

    #[slider(
        label = "Event speed",
        min = 0.0,
        max = 3000.0,
        default = 600.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub event_speed: f32,

    #[slider(
        label = "Event carry",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub event_inherit: f32,

    #[slider(
        label = "Event size",
        min = 1.0,
        max = 200.0,
        default = 60.0,
        hard_min = 1.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub event_size: f32,

    #[slider(
        label = "Event heat",
        min = -1000.0,
        max = 1000.0,
        default = 0.0,
        hard_min = -3000.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub event_heat: f32,

    #[slider(
        label = "Event life",
        min = 0.0,
        max = 5.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub event_life: f32,

    #[choice(
        label = "Second event",
        options = ["None", "On contact", "On death", "At an age"],
        default = 0
    )]
    pub event_2: u32,

    #[slider(
        label = "Second event age",
        min = 0.0,
        max = 3.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub event_2_age: f32,

    #[slider(
        label = "Second event particles",
        min = 0.0,
        max = 16.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 64.0,
        unit = Raw
    )]
    pub event_2_particles: f32,

    #[slider(
        label = "Second event speed",
        min = 0.0,
        max = 3000.0,
        default = 600.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub event_2_speed: f32,

    #[slider(
        label = "Second event carry",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub event_2_inherit: f32,

    #[slider(
        label = "Second event size",
        min = 1.0,
        max = 200.0,
        default = 60.0,
        hard_min = 1.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub event_2_size: f32,

    #[slider(
        label = "Second event heat",
        min = -1000.0,
        max = 1000.0,
        default = 0.0,
        hard_min = -3000.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub event_2_heat: f32,

    #[slider(
        label = "Second event life",
        min = 0.0,
        max = 5.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub event_2_life: f32,
}

pub const EVENT_ROWS: &[&str] = &[
    "event",
    "event_age",
    "event_particles",
    "event_speed",
    "event_inherit",
    "event_size",
    "event_heat",
    "event_life",
];

pub const EVENT_2_ROWS: &[&str] = &[
    "event_2",
    "event_2_age",
    "event_2_particles",
    "event_2_speed",
    "event_2_inherit",
    "event_2_size",
    "event_2_heat",
    "event_2_life",
];

pub const EVENT_WHEN: &[EnabledWhen] = &[
    EnabledWhen {
        param: "event_life",
        on: "event",
        cond: EnabledCond::ChoiceIsNot(0),
    },
    EnabledWhen {
        param: "event_2_life",
        on: "event_2",
        cond: EnabledCond::ChoiceIsNot(0),
    },
];

use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalMotion {
    #[slider(
        label = "Weight",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 150.0,
        unit = Percent
    )]
    pub weight: f32,

    #[slider(
        label = "Gravity",
        min = -100.0,
        max = 200.0,
        default = 0.0,
        hard_min = -1000.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub motion_gravity: f32,

    #[slider(
        label = "Calm after",
        min = 0.0,
        max = 5.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub calm_after: f32,

    #[slider(
        label = "Early stir",
        min = 0.0,
        max = 10.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub early_stir: f32,

    #[slider(
        label = "Early flash",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub early_flash: f32,

    #[slider(
        label = "Swirl round emitter",
        min = -3000.0,
        max = 3000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub swirl_round_emitter: f32,

    #[slider(
        label = "Wind speed",
        min = 0.0,
        max = 3000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub breeze_speed: f32,

    #[dial(label = "Wind direction", default = 90.0)]
    pub breeze_direction: f32,

    #[dial(label = "Wind lean", default = 0.0)]
    pub breeze_tilt: f32,

    #[slider(
        label = "Gusts",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub gusts: f32,

    #[slider(
        label = "Gust rate",
        min = 0.01,
        max = 10.0,
        default = 0.35,
        hard_min = 0.01,
        hard_max = 10.0,
        unit = Raw
    )]
    pub gust_rate: f32,

    #[slider(
        label = "Rising air",
        min = -3000.0,
        max = 6000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub rising_air: f32,

    #[slider(
        label = "Rising air width",
        min = 0.0,
        max = 2000.0,
        default = 300.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub rising_air_width: f32,

    #[slider(
        label = "Turbulence strength",
        min = 0.0,
        max = 2000.0,
        default = 80.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub turbulence: f32,

    #[slider(
        label = "Turbulence swirl size",
        min = 1.0,
        max = 1500.0,
        default = 400.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub turbulence_size: f32,

    #[slider(
        label = "Turbulence change frequency",
        min = 0.0,
        max = 5.0,
        default = 0.4,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub turbulence_evolve: f32,

    #[counter(
        label = "Turbulence layers",
        min = 1,
        max = 6,
        default = 2,
        hard_min = 1,
        hard_max = 6,
        unit = Raw
    )]
    pub turbulence_detail: i32,

    #[slider(
        label = "Swirliness",
        min = 0.0,
        max = 2.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub turbulence_curl: f32,

    #[slider(
        label = "Turbulence build-up",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub turbulence_ramp: f32,

    #[slider(
        label = "Fine layer strength",
        min = 0.0,
        max = 1.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub turbulence_roughness: f32,

    #[slider(
        label = "Up and down",
        min = 0.0,
        max = 2.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub turbulence_vertical: f32,

    #[choice(
        label = "Force",
        options = *super::rows_forces::KINDS,
        default = 0
    )]
    pub force_kind: u32,

    #[slider(
        label = "Force offset x",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        unit = Px
    )]
    pub force_offset_x: f32,

    #[slider(
        label = "Force offset y",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        unit = Px
    )]
    pub force_offset_y: f32,

    #[slider(
        label = "Force offset z",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        unit = Px
    )]
    pub force_offset_z: f32,

    #[dial(label = "Force direction", default = 0.0)]
    pub force_direction: f32,

    #[dial(label = "Force tilt", default = 0.0)]
    pub force_tilt: f32,

    #[slider(
        label = "Force strength",
        min = 0.0,
        max = 6000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 10_000_000.0,
        unit = Px
    )]
    pub force_strength: f32,

    #[slider(
        label = "Force radius",
        min = 1.0,
        max = 2000.0,
        default = 300.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub force_radius: f32,

    #[slider(
        label = "Force length",
        min = 0.0,
        max = 3000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub force_length: f32,

    #[slider(
        label = "Force softness",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub force_falloff: f32,

    #[slider(
        label = "Force grip",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub force_hold: f32,

    #[slider(
        label = "Force roughness",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub force_jitter: f32,

    #[slider(
        label = "Force calm centre",
        min = 5.0,
        max = 100.0,
        default = 30.0,
        hard_min = 2.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub force_centre: f32,

    #[slider(
        label = "Force draw in",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub force_draw_in: f32,

    #[slider(
        label = "Force rise",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub force_rise: f32,

    #[slider(
        label = "Force swirl size",
        min = 5.0,
        max = 100.0,
        default = 33.333_332,
        hard_min = 2.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub force_swirl_size: f32,

    #[slider(
        label = "Force wind spread",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -300.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub force_fan: f32,

    #[choice(label = "Second force", options = *super::rows_forces::KINDS, default = 0)]
    pub force_2_kind: u32,

    #[dial(label = "Second force direction", default = 0.0)]
    pub force_2_direction: f32,

    #[dial(label = "Second force tilt", default = 0.0)]
    pub force_2_tilt: f32,

    #[slider(
        label = "Second force strength",
        min = 0.0,
        max = 6000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 10_000_000.0,
        unit = Px
    )]
    pub force_2_strength: f32,

    #[slider(
        label = "Second force softness",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub force_2_falloff: f32,

    #[choice(label = "Third force", options = *super::rows_forces::KINDS, default = 0)]
    pub force_3_kind: u32,

    #[dial(label = "Third force direction", default = 0.0)]
    pub force_3_direction: f32,

    #[dial(label = "Third force tilt", default = 0.0)]
    pub force_3_tilt: f32,

    #[slider(
        label = "Third force strength",
        min = 0.0,
        max = 6000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 10_000_000.0,
        unit = Px
    )]
    pub force_3_strength: f32,

    #[slider(
        label = "Third force softness",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub force_3_falloff: f32,

    #[slider(
        label = "Keep apart",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub physical_separation: f32,

    #[slider(
        label = "Match direction",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub physical_alignment: f32,

    #[slider(
        label = "Stay together",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub physical_cohesion: f32,

    #[slider(
        label = "Flock radius",
        min = 0.0,
        max = 500.0,
        default = 150.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub physical_flock_radius: f32,

    #[choice(label = "At frame edge", options = *crate::fx::points::Edge::OPTIONS, default = 0)]
    pub physical_edge: u32,

    #[slider(
        label = "Frame edge margin",
        min = 0.0,
        max = 500.0,
        default = 20.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub physical_edge_margin: f32,
}

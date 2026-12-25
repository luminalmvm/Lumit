use crate::fx::phys::material;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalParticle {
    #[choice(label = "Material", options = *material::OPTIONS, default = 0)]
    pub material: u32,

    #[slider(
        label = "Life",
        min = 0.0,
        max = 10.0,
        default = 2.5,
        hard_min = 0.001,
        hard_max = 3600.0,
        unit = Seconds
    )]
    pub particle_life: f32,

    #[slider(
        label = "Life jitter",
        min = 0.0,
        max = 100.0,
        default = 20.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub particle_life_jitter: f32,

    #[slider(
        label = "Size",
        min = 0.0,
        max = 50.0,
        default = 3.0,
        hard_min = 0.0,
        hard_max = 10000.0,
        unit = Px
    )]
    pub particle_size: f32,

    #[slider(
        label = "Size jitter",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub particle_size_jitter: f32,

    #[choice(label = "Particle edge style", options = ["Sharp", "Soft", "Feather"], default = 0)]
    pub particle_edge: u32,

    #[slider(label = "Feather", min = 0.0, max = 100.0, default = 50.0, hard_min = 0.0, hard_max = 100.0, unit = Percent)]
    pub particle_feather: f32,

    #[slider(
        label = "Size at birth",
        min = 0.0,
        max = 500.0,
        default = 100.0,
        hard_min = 1.0,
        hard_max = 100_000.0,
        unit = Percent
    )]
    pub size_at_birth: f32,

    #[slider(
        label = "Size at death",
        min = 0.0,
        max = 500.0,
        default = 100.0,
        hard_min = 1.0,
        hard_max = 100_000.0,
        unit = Percent
    )]
    pub size_at_death: f32,

    #[slider(
        label = "Fade in",
        min = 0.0,
        max = 2.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub fade_in_time: f32,

    #[slider(
        label = "Fade out",
        min = 0.0,
        max = 100.0,
        default = 20.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub fade_out_time: f32,

    #[slider(
        label = "Grain size",
        min = 0.005,
        max = 50.0,
        default = 0.25,
        hard_min = 0.005,
        hard_max = 50.0,
        unit = Raw
    )]
    pub grain_diameter: f32,

    #[slider(
        label = "Big grains",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub grain_size_power: f32,

    #[slider(
        label = "Grain weight",
        min = 1.0,
        max = 25000.0,
        default = 7000.0,
        hard_min = 1.0,
        hard_max = 25000.0,
        unit = Raw
    )]
    pub grain_density: f32,
    #[slider(
        label = "Burning time",
        min = 0.0,
        max = 5.0,
        default = 0.35,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub burn_length: f32,

    #[slider(
        label = "Burning time jitter",
        min = 0.0,
        max = 3.0,
        default = 0.4,
        hard_min = 0.0,
        hard_max = 3.0,
        unit = Raw
    )]
    pub burn_jitter: f32,

    #[slider(
        label = "Goes dark below",
        min = 300.0,
        max = 5000.0,
        default = 700.0,
        hard_min = 300.0,
        hard_max = 5000.0,
        unit = Raw
    )]
    pub burn_out: f32,

    #[slider(
        label = "Heat jitter",
        min = 0.0,
        max = 3000.0,
        default = 120.0,
        hard_min = 0.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub temperature_jitter: f32,

    #[slider(
        label = "Holds heat",
        min = 50.0,
        max = 10000.0,
        default = 750.0,
        hard_min = 50.0,
        hard_max = 10000.0,
        unit = Raw
    )]
    pub specific_heat: f32,

    #[slider(
        label = "Glow strength",
        min = 0.01,
        max = 1.0,
        default = 0.85,
        hard_min = 0.01,
        hard_max = 1.0,
        unit = Raw
    )]
    pub glow_emissivity: f32,

    #[slider(
        label = "Split chance",
        min = 0.0,
        max = 1.0,
        default = 0.3,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub split_chance: f32,

    #[slider(
        label = "Split pieces",
        min = 1.0,
        max = 64.0,
        default = 4.0,
        hard_min = 1.0,
        hard_max = 64.0,
        unit = Raw
    )]
    pub split_branches: f32,

    #[slider(
        label = "Split speed",
        min = 0.0,
        max = 6000.0,
        default = 3000.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub branch_speed: f32,

    #[slider(
        label = "Split heat",
        min = 0.0,
        max = 3000.0,
        default = 200.0,
        hard_min = 0.0,
        hard_max = 3000.0,
        unit = Raw
    )]
    pub split_heat: f32,

    #[counter(
        label = "Repeat splits",
        min = 0,
        max = 4,
        default = 2,
        hard_min = 0,
        hard_max = 4,
        unit = Raw
    )]
    pub split_generations: i32,

    #[slider(
        label = "Shed grain rate",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100_000.0,
        unit = Raw
    )]
    pub trail_grain_rate: f32,

    #[slider(
        label = "Shed grain speed",
        min = 0.0,
        max = 600.0,
        default = 300.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub trail_grain_speed: f32,

    #[slider(
        label = "Shed grain size",
        min = 0.01,
        max = 1.0,
        default = 0.4,
        hard_min = 0.01,
        hard_max = 1.0,
        unit = Raw
    )]
    pub trail_grain_size: f32,

    #[slider(
        label = "Shed grain carry",
        min = 0.0,
        max = 1.0,
        default = 0.1,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub trail_grain_inherit: f32,

    #[slider(
        label = "Shed grain burn",
        min = 0.0,
        max = 2.0,
        default = 0.15,
        hard_min = 0.0,
        hard_max = 30.0,
        unit = Seconds
    )]
    pub trail_grain_burn: f32,

    #[slider(label = "Shed grain life", min = 0.0, max = 10.0, default = 0.0, hard_min = 0.0, unit = Seconds)]
    pub trail_grain_life: f32,

    #[counter(
        label = "Ribbon length",
        min = 0,
        max = 16,
        default = 0,
        hard_min = 0,
        hard_max = 32,
        unit = Frames
    )]
    pub ribbon_length: i32,
    #[toggle(label = "Use seconds", default = false)]
    pub ribbon_seconds: bool,
    #[slider(
        label = "Ribbon duration",
        min = 0.0,
        max = 10.0,
        default = 2.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub ribbon_duration: f32,

    #[slider(
        label = "Ribbon brightness",
        min = 0.0,
        max = 200.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 2000.0,
        unit = Percent
    )]
    pub ribbon_brightness: f32,

    #[slider(
        label = "Ribbon width",
        min = 5.0,
        max = 300.0,
        default = 100.0,
        hard_min = 5.0,
        hard_max = 2000.0,
        unit = Percent
    )]
    pub ribbon_breadth: f32,

    #[slider(
        label = "Ribbon narrowing",
        min = 0.0,
        max = 3.0,
        default = 1.2,
        hard_min = 0.0,
        hard_max = 6.0,
        unit = Raw
    )]
    pub ribbon_narrowing: f32,

    #[slider(
        label = "Patchy fade",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub ragged_fade: f32,

    #[slider(
        label = "Fade patch size",
        min = 0.0,
        max = 1000.0,
        default = 240.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub ragged_fade_size: f32,

    #[slider(
        label = "Patchy fade start",
        min = 0.0,
        max = 95.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 95.0,
        unit = Percent
    )]
    pub ragged_fade_start: f32,
}

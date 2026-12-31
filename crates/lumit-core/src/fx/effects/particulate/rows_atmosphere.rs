use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalAtmosphere {
    #[choice(label = "Air", options = ["Simple", "Simulated"], default = 0)]
    pub atmosphere_model: u32,

    #[slider(
        label = "Lift",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub atmosphere_lift: f32,

    #[slider(
        label = "Stir",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub atmosphere_stir: f32,

    #[slider(
        label = "Calm",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub atmosphere_calm: f32,

    #[slider(
        label = "Particles affect air",
        min = 0.0,
        max = 300.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub atmosphere_coupling: f32,

    #[slider(
        label = "Air swirl size",
        min = 10.0,
        max = 400.0,
        default = 100.0,
        hard_min = 5.0,
        hard_max = 2000.0,
        unit = Percent
    )]
    pub atmosphere_swirl_size: f32,

    #[choice(label = "Air detail", options = ["Low", "Medium", "High", "Very high", "Custom"], default = 4)]
    pub atmosphere_detail: u32,

    #[counter(
        label = "Grid size",
        min = 16,
        max = 256,
        default = 96,
        hard_min = 16,
        hard_max = 320,
        unit = Raw
    )]
    pub atmosphere_cells: i32,

    #[choice(label = "Accuracy", options = ["Fast", "Exact"], default = 0)]
    pub atmosphere_solve: u32,

    #[slider(
        label = "Air step rate",
        min = 10.0,
        max = 480.0,
        default = 60.0,
        hard_min = 10.0,
        hard_max = 480.0,
        unit = Raw
    )]
    pub atmosphere_step_rate: f32,

    #[toggle(label = "Fit air box", default = true)]
    pub atmosphere_fit: bool,

    #[toggle(label = "Air follows emitter", default = false)]
    pub atmosphere_follow: bool,

    #[slider(
        label = "Air width",
        min = 1.0,
        max = 6000.0,
        default = 2400.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_width: f32,

    #[slider(
        label = "Air height",
        min = 1.0,
        max = 6000.0,
        default = 2400.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_height: f32,

    #[slider(
        label = "Air depth",
        min = 1.0,
        max = 6000.0,
        default = 2400.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_depth: f32,

    #[slider(
        label = "Air offset x",
        min = -3000.0,
        max = 3000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_offset_x: f32,

    #[slider(
        label = "Air offset y",
        min = -3000.0,
        max = 3000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_offset_y: f32,

    #[slider(
        label = "Air offset z",
        min = -3000.0,
        max = 3000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_offset_z: f32,

    #[slider(
        label = "Small swirls",
        min = 0.0,
        max = 6.0,
        default = 0.35,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub atmosphere_swirl: f32,

    #[slider(
        label = "Churn",
        min = 0.0,
        max = 6000.0,
        default = 900.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_churn: f32,

    #[slider(
        label = "Churn size",
        min = 1.0,
        max = 600.0,
        default = 210.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_churn_size: f32,

    #[slider(
        label = "Churn fade",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub atmosphere_churn_fade: f32,

    #[slider(
        label = "Fine detail",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub atmosphere_fine_detail: f32,

    #[slider(
        label = "Fine detail size",
        min = 1.0,
        max = 100.0,
        default = 30.0,
        hard_min = 1.0,
        hard_max = 100_000.0,
        unit = Px
    )]
    pub atmosphere_fine_detail_size: f32,

    #[slider(
        label = "Air settles",
        min = 0.0,
        max = 5.0,
        default = 0.05,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub atmosphere_damping: f32,

    #[slider(
        label = "Air cools",
        min = 0.0,
        max = 5.0,
        default = 0.4,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub atmosphere_cooling: f32,

    #[slider(
        label = "Heat source",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub atmosphere_heat_source: f32,

    #[slider(
        label = "Heat source size",
        min = 1.0,
        max = 500.0,
        default = 120.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_heat_source_size: f32,

    #[slider(
        label = "Heat source flicker",
        min = 0.0,
        max = 2.0,
        default = 0.6,
        hard_min = 0.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub atmosphere_source_flicker: f32,

    #[slider(
        label = "Hot air lift",
        min = 0.0,
        max = 30.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub atmosphere_buoyancy: f32,

    #[choice(label = "Heat rises", options = ["Up", "With the emitter"], default = 0)]
    pub atmosphere_heat_rises: u32,

    #[slider(
        label = "Blast",
        min = 0.0,
        max = 9000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_blast: f32,

    #[slider(
        label = "Blast radius",
        min = 1.0,
        max = 1000.0,
        default = 300.0,
        hard_min = 1.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub atmosphere_blast_radius: f32,

    #[slider(
        label = "Blast time",
        min = 0.01,
        max = 1.0,
        default = 0.15,
        hard_min = 0.01,
        hard_max = 10.0,
        unit = Seconds
    )]
    pub atmosphere_blast_time: f32,

    #[slider(
        label = "Emitter drags air",
        min = 0.0,
        max = 20.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub atmosphere_trail: f32,

    #[slider(
        label = "Particles push air",
        min = 0.0,
        max = 10.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub atmosphere_push: f32,

    #[slider(
        label = "Particles warm air",
        min = 0.0,
        max = 10.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub atmosphere_heat: f32,

    #[slider(
        label = "Forces move air",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub atmosphere_forces: f32,

    #[slider(
        label = "Layers move air",
        min = 0.0,
        max = 10.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub atmosphere_obstacles: f32,

    #[toggle(label = "Shared air", default = false)]
    pub atmosphere_shared: bool,

    #[choice(label = "Show flow", options = ["Off", "With particles", "Flow alone"], default = 0)]
    pub show_flow: u32,

    #[slider(
        label = "Flow length",
        min = 0.02,
        max = 2.0,
        default = 0.3,
        hard_min = 0.02,
        hard_max = 5.0,
        unit = Seconds
    )]
    pub flow_length: f32,

    #[slider(
        label = "Flow lines",
        min = 10.0,
        max = 400.0,
        default = 100.0,
        hard_min = 10.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub flow_lines: f32,
}

pub const ATMOSPHERE_ROWS: &[&str] = &[
    "atmosphere_model",
    "atmosphere_lift",
    "atmosphere_stir",
    "atmosphere_calm",
    "atmosphere_coupling",
    "atmosphere_swirl_size",
    "atmosphere_detail",
    "atmosphere_cells",
    "atmosphere_solve",
    "atmosphere_step_rate",
    "atmosphere_fit",
    "atmosphere_follow",
    "atmosphere_width",
    "atmosphere_height",
    "atmosphere_depth",
    "atmosphere_offset_x",
    "atmosphere_offset_y",
    "atmosphere_offset_z",
    "atmosphere_swirl",
    "atmosphere_churn",
    "atmosphere_churn_size",
    "atmosphere_churn_fade",
    "atmosphere_fine_detail",
    "atmosphere_fine_detail_size",
    "atmosphere_damping",
    "atmosphere_cooling",
    "atmosphere_heat_source",
    "atmosphere_heat_source_size",
    "atmosphere_source_flicker",
    "atmosphere_buoyancy",
    "atmosphere_heat_rises",
    "atmosphere_blast",
    "atmosphere_blast_radius",
    "atmosphere_blast_time",
    "atmosphere_trail",
    "atmosphere_push",
    "atmosphere_heat",
    "atmosphere_forces",
    "atmosphere_obstacles",
    "atmosphere_shared",
    "show_flow",
    "flow_length",
    "flow_lines",
];

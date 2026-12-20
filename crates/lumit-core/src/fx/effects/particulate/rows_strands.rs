use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct Strands {
    #[layer(label = "Path layer")]
    pub motion_path_layer: bool,
    #[layer(label = "Hug surface")]
    pub hug_surface: bool,
    #[slider(label="Height",min=0.0,max=200.0,hard_min=-100000.0,hard_max=100000.0,default=10.0,unit=Px)]
    pub path_height: f32,
    #[toggle(label = "Follow path", default = false)]
    pub follow_path: bool,
    #[counter(label = "Strands", min = 0, max = 256, hard_min = 0, hard_max = 4096, default = 0, unit = Raw)]
    pub strand_count: i32,
    #[slider(label = "Bundle radius", min = 0.0, max = 200.0, hard_min = 0.0, hard_max = 100000.0, default = 20.0, unit = Px)]
    pub strand_radius: f32,
    #[slider(label = "Twist", min = -8.0, max = 8.0, hard_min = -100.0, hard_max = 100.0, default = 0.0, unit = Raw)]
    pub strand_twist: f32,
    #[slider(label = "Turn", min = -4.0, max = 4.0, hard_min = -100.0, hard_max = 100.0, default = 0.0, unit = Raw)]
    pub strand_turn: f32,
    #[slider(label = "Spread", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 100.0, unit = Percent)]
    pub strand_spread: f32,
    #[slider(label = "Width", min = 0.0, max = 20.0, hard_min = 0.0, hard_max = 2000.0, default = 2.0, unit = Px)]
    pub strand_width: f32,
    #[slider(label = "Taper in", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 0.0, unit = Percent)]
    pub strand_taper_in: f32,
    #[slider(label = "Taper out", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 0.0, unit = Percent)]
    pub strand_taper_out: f32,
    #[slider(label = "Trim start", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 0.0, unit = Percent)]
    pub strand_start: f32,
    #[slider(label = "Trim end", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 100.0, unit = Percent)]
    pub strand_end: f32,
    #[slider(label = "Trim offset", min = -100.0, max = 100.0, hard_min = -100000.0, hard_max = 100000.0, default = 0.0, unit = Percent)]
    pub strand_offset: f32,
    #[slider(label = "Trim spread", min = 0.0, max = 100.0, hard_min = 0.0, hard_max = 100.0, default = 0.0, unit = Percent)]
    pub strand_stagger: f32,
    #[slider(label = "Brightness", min = 0.0, max = 10.0, hard_min = 0.0, hard_max = 10000.0, default = 1.0, unit = Raw)]
    pub strand_brightness: f32,
    #[counter(label = "Seed", min = 0, max = 1000, hard_min = 0, hard_max = 100000, default = 1, unit = Raw)]
    pub strand_seed: i32,
    #[colour(label = "Start colour", default = [0.2, 1.0, 0.7, 1.0], max = 4.0)]
    pub strand_start_colour: [f32; 4],
    #[colour(label = "End colour", default = [0.12, 0.4, 1.0, 1.0], max = 4.0)]
    pub strand_end_colour: [f32; 4],
}

pub const ROWS: &[&str] = &[
    "strand_count",
    "strand_radius",
    "strand_twist",
    "strand_turn",
    "strand_spread",
    "strand_width",
    "strand_taper_in",
    "strand_taper_out",
    "strand_start",
    "strand_end",
    "strand_offset",
    "strand_stagger",
    "strand_brightness",
    "strand_seed",
    "strand_start_colour",
    "strand_end_colour",
];

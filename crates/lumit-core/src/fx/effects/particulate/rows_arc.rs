use lumit_fx_macros::Rows;

use crate::fx::phys::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalArc {
    #[choice(
        label = "Arc",
        options = ["Off", "Steady", "Strike", "Crackle"],
        default = 0
    )]
    pub arc: u32,

    #[slider(
        label = "Arc brightness",
        min = -10.0,
        max = 10.0,
        default = 0.0,
        hard_min = -20.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub arc_brightness: f32,

    #[slider(
        label = "Core heat",
        min = 2000.0,
        max = 40000.0,
        default = 9000.0,
        hard_min = 2000.0,
        hard_max = 40000.0,
        unit = Raw
    )]
    pub arc_temperature: f32,

    #[slider(
        label = "Core width",
        min = 0.0,
        max = 20.0,
        default = 2.4,
        hard_min = 0.0,
        hard_max = 10_000.0,
        unit = Px
    )]
    pub arc_core_width: f32,

    #[slider(
        label = "Arc glow width",
        min = 1.0,
        max = 10.0,
        default = 2.5,
        hard_min = 1.0,
        hard_max = 200.0,
        unit = Raw
    )]
    pub arc_glow_width: f32,

    #[slider(
        label = "Arc glow brightness",
        min = 0.0,
        max = 4.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub arc_glow_light: f32,

    #[colour(label = "Arc glow colour", default = [0.5, 0.35, 1.0, 1.0], max = 1.0)]
    pub arc_glow_colour: [f32; 4],

    #[counter(
        label = "Strands",
        min = 1,
        max = 16,
        default = 1,
        hard_min = 1,
        hard_max = 64,
        unit = Raw
    )]
    pub arc_strands: i32,

    #[slider(
        label = "Tip wander",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub arc_tip_spread: f32,

    #[slider(
        label = "Bend",
        min = 0.0,
        max = 4.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub arc_bend: f32,

    #[slider(
        label = "Arc jaggedness",
        min = 0.0,
        max = 4.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 4.0,
        unit = Raw
    )]
    pub arc_roughness: f32,

    #[counter(
        label = "Arc points",
        min = 8,
        max = 160,
        default = 40,
        hard_min = 8,
        hard_max = 160,
        unit = Raw
    )]
    pub arc_points: i32,

    #[slider(
        label = "Branching",
        min = 0.0,
        max = 100.0,
        default = 40.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub arc_branching: f32,

    #[counter(
        label = "Branches",
        min = 0,
        max = 16,
        default = 6,
        hard_min = 0,
        hard_max = 64,
        unit = Raw
    )]
    pub arc_branches: i32,

    #[counter(
        label = "Sub-branches",
        min = 0,
        max = 8,
        default = 1,
        hard_min = 0,
        hard_max = 8,
        unit = Raw
    )]
    pub arc_sub_branches: i32,

    #[slider(
        label = "Branch angle",
        min = 0.0,
        max = 180.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 180.0,
        unit = Degrees
    )]
    pub arc_branch_angle: f32,

    #[slider(
        label = "Branch length",
        min = 0.0,
        max = 100.0,
        default = 35.0,
        hard_min = 0.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub arc_branch_length: f32,

    #[slider(
        label = "Branch width",
        min = 0.0,
        max = 2.0,
        default = 0.6,
        hard_min = 0.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub arc_branch_width: f32,

    #[slider(
        label = "Branch glow",
        min = 0.0,
        max = 2.0,
        default = 0.08,
        hard_min = 0.0,
        hard_max = 2.0,
        unit = Raw
    )]
    pub arc_branch_glow: f32,

    #[slider(
        label = "Writhe speed",
        min = 0.0,
        max = 5.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub arc_pace: f32,

    #[slider(
        label = "Flicker",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub arc_shimmer: f32,

    #[slider(
        label = "Arc climb",
        min = 0.0,
        max = 1000.0,
        default = 180.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub arc_rise: f32,

    #[slider(
        label = "Pulse rate",
        min = 0.0,
        max = 120.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub arc_mains_hum: f32,

    #[slider(
        label = "Strike rate",
        min = 0.0,
        max = 20.0,
        default = 4.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub arc_strike_rate: f32,

    #[counter(
        label = "Flashes per strike",
        min = 1,
        max = 16,
        default = 4,
        hard_min = 1,
        hard_max = 16,
        unit = Raw
    )]
    pub arc_restrikes: i32,

    #[slider(
        label = "Lead-in",
        min = 0.0,
        max = 1.0,
        default = 0.12,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Seconds
    )]
    pub arc_lead_in: f32,

    #[slider(
        label = "Afterglow",
        min = 0.001,
        max = 0.5,
        default = 0.06,
        hard_min = 0.001,
        hard_max = 2.0,
        unit = Seconds
    )]
    pub arc_glow_after: f32,

    #[slider(
        label = "Crackle jitter",
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub arc_variation: f32,

    #[slider(
        label = "Arc motion blur",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 400.0,
        unit = Percent
    )]
    pub arc_motion_blur: f32,

    #[slider(
        label = "Drift x",
        min = -1000.0,
        max = 1000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub arc_drift_x: f32,

    #[slider(
        label = "Drift y",
        min = -1000.0,
        max = 1000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub arc_drift_y: f32,

    #[slider(
        label = "Drift z",
        min = -1000.0,
        max = 1000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub arc_drift_z: f32,

    #[slider(
        label = "Ends move apart",
        min = -200.0,
        max = 200.0,
        default = 0.0,
        hard_min = -100_000.0,
        hard_max = 100_000.0,
        unit = Px
    )]
    pub arc_opening: f32,

    #[slider(
        label = "Motion repeats every",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Seconds
    )]
    pub arc_cycle: f32,
}

impl PhysicalArc {
    pub fn apply(&self, s: &mut Settings, metres: impl Fn(f32) -> f32) {
        s.bolt_kind = self.arc.min(3);
        s.bolt_brightness = self.arc_brightness;
        s.bolt_kelvin = self.arc_temperature;
        s.bolt_core = metres(self.arc_core_width);
        s.bolt_glow_width = self.arc_glow_width;
        s.bolt_glow_light = self.arc_glow_light;
        s.bolt_glow_colour = [
            self.arc_glow_colour[0],
            self.arc_glow_colour[1],
            self.arc_glow_colour[2],
        ];
        s.bolt_branching = self.arc_branching / 100.0;
        s.bolt_branch_light = self.arc_branch_glow;
        s.bolt_roughness = self.arc_roughness;
        s.bolt_points = self.arc_points;
        s.bolt_bend = self.arc_bend;
        s.bolt_count = self.arc_strands;
        s.bolt_end_spread = metres(self.arc_tip_spread);
        s.bolt_branches = self.arc_branches;
        s.bolt_twigs = self.arc_sub_branches;
        s.bolt_branch_angle = self.arc_branch_angle;
        s.bolt_branch_length = self.arc_branch_length / 100.0;
        s.bolt_branch_width = self.arc_branch_width;
        s.bolt_pace = self.arc_pace;
        s.bolt_flicker = self.arc_shimmer / 100.0;
        s.bolt_rise = metres(self.arc_rise);
        s.bolt_mains_hum = self.arc_mains_hum;
        s.bolt_strike_rate = self.arc_strike_rate;
        s.bolt_strokes = self.arc_restrikes;
        s.bolt_lead_in = self.arc_lead_in;
        s.bolt_afterglow = self.arc_glow_after;
        s.bolt_variation = self.arc_variation / 100.0;
        s.bolt_blur = self.arc_motion_blur / 100.0;
        s.bolt_drift = [
            metres(self.arc_drift_x),
            -metres(self.arc_drift_y),
            -metres(self.arc_drift_z),
        ];
        s.line_opening = metres(self.arc_opening);
        s.path_loop = self.arc_cycle;
    }
}

pub const ARC_ROWS: &[&str] = &[
    "arc",
    "arc_brightness",
    "arc_temperature",
    "arc_core_width",
    "arc_glow_width",
    "arc_glow_light",
    "arc_glow_colour",
    "arc_strands",
    "arc_tip_spread",
    "arc_bend",
    "arc_roughness",
    "arc_points",
    "arc_branching",
    "arc_branches",
    "arc_sub_branches",
    "arc_branch_angle",
    "arc_branch_length",
    "arc_branch_width",
    "arc_branch_glow",
    "arc_pace",
    "arc_shimmer",
    "arc_rise",
    "arc_mains_hum",
    "arc_strike_rate",
    "arc_restrikes",
    "arc_lead_in",
    "arc_glow_after",
    "arc_variation",
    "arc_motion_blur",
    "arc_drift_x",
    "arc_drift_y",
    "arc_drift_z",
    "arc_opening",
    "arc_cycle",
];

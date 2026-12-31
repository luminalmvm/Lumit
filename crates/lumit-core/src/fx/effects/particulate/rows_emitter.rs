use crate::fx::phys::emit_plan::GRID;
use crate::fx::phys::settings::Settings;
use lumit_fx_macros::Rows;

pub const SHAPES: &[&str] = &[
    "Point",
    "Circle",
    "Box",
    "Sphere",
    "Line",
    "Layer",
    "Shot",
    "Mask path",
    "Whole view",
    "Grid",
];

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalEmitter {
    #[choice(label = "Shape", options = *SHAPES, default = 0)]
    pub emitter_shape: u32,

    #[slider(
        label = "Position x",
        min = 0.0,
        max = 3840.0,
        default = 960.0,
        unit = Px
    )]
    pub emitter_position_x: f32,

    #[slider(
        label = "Position y",
        min = 0.0,
        max = 2160.0,
        default = 540.0,
        unit = Px
    )]
    pub emitter_position_y: f32,

    #[slider(
        label = "Position z",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        unit = Px
    )]
    pub emitter_position_z: f32,

    #[slider(
        label = "Emitter size",
        min = 0.0,
        max = 2000.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_size: f32,

    #[slider(
        label = "Circle width",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub ellipse_width: f32,

    #[slider(
        label = "Circle height",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub ellipse_height: f32,

    #[slider(
        label = "Box width",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub box_width: f32,

    #[slider(
        label = "Box height",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub box_height: f32,

    #[slider(
        label = "Box depth",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub box_depth: f32,

    #[slider(
        label = "Soft edges",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub box_soft: f32,

    #[slider(
        label = "Emitter depth",
        min = 0.0,
        max = 2000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_depth: f32,

    #[dial(label = "Emitter angle", default = 0.0)]
    pub emitter_turn: f32,

    #[toggle(label = "Filled", default = false)]
    pub emitter_filled: bool,

    #[toggle(label = "Box outline", default = false)]
    pub box_outline: bool,

    #[toggle(label = "Layer sets density", default = false)]
    pub emitter_density: bool,

    #[slider(
        label = "Birth rate",
        min = 0.0,
        max = 50_000.0,
        default = 5000.0,
        hard_min = 0.0,
        hard_max = 10_000_000_000.0,
        unit = Raw
    )]
    pub physical_rate: f32,

    #[counter(
        label = "Max particles",
        min = 1000,
        max = 10_000_000,
        default = 1_000_000,
        hard_min = 1000,
        hard_max = 50_000_000,
        unit = Raw
    )]
    pub physical_max_particles: i32,

    #[dial(label = "Direction", default = 0.0)]
    pub emitter_direction: f32,

    #[dial(label = "Tilt", default = 0.0)]
    pub emitter_tilt: f32,

    #[slider(
        label = "Spread",
        min = 0.0,
        max = 180.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 180.0,
        unit = Degrees
    )]
    pub launch_spread: f32,

    #[slider(
        label = "Fan depth",
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Percent
    )]
    pub fan_depth: f32,

    #[slider(
        label = "Speed",
        min = 0.0,
        max = 5000.0,
        default = 360.0,
        hard_min = 0.0,
        hard_max = 10_000_000.0,
        unit = Px
    )]
    pub particle_speed: f32,

    #[slider(
        label = "Speed jitter",
        min = 0.0,
        max = 100.0,
        default = 80.0,
        hard_min = 0.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub particle_speed_jitter: f32,

    #[slider(label = "Target x", min = 0.0, max = 3840.0, default = 1560.0, unit = Px)]
    pub target_x: f32,

    #[slider(label = "Target y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub target_y: f32,

    #[slider(label = "Target z", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub target_z: f32,

    #[counter(
        label = "Columns",
        min = 1,
        max = 100,
        default = 10,
        hard_min = 1,
        hard_max = 1000,
        unit = Raw
    )]
    pub grid_columns: i32,

    #[counter(
        label = "Rows",
        min = 1,
        max = 100,
        default = 6,
        hard_min = 1,
        hard_max = 1000,
        unit = Raw
    )]
    pub grid_rows: i32,

    #[counter(
        label = "Planes",
        min = 1,
        max = 100,
        default = 1,
        hard_min = 1,
        hard_max = 1000,
        unit = Raw
    )]
    pub grid_planes: i32,

    #[slider(
        label = "Spacing x",
        min = 0.0,
        max = 1000.0,
        default = 120.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub grid_spacing_x: f32,

    #[slider(
        label = "Spacing y",
        min = 0.0,
        max = 1000.0,
        default = 120.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub grid_spacing_y: f32,

    #[slider(
        label = "Spacing z",
        min = 0.0,
        max = 1000.0,
        default = 120.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub grid_spacing_z: f32,

    #[toggle(label = "Burst on every point", default = true)]
    pub grid_full: bool,

    #[slider(
        label = "Start",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = -10000.0,
        hard_max = 10000.0,
        unit = Seconds
    )]
    pub begin_at: f32,

    #[slider(
        label = "Duration",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100_000.0,
        unit = Seconds
    )]
    pub duration: f32,

    #[slider(
        label = "Warm-up",
        min = 0.0,
        max = 10.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 60.0,
        unit = Seconds
    )]
    pub warm_up: f32,

    #[choice(label = "Burst", options = *crate::fx::points::Burst::OPTIONS, default = 0)]
    pub burst_mode: u32,

    #[slider(
        label = "Burst count",
        min = 0.0,
        max = 1000.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Raw
    )]
    pub emit_burst_count: f32,

    #[slider(
        label = "Burst interval",
        min = 1.0,
        max = 120.0,
        default = 24.0,
        hard_min = 1.0,
        unit = Frames
    )]
    pub emit_burst_interval: f32,

    #[slider(label = "Trigger", min = 0.0, max = 1.0, default = 0.0, unit = Raw)]
    pub emit_trigger: f32,

    #[slider(
        label = "Emitter speed x",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_speed_x: f32,

    #[slider(
        label = "Emitter speed y",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_speed_y: f32,

    #[slider(
        label = "Emitter speed z",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        hard_min = -1_000_000.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_speed_z: f32,

    #[slider(
        label = "Emitter orbit radius",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub emitter_orbit_radius: f32,

    #[slider(
        label = "Emitter orbit frequency",
        min = -5.0,
        max = 5.0,
        default = 0.0,
        hard_min = -100.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub emitter_orbit_speed: f32,

    #[slider(
        label = "Carry emitter motion",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 300.0,
        unit = Percent
    )]
    pub inherit_motion: f32,
    #[toggle(label = "Converge", default = false)]
    pub converge_on: bool,

    #[slider(
        label = "Fly-in distance",
        min = 0.0,
        max = 2000.0,
        default = 900.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub converge_distance: f32,

    #[slider(
        label = "Spiral",
        min = -3.0,
        max = 3.0,
        default = 0.0,
        hard_min = -10.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub converge_spiral: f32,

    #[slider(
        label = "Orbit turns",
        min = -20.0,
        max = 20.0,
        default = 0.0,
        hard_min = -20.0,
        hard_max = 20.0,
        unit = Raw
    )]
    pub converge_orbit_turns: f32,

    #[slider(
        label = "Orbit start width",
        min = 0.0,
        max = 500.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 500.0,
        unit = Percent
    )]
    pub converge_orbit_start: f32,

    #[slider(
        label = "Orbit turns jitter",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub converge_orbit_jitter: f32,

    #[slider(
        label = "Converge wander",
        min = 0.0,
        max = 1000.0,
        default = 0.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub converge_orbit_turbulence: f32,

    #[slider(
        label = "Arrive in sheets",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub converge_sheets: f32,

    #[slider(
        label = "Sheet size",
        min = 0.0,
        max = 1000.0,
        default = 240.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub converge_sheet_size: f32,

    #[slider(
        label = "Patchy birth",
        min = 0.0,
        max = 0.98,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 0.98,
        unit = Raw
    )]
    pub ragged_emission: f32,

    #[slider(
        label = "Birth patch size",
        min = 0.0,
        max = 1000.0,
        default = 180.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub ragged_size: f32,

    #[toggle(label = "Births in lines", default = false)]
    pub ragged_lines: bool,

    #[slider(
        label = "Birth patch drift",
        min = 0.0,
        max = 10.0,
        default = 0.15,
        hard_min = 0.0,
        hard_max = 10.0,
        unit = Raw
    )]
    pub ragged_drift: f32,

    #[slider(
        label = "Speed spikes",
        min = 0.0,
        max = 3.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 3.0,
        unit = Raw
    )]
    pub speed_fans: f32,

    #[slider(
        label = "Spike count",
        min = 0.2,
        max = 30.0,
        default = 3.0,
        hard_min = 0.2,
        hard_max = 30.0,
        unit = Raw
    )]
    pub speed_fan_count: f32,
}

impl PhysicalEmitter {
    fn grid_points(&self) -> [u32; 3] {
        [self.grid_columns, self.grid_rows, self.grid_planes].map(|n| n.clamp(1, 1000) as u32)
    }

    #[must_use]
    pub fn burst_size(&self) -> f32 {
        if self.emitter_shape == GRID && self.grid_full {
            self.grid_points().iter().product::<u32>() as f32
        } else {
            self.emit_burst_count
        }
    }

    pub fn apply(&self, s: &mut Settings, metres: impl Fn(f32) -> f32) {
        let shape = self.emitter_shape;
        if shape == 1 || shape == 2 || shape == GRID {
            s.shape_turn = -self.emitter_turn.to_radians();
        }
        if shape <= 1 {
            s.shape_depth = metres(self.emitter_depth).max(0.0);
        }
        if shape == 1 {
            s.shape_squash =
                [self.ellipse_width, self.ellipse_height].map(|v| (v / 100.0).clamp(0.0, 1.0));
        }
        s.shape_fill = match shape {
            1 | 3 if self.emitter_filled => 1,
            2 if self.box_outline => 2,
            GRID => 3,
            _ => 0,
        };
        if shape == GRID {
            let points = self.grid_points();
            let spacing = [
                self.grid_spacing_x,
                self.grid_spacing_y,
                self.grid_spacing_z,
            ];
            s.grid_points = points;
            s.box_extent =
                std::array::from_fn(|k| metres(spacing[k]).max(0.0) * (points[k] - 1) as f32);
            s.circle_radius = s.box_extent.iter().fold(0.001, |r, v| (v * 0.5).max(r));
        }
        s.shape_density = u32::from(self.emitter_density && shape != 5);
        if shape != 5 {
            s.layer_shown = 0;
        }
    }
}

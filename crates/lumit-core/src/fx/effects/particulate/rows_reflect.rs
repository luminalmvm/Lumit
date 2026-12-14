use lumit_fx_macros::Rows;

use crate::fx::phys::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct PhysicalReflect {
    #[toggle(label = "Reflections", default = false)]
    pub reflections: bool,

    #[choice(
        label = "Reflect in",
        options = ["Floor and layers", "Floor only", "Layers only"],
        default = 0
    )]
    pub reflect_in: u32,

    #[slider(
        label = "Reflection strength",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub reflection_strength: f32,

    #[slider(
        label = "Shallow-angle boost",
        min = 0.0,
        max = 100.0,
        default = 80.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub fresnel: f32,

    #[slider(
        label = "Reflection reach",
        min = 0.0,
        max = 3000.0,
        default = 900.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Px
    )]
    pub reflection_falloff: f32,

    #[slider(
        label = "Soft reflections",
        min = 0.0,
        max = 100.0,
        default = 10.0,
        hard_min = 0.0,
        hard_max = 200.0,
        unit = Percent
    )]
    pub mirror_blur: f32,

    #[slider(
        label = "Streaked reflections",
        min = 0.0,
        max = 3.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 3.0,
        unit = Raw
    )]
    pub mirror_streaks: f32,

    #[slider(
        label = "Hazy reflections",
        min = 0.0,
        max = 1.0,
        default = 0.5,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub mirror_haze: f32,

    #[choice(
        label = "Surface",
        options = [
            "None",
            "Damp slab",
            "Rain-soaked road",
            "Dry slab",
            "Glossy floor",
            "Tiled floor"
        ],
        default = 0
    )]
    pub surface: u32,

    #[slider(
        label = "Puddles",
        min = 0.0,
        max = 100.0,
        default = 30.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub puddles: f32,

    #[slider(
        label = "Surface size",
        min = 60.0,
        max = 6000.0,
        default = 900.0,
        hard_min = 1.0,
        hard_max = 6_000_000.0,
        unit = Px
    )]
    pub surface_size: f32,

    #[choice(
        label = "Surface affects",
        options = ["Sharpness", "Sharpness and strength"],
        default = 0
    )]
    pub surface_sets: u32,

    #[toggle(label = "Invert surface", default = false)]
    pub invert_surface: bool,

    #[slider(
        label = "Surface black",
        min = 0.0,
        max = 1.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub surface_black: f32,

    #[slider(
        label = "Surface white",
        min = 0.0,
        max = 1.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub surface_white: f32,

    #[slider(
        label = "Surface in glow",
        min = 0.0,
        max = 1.0,
        default = 1.0,
        hard_min = 0.0,
        hard_max = 1.0,
        unit = Raw
    )]
    pub surface_in_floor_glow: f32,
}

pub const REFLECT_ROWS: &[&str] = &[
    "reflections",
    "reflect_in",
    "reflection_strength",
    "fresnel",
    "reflection_falloff",
    "mirror_blur",
    "mirror_streaks",
    "mirror_haze",
    "surface",
    "puddles",
    "surface_size",
    "surface_sets",
    "invert_surface",
    "surface_black",
    "surface_white",
    "surface_in_floor_glow",
];

impl PhysicalReflect {
    pub fn apply(&self, s: &mut Settings, metres: impl Fn(f32) -> f32) {
        s.mirror_on = u32::from(self.reflections);
        s.mirror_in = self.reflect_in.min(2) as i32;
        s.mirror_strength = self.reflection_strength / 100.0;
        s.mirror_fresnel = self.fresnel / 100.0;
        s.mirror_falloff = metres(self.reflection_falloff);
        s.mirror_blur = self.mirror_blur / 100.0;
        s.mirror_streaks = self.mirror_streaks;
        s.mirror_haze = self.mirror_haze;
        s.surface = self.surface.min(5);
        s.surface_puddles = self.puddles / 100.0;
        s.surface_size = metres(self.surface_size);
        s.surface_sets = self.surface_sets.min(1) as i32;
        s.surface_invert = u32::from(self.invert_surface);
        s.surface_black = self.surface_black;
        s.surface_white = self.surface_white;
        s.surface_in_floor_glow = self.surface_in_floor_glow;
    }
}

use super::settings::{FREE, HEAT, LIT};

pub const OPTIONS: &[&str] = &["Light", "Sparks", "Embers", "Wisp", "Dust"];

pub const LIGHT: u32 = 0;
pub const SPARKS: u32 = 1;
pub const EMBERS: u32 = 2;
pub const WISP: u32 = 3;
pub const DUST: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    pub density: f32,
    pub grain_mm: f32,
    pub specific_heat: f32,
    pub emissivity: f32,
    pub kelvin_jitter: f32,
    pub burn_secs: f32,
    pub burn_jitter: f32,
    pub burn_out_kelvin: f32,
    pub split_chance: f32,
    pub split_count: f32,
    pub ember_share: f32,
    pub glint: f32,
    pub burn_kelvin: f32,
    pub ev_offset: f32,
    pub ref_area: f32,
}

const GLOWING: Material = Material {
    density: 1000.0,
    grain_mm: 0.1,
    specific_heat: 750.0,
    emissivity: 0.85,
    kelvin_jitter: 0.0,
    burn_secs: 0.0,
    burn_jitter: 0.4,
    burn_out_kelvin: 300.0,
    split_chance: 0.0,
    split_count: 4.0,
    ember_share: 0.0,
    glint: 0.0,
    burn_kelvin: 2200.0,
    ev_offset: 0.0,
    ref_area: 1.0,
};

pub const TABLE: [Material; 6] = [
    GLOWING,
    Material {
        density: 7000.0,
        grain_mm: 0.15,
        kelvin_jitter: 120.0,
        burn_secs: 0.35,
        burn_out_kelvin: 700.0,
        split_chance: 0.3,
        ev_offset: -3.5,
        ref_area: 0.0081,
        ..GLOWING
    },
    Material {
        density: 150.0,
        grain_mm: 0.8,
        specific_heat: 1500.0,
        emissivity: 0.9,
        kelvin_jitter: 120.0,
        burn_secs: 1.2,
        burn_jitter: 0.8,
        burn_out_kelvin: 700.0,
        split_chance: 0.04,
        split_count: 3.0,
        glint: 0.7,
        burn_kelvin: 1200.0,
        ev_offset: 2.0,
        ref_area: 0.2304,
        ..GLOWING
    },
    Material {
        density: 5.0,
        ..GLOWING
    },
    Material {
        grain_mm: 0.05,
        ev_offset: 2.4,
        ref_area: 0.0009,
        ..GLOWING
    },
    Material {
        density: 5.0,
        ..GLOWING
    },
];

#[must_use]
pub fn kind(choice: u32) -> usize {
    (choice as usize).min(TABLE.len() - 1)
}

#[must_use]
pub fn of(choice: u32) -> &'static Material {
    TABLE.get(kind(choice)).unwrap_or(&GLOWING)
}

#[must_use]
pub fn glow_kind(choice: u32) -> u32 {
    match kind(choice) {
        1 | 2 => HEAT,
        4 => LIT,
        _ => FREE,
    }
}

#[must_use]
pub fn is_free(choice: u32) -> bool {
    matches!(kind(choice), 0 | 3 | 5)
}

use std::f32::consts::{PI, TAU};

use super::dust;
use crate::fx::lens_flare::trace::pupil_mask;

pub const SOFTNESS: f32 = 0.04;
const STAR_INNER: f32 = 0.5;
const EDGE_SLOPE: f32 = 0.063;
const EDGE_CYCLES: [f32; 5] = [37.0, 59.0, 83.0, 127.0, 173.0];

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aperture {
    pub shape: u32,
    pub wear: f32,
    pub obstruction: f32,
    pub onion_count: f32,
    pub onion_strength: f32,
    pub rim: f32,
    pub interior_dust: f32,
    pub fibres: f32,
    pub hood: f32,
    pub round_stops: f32,
}

impl Aperture {
    pub const IRIS: Self = Self {
        shape: 0,
        wear: 0.0,
        obstruction: 0.0,
        onion_count: 8.0,
        onion_strength: 0.0,
        rim: 0.0,
        interior_dust: 0.0,
        fibres: 0.0,
        hood: 0.0,
        round_stops: 0.0,
    };

    pub fn is_round(&self, roundness: f32) -> bool {
        self.shape == 1 || (self.shape == 0 && self.wear <= 0.0 && roundness >= 0.999)
    }

    pub fn at(&self, u: f32, v: f32, blades: u32, rot: f32, roundness: f32) -> f32 {
        let plain = self.shape == 0 && self.wear <= 0.0;
        let r = (u * u + v * v).sqrt();
        let bound = if plain && self.obstruction <= 0.0 && self.onion_strength <= 0.0 {
            1.0
        } else {
            self.bound(u, v, blades, rot, roundness)
        };
        let mut w = if plain {
            pupil_mask(u, v, blades, rot, roundness, SOFTNESS)
        } else {
            edge(r, bound)
        };
        if self.obstruction > 0.0 {
            w *= ((r - self.obstruction * bound) / 0.025).clamp(0.0, 1.0);
        }
        if self.rim != 0.0 {
            w *= (1.0 + self.rim * (2.0 * r * r - 1.0)).clamp(0.0, 1.0);
        }
        if self.onion_strength > 0.0 {
            let rn = r / bound.max(1e-3);
            w *= (1.0 + self.onion_strength * 0.5 * rn * rn * (TAU * self.onion_count * rn).cos())
                .max(0.0);
        }
        if w > 0.0 {
            w *= dust::at(u, v, self.interior_dust, self.fibres);
        }
        w
    }

    fn bound(&self, u: f32, v: f32, blades: u32, rot: f32, roundness: f32) -> f32 {
        let n = blades.clamp(3, 16);
        let sector = TAU / n as f32;
        let angle = v.atan2(u) - rot;
        match self.shape {
            1 => 1.0,
            2 => star(folded(angle, sector), sector),
            _ => {
                let (poly, which) = if self.wear > 0.0 {
                    worn(angle, n, sector, self.wear)
                } else {
                    let apothem = (PI / n as f32).cos();
                    (apothem / (folded(angle, sector) - sector * 0.5).cos(), -1)
                };
                let b = poly + (1.0 - poly) * roundness.clamp(0.0, 1.0);
                b * (1.0 + edge_wave(which, angle, self.wear))
            }
        }
    }
}

pub fn edge(r: f32, bound: f32) -> f32 {
    let soft = (SOFTNESS * bound).max(1e-4);
    let t = ((r - (bound - soft)) / soft).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn folded(angle: f32, sector: f32) -> f32 {
    let a = angle % sector;
    if a < 0.0 {
        a + sector
    } else {
        a
    }
}

fn star(a: f32, sector: f32) -> f32 {
    let a = a.min(sector - a);
    let (s, c) = (sector * 0.5).sin_cos();
    STAR_INNER * s / (a.cos() * STAR_INNER * s - a.sin() * (STAR_INNER * c - 1.0))
}

pub fn jitter(seed: u32, blade: u32, which: u32) -> f32 {
    let mut h = seed
        .wrapping_mul(747_796_405)
        .wrapping_add(blade.wrapping_mul(2_891_336_453))
        .wrapping_add(which.wrapping_mul(1_181_783_497))
        .wrapping_add(12_345);
    h ^= h >> 16;
    h = h.wrapping_mul(2_246_822_519);
    h ^= h >> 13;
    h = h.wrapping_mul(3_266_489_917);
    h ^= h >> 16;
    (f64::from(h) / 4_294_967_295.0 * 2.0 - 1.0) as f32
}

fn worn(angle: f32, n: u32, sector: f32, wear: f32) -> (f32, i32) {
    let apothem = (PI / n as f32).cos();
    let mut best = (1.0, -1);
    for k in 0..n {
        let phi = (k as f32 + 0.5) * sector + sector * 0.1 * wear * jitter(0, k, 0);
        let reach = apothem * (1.0 + 0.05 * wear * jitter(0, k, 1));
        let c = (angle - phi).cos();
        if c > 1e-9 && reach / c < best.0 {
            best = (reach / c, k as i32);
        }
    }
    best
}

pub fn edge_wave(k: i32, theta: f32, wear: f32) -> f32 {
    if wear <= 0.0 {
        return 0.0;
    }
    let h = 0.5 * (jitter(0, (k + 1) as u32, 2) + 1.0);
    let share = if k < 0 { 0.6 } else { 0.5 + h * h };
    let total: f32 = EDGE_CYCLES
        .iter()
        .enumerate()
        .map(|(j, n)| (n * theta + TAU * 0.5 * (jitter(0, j as u32, 3) + 1.0)).sin() / n)
        .sum();
    EDGE_SLOPE * wear * share * total
}

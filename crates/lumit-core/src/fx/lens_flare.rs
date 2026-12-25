//! Lens flare — the physically-based built-in.
//!
//! A tiny fraction of the light reflects off the inside of one surface, bounces
//! backward, reflects off another, and lands on the sensor anyway — one faint
//! "ghost" per such two-bounce pair.
//!
//! The bake is pure CPU, cached by [`grid::bake_key`]. The per-frame splat runs
//! on the GPU with this CPU implementation as its reference (§1.6).

pub mod bake;
pub mod barrel;
pub mod camera;
pub mod coating;
pub mod cpu;
pub mod deposit;
pub mod detect;
pub mod glow;
pub mod grid;
pub mod iris;
pub mod params;
pub mod shape;
pub mod spectral;
pub mod starburst;
pub mod trace;
pub mod window;

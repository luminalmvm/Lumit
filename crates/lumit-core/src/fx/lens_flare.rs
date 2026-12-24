//! Lens flare — the physically-based built-in (docs/08-EFFECTS.md §3.27,
//! docs/impl/lens-flare.md).
//!
//! In plain terms: a camera lens is a stack of glass surfaces with an iris
//! somewhere in the middle. A tiny fraction of the light reflects off the
//! inside of one surface, bounces backward, reflects off another, and lands
//! on the sensor anyway — one faint "ghost" per such two-bounce pair. This
//! module simulates that literally: for each
//! light source it fires a quasi-random spray of parallel rays across the
//! front of a real lens prescription, refracts each ray surface by surface
//! (reflecting at the pair's two surfaces), and SPLATS every survivor onto
//! the sensor as a point of light. Brightness is ray density — where the
//! optics focus rays into folds and rims, many rays land on the same pixel
//! and it burns bright; nothing is a drawn shape. The starburst is separate
//! physics (diffraction at the iris) and stays a baked Fourier sprite.
//!
//! The bake (pure CPU, cached by [`bake_key`]) parses the selected
//! prescription, enumerates and ranks every ghost pair, measures each pair's
//! defocus spread, renders a thumbnail to close the auto-exposure loop, and
//! bakes the starburst. The per-frame splat runs on the GPU with this CPU
//! implementation as its reference (§1.6 staged oracle, the usual pattern
//! for the CPU rung).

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

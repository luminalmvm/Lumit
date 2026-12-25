//! lumit-bench: the headless performance harness (docs/13-PERFORMANCE-RULES.md
//! §7.3).
//!
//! # In plain terms
//!
//! docs/13 promises numbers — "a scrub shows something within 50 ms", "the
//! twenty-second work area caches in under a minute". A promise nobody measures
//! is a slogan, so this crate builds the exact composition those promises are
//! stated against and drives the real engine through it with no window and no
//! Flutter in sight.
//!
//! It is a **development** crate. Nothing in the application depends on it; the
//! shipped library is `lumit-bridge`, which has never heard of it. It is a
//! workspace member so that `cargo fmt`, `cargo clippy` and `cargo test` cover
//! it like everything else.
//!
//! Four pieces:
//!
//! - [`media`] makes the reference comp's footage with the ffmpeg command line,
//!   rather than committing tens of megabytes of video to a public repository.
//! - [`comp`] builds docs/13 §1's composition over that media, through the same
//!   document model the application edits.
//! - [`scenarios`] drives the engine through it with a stopwatch: B3, B4, B5,
//!   B6, B7 and B11, plus [`scenarios::particulate`] for Particulate's own
//!   three *per-effect* numbers (B12–B14), which need no comp and no media.
//!   B1/B2 and B8–B10 stay manual or real-window.
//! - [`long_comp`] builds the second composition docs/13 §1 describes, a
//!   two-hour cut of two thousand clips, and [`long`] times what a long cut
//!   costs around the drawing: B18 to B24. [`long_sound`] asks the same of
//!   its sound: B25 to B29.
//! - [`models`] times a Model layer of a million triangles: B30, and B33
//!   with its shadows.
//! - [`scene_points`] times a million particles in the 3D scene, B31, and a
//!   1080p shot's Depth points, B38.
//! - [`sim_step`] times one step of a million simulated particles: B37.
//! - [`extruded`] times one letter's mesh on an extruded layer: B39.
//! - [`smoke_step`] times a step and a march of smoke at 128 cells a side: B40.
//! - [`denoise_play`] plays a Denoise forward over 1080p footage: B41.
//! - [`baseline`] is the gate — the checked-in numbers a run is compared with,
//!   per operating system, and the factor that separates a regression from a
//!   noisy runner.
//!
//! The binary (`src/main.rs`) runs all six and writes the JSON; each scenario is
//! also an `#[ignore]`d test, so one budget can be measured on its own.
//!
//! One thing here is not a stopwatch. [`ofx`] fetches and builds the free OFX
//! plugin sets the host's conformance pass is run against
//! (docs/impl/ofx-host.md §5) — the same fetch-rather-than-commit trick
//! [`media`] plays with video, in the crate that already shells out to other
//! people's tools. Its own binary is `src/bin/ofx-bench.rs`; the perf run never
//! touches it.

pub mod baseline;
pub mod comp;
pub mod denoise_play;
pub mod extruded;
pub mod lens;
pub mod long;
pub mod long_comp;
pub mod long_sound;
pub mod media;
pub mod models;
pub mod ofx;
pub mod phys_walk;
pub mod scenarios;
pub mod scene_points;
pub mod sim_step;
pub mod smoke_step;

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

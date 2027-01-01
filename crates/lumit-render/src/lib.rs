//! lumit-render: the pixel pass — everything between "here is the document"
//! and "here are the pixels".
//!
//! # In plain terms
//!
//! This crate is the part of Lumit that actually makes pictures. It is an
//! *engine* crate: it knows nothing about Flutter, the bridge, or windows. A
//! comp must look the same in the Viewer and in the exported file, and the
//! surest way to guarantee that is for there to be only one implementation.
//!
//! ## The five steps of a frame
//!
//! 1. **Probe** ([`source`]) — what is this footage file: is it there, how fast
//!    does it run, how many frames? Each frontend probes its own way and answers
//!    the one question this crate asks.
//! 2. **Plan** ([`plan`]) — walk the comp and write down which layer needs which
//!    frame of which file, at what width. Cheap, pure, opens nothing.
//! 3. **Decode** ([`decode`]) — a background worker turns that plan into actual
//!    pixels, keeping recently-decoded frames in a byte-budgeted cache so a
//!    scrub does not re-read the same frames off disk.
//! 4. **Build** ([`build`]) — turn the document plus those decoded pixels into a
//!    *draw list* ([`draw`]): a plain description of every layer's picture,
//!    placement, blend and resolved effects. Still no graphics card.
//! 5. **Realise** ([`realise`]) — walk the draw list on the GPU and produce the
//!    finished frame.
//!
//! ## Why the split matters
//!
//! Steps 4 and 5 are fast; step 3 is slow. Dragging an effect value changes
//! nothing about *which* pixels are needed — only what is done with them — so a
//! drag re-runs only steps 4 and 5 against pixels it already has. That is the
//! difference between a value slider that moves smoothly and one that stutters.
//! [`plan::same_decode`] is the test that licenses the shortcut.
//!
//! ## Where finished frames go
//!
//! [`cache`] gives every finished frame a name derived from its *content* — a
//! hash of everything that went into it — so scrubbing back to a frame finds it
//! already made, and an edit that cannot change the picture (a rename, say)
//! throws nothing away. Finished frames sit in three stores, cheapest to reach
//! first: display textures still on the graphics card ([`headless`]), their bytes
//! in memory, and files on disk ([`diskio`]) which outlive the session. A frame
//! squeezed out of one falls to the next rather than being lost, and comes back
//! up without being composited again.
//!
//! [`export`] and [`headless`] are the two entry points that drive all of the
//! above without a window: writing a file, and rendering single frames for a
//! frontend that draws them itself.

pub mod audio_tap;
pub mod build;
pub mod cache;
pub mod cancel;
mod cloud;
pub mod colour;
pub mod decode;
pub mod diskio;
pub mod draw;
pub mod drawing_thread;
mod environment;
pub mod export;
#[cfg(not(target_arch = "wasm32"))]
mod export_alpha;
pub mod export_defaults;
pub mod export_presets;
pub mod extrude;
pub mod film_shape;
pub mod frames;
pub mod fxops;
pub mod gpufx;
mod gpufx_camera_sensor;
mod gpufx_cinematic_bars;
mod gpufx_correction;
mod gpufx_crop;
mod gpufx_denoise;
mod gpufx_dof;
mod gpufx_film;
mod gpufx_film_strip;
mod gpufx_flicker;
mod gpufx_grade;
mod gpufx_headroom;
mod gpufx_hologram;
mod gpufx_holographic_foil;
mod gpufx_jolt;
mod gpufx_kaleidoscope;
mod gpufx_lens;
mod gpufx_lens_flare;
mod gpufx_lens_scatter;
mod gpufx_light_leak;
mod gpufx_light_rays;
mod gpufx_luma_fade;
mod gpufx_minimax;
mod gpufx_move;
mod gpufx_particulate;
mod gpufx_phys;
mod gpufx_shatter_burst;
mod gpufx_slices;
mod gpufx_srgb_curve;
mod gpufx_timewarp;
mod gpufx_tv_signal;
pub mod grade_lut;
pub mod graph_draw;
mod grid_lines;
mod haze;
pub mod headless;
mod held_file;
mod library_luts;
mod made_ahead;
pub mod media_index;
pub mod mix;
pub mod model;
pub mod model_extract;
pub mod model_layer;
pub mod model_material;
pub mod model_motion;
pub mod nearest;
mod overlap;
pub mod passes;
mod placed;
pub mod placement;
pub mod plan;
pub mod planes;
pub mod prefetch;
pub mod profile;
mod projection;
pub mod proxy;
pub mod puppet;
pub mod realise;
pub mod retained;
pub mod roto;
pub mod same_read;
pub mod sent;
pub mod shader_cache;
mod sidecar;
pub mod sim;
pub mod source;
pub mod stabilise;
pub mod standin;
#[cfg(not(target_arch = "wasm32"))]
pub mod stills;
pub mod track;
mod trails;
#[cfg(all(test, any(windows, target_os = "linux")))]
mod video_timings;
pub mod voice;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod vulkan_export;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
mod vulkan_sources;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub mod vulkan_video;
#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub mod vulkan_viewer;
pub mod window_track;

#[cfg(all(windows, feature = "desktop-vulkan"))]
pub mod resolve_vulkan;

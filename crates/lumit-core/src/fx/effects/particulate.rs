//! Particulate: a particle system that is arithmetic
//! rather than history, and a points stream beside its picture.
//!
//! **In plain terms.** Sparks, dust, snow, streaks — many small things born
//! from an emitter, carried about by gravity and wind, fading as they age. It
//! draws them over its input like any effect, and hands the same particles out
//! as **data** on a declared Points socket, so the later family (Connect
//! points, Clone to points, Trail) can build on these particles rather than
//! each inventing its own.
//!
//! **Nothing is remembered between frames.** The maths that decides where a
//! particle is lives in [`crate::fx::points`], and it answers "where is
//! particle 5 000 at frame 500?" without computing frame 499 — which is what
//! makes scrubbing instant and export equal to preview. This file is
//! the *declaration*: the controls, what they mean, and the reduction from the
//! resolved bag to the numbers those formulas read.
//!
//! **What is here and what is not.** PS1 landed the parameters, the closed
//! forms and the CPU disc reference; PS2 adds the three render modes, the GPU
//! evaluate/compaction/instanced-draw passes and the schedule's carriage beside
//! the op. The Points socket is declared but nothing may wire it until PS3
//! lands the edge.
//!
//! **The particles live in three axes.** Position z, Depth, Direction
//! z, Spread z and Wind z are the five new rows, every one of them defaulting
//! to the flat behaviour — so a 2D layer, and every project saved before the
//! axis existed, draws the picture it always drew. What makes the depth
//! *visible* is the layer's own 3D switch and the composition's camera, which
//! the renderer threads in beside the birth schedule.

use crate::fx::points::emitter::{Emitter, EmitterShape};
use crate::fx::points::{self, Forces, ParticleLook, PointsParams};
use crate::fx::{
    cpu, params::ParamId, params::Params, params::Value, registry::EffectDef,
    registry::EffectMetadata, registry::ResolveCx, registry::Signature, schema::EffectSchema,
    schema::Port, schema::PortType,
};
use lumit_fx_macros::Effect;
use rows_arc::PhysicalArc;
use rows_atmosphere::PhysicalAtmosphere;
use rows_classic_emitter::ClassicEmitter;
use rows_classic_motion::ClassicMotion;
use rows_classic_particle::ClassicParticle;
use rows_classic_render::ClassicRender;
use rows_colour::PhysicalColour;
use rows_emitter::PhysicalEmitter;
use rows_events::PhysicalEvents;
use rows_flakes::PhysicalFlakes;
use rows_floor::PhysicalFloor;
use rows_hits::PhysicalHits;
use rows_layer::PhysicalLayer;
use rows_lens::PhysicalLens;
use rows_lit::PhysicalLit;
use rows_motion::PhysicalMotion;
use rows_overall::Overall;
use rows_particle::PhysicalParticle;
use rows_reflect::PhysicalReflect;
use rows_shapes::PhysicalShapes;
use rows_strands::Strands;
pub mod rows_strands;
use rows_time::PhysicalTime;

pub mod convert;
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod convert_tests;
pub mod converted;
pub mod design;
pub mod over_life;
mod packed;
mod physical;
mod presets;
pub mod rows;
pub mod rows_arc;
pub mod rows_atmosphere;
pub mod rows_classic_emitter;
pub mod rows_classic_motion;
pub mod rows_classic_particle;
pub mod rows_classic_render;
pub mod rows_colour;
pub mod rows_emitter;
pub mod rows_enabled;
pub mod rows_enabled_emitter;
pub mod rows_events;
pub mod rows_flakes;
pub mod rows_floor;
pub mod rows_forces;
pub mod rows_hits;
pub mod rows_layer;
pub mod rows_lens;
pub mod rows_lit;
pub mod rows_motion;
pub mod rows_needs;
pub mod rows_overall;
pub mod rows_particle;
pub mod rows_reflect;
pub mod rows_shapes;
pub mod rows_shown;
pub mod rows_time;
pub mod sprite_shape;
pub mod sprite_time;
pub mod stays;
pub mod systems;

const POINTS_OUT: &[Port] = &[Port::new("points", "Points", PortType::Points)];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "particulate",
    label = "Particulate",
    version = 2,
    category = Generate,
    // A playback-class effect, not a simulation-class one: the budget
    // is the user's own Max particles dial.
    cost = Moderate,
    roi = FullFrame,
    premultiplied = true,
    // The layer's local time joins the cache key, the standard rule for a
    // seeded effect (docs/08 §1.3).
    seeded = true,
    groups = rows::PARTICULATE_GROUPS,
    enabled_when = rows_enabled_emitter::PARTICULATE_WHEN,
)]
pub struct Particulate {
    #[toggle(label = "Composition camera", default = false)]
    pub in_scene: bool,

    #[toggle(label = "Stay behind", default = false)]
    pub stay_behind: bool,

    #[rows]
    pub overall: Overall,

    /// Works each frame's particles out from the frame before on the graphics
    /// card, up to Max particles ([`points::sim`]). Turbulence becomes a flow
    /// the particles are pushed about by, and the rows below come alive.
    #[toggle(label = "Simulate", default = false)]
    pub simulate: bool,

    #[counter(
        label = "Sub-steps",
        min = 1,
        max = 8,
        default = 2,
        hard_min = 1,
        hard_max = 8,
        unit = Raw
    )]
    pub sub_steps: i32,

    #[action(label = "Bake")]
    pub bake: (),

    #[action(label = "Cancel")]
    pub cancel: (),

    #[rows]
    pub emitter: ClassicEmitter,

    #[rows]
    pub strands: Strands,

    #[rows]
    pub particle: ClassicParticle,

    #[rows]
    pub motion: ClassicMotion,

    #[rows]
    pub render: ClassicRender,

    #[rows]
    pub physical_emitter: PhysicalEmitter,

    #[rows]
    pub physical_shapes: PhysicalShapes,

    #[rows]
    pub physical_arc: PhysicalArc,

    #[rows]
    pub physical_layer: PhysicalLayer,

    #[rows]
    pub physical_particle: PhysicalParticle,

    #[rows]
    pub physical_flakes: PhysicalFlakes,

    #[rows]
    pub physical_events: PhysicalEvents,

    #[rows]
    pub physical_motion: PhysicalMotion,

    #[rows]
    pub physical_atmosphere: PhysicalAtmosphere,

    #[rows]
    pub physical_floor: PhysicalFloor,

    #[rows]
    pub physical_hits: PhysicalHits,

    #[rows]
    pub physical_reflect: PhysicalReflect,

    #[rows]
    pub physical_lit: PhysicalLit,

    #[rows]
    pub physical_colour: PhysicalColour,

    #[rows]
    pub physical_lens: PhysicalLens,

    #[rows]
    pub physical_time: PhysicalTime,

    #[seed]
    pub seed: u32,

    /// On, the particles are drawn over the layer's own picture (a solid's
    /// colour, footage, the effects above); off, over nothing, so the layer is
    /// clear wherever no particle is and what is under it shows through. On by
    /// default: the picture every Particulate drew before the row existed.
    #[toggle(label = "Composite on original", default = true)]
    pub composite_on_original: bool,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub mix: f32,
}

/// Particulate's behaviour.
///
/// **No CPU reference through the trait**, the same shape Scribble and Stroke
/// have and for the same reason: what this effect draws is decided by the
/// birth schedule and the layer's own timing, neither of which is a parameter,
/// so neither is in the bag [`apply_cpu`](EffectDef::apply_cpu) is handed. The
/// schedule rides beside the op the way a mask's polyline does, and threading
/// it is PS2's work along with the GPU passes. The §1.6 oracle is
/// [`points::closed::evaluate`] with [`points::raster::draw_discs`], exercised directly from
/// the test suite — which is also exactly what the Points sample driver will
/// read (points-stream.md §3.1).
pub struct ParticulateDef;

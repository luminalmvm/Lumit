use crate::fx::points;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct ClassicMotion {
    /// Where the Attractor, Vortex and Sphere sit, px@comp.
    #[slider(label = "Field x", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub field_x: f32,

    #[slider(label = "Field y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub field_y: f32,

    #[slider(label = "Field z", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub field_z: f32,

    /// How far the three reach, px@comp.
    #[slider(
        label = "Field radius",
        min = 1.0,
        max = 2000.0,
        default = 400.0,
        hard_min = 1.0,
        unit = Px
    )]
    pub field_radius: f32,

    /// How hard particles are pulled to the field's middle, px@comp per
    /// second². Below nought it pushes them away.
    #[slider(min = -5000.0, max = 5000.0, default = 0.0, unit = Px)]
    pub attractor: f32,

    /// How fast particles are swept round the field's middle, px@comp per
    /// second. Below nought they go the other way.
    #[slider(min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub vortex: f32,

    #[choice(label = "Vortex axis", options = ["X", "Y", "Z"], default = 1)]
    pub vortex_axis: u32,

    /// How hard particles are thrown out of a ball of the field's radius,
    /// px@comp per second².
    #[slider(min = 0.0, max = 20000.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub sphere: f32,

    /// px@comp per second², positive down.
    #[slider(min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub gravity: f32,

    /// The air's own speed across, px@comp per second. Wind acts **through**
    /// Drag: with Drag at 0 it does nothing at all.
    #[slider(label = "Wind x", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub wind_x: f32,

    #[slider(label = "Wind y", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub wind_y: f32,

    /// The air's own speed **through** the layer's plane, px@comp per second —
    /// the third axis of the same wind, carried by the same drag.
    #[slider(label = "Wind z", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub wind_z: f32,

    /// How quickly a particle's speed approaches the wind's, per second.
    #[slider(min = 0.0, max = 10.0, default = 0.5, hard_min = 0.0, unit = Raw)]
    pub drag: f32,

    #[slider(
        label = "Turbulence amount",
        min = 0.0,
        max = 500.0,
        default = 40.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub turbulence_amount: f32,

    /// The noise's spatial wavelength, px@comp: how far apart two particles
    /// have to be born before they are pushed different ways.
    #[slider(
        label = "Turbulence scale",
        min = 10.0,
        max = 1000.0,
        default = 200.0,
        hard_min = 10.0,
        unit = Px
    )]
    pub turbulence_scale: f32,

    /// How fast the noise evolves against a particle's age, Hz.
    #[slider(
        label = "Turbulence speed",
        min = 0.0,
        max = 5.0,
        default = 0.3,
        hard_min = 0.0,
        unit = Raw
    )]
    pub turbulence_speed: f32,

    /// What a particle does at the edge of the layer's frame. None, the
    /// default, lets it carry on out of sight as before.
    #[choice(label = "Edge", options = *points::Edge::OPTIONS, default = 0)]
    pub edge: u32,

    /// How far past the frame a particle goes before Edge acts, px@comp.
    #[slider(
        label = "Edge margin",
        min = 0.0,
        max = 500.0,
        default = 20.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub edge_margin: f32,

    /// A layer whose shapes and masks the particles hit, or its rectangle
    /// when it has neither. With one set, each frame's particles are worked
    /// out from the frame before ([`points::stepped`]), so they remember
    /// where they have been. Unset, nothing changes.
    #[layer(label = "Collide with")]
    pub collide_with: bool,

    #[toggle(label = "All 3D layers", default = false)]
    pub collide_all: bool,

    #[toggle(label = "Ground", default = false)]
    pub ground: bool,

    #[slider(
        label = "Ground height",
        min = -2000.0,
        max = 2000.0,
        default = 0.0,
        unit = Px
    )]
    pub ground_height: f32,

    #[choice(label = "On contact", options = *points::Contact::OPTIONS, default = 0)]
    pub on_contact: u32,

    /// How much of its speed a particle keeps as it comes off, per cent.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 60.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub bounciness: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 10.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub friction: f32,

    /// How strongly a particle steers away from neighbours that are close,
    /// per cent. Above nought, as with a collider, each frame is worked out
    /// from the frame before ([`points::stepped`]).
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub separation: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub alignment: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub cohesion: f32,

    #[slider(
        label = "Flock radius",
        min = 0.0,
        max = 500.0,
        default = 150.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub flock_radius: f32,

    /// How many sparks a particle throws out as it dies. Above nought, each
    /// frame is worked out from the frame before. Sparks throw out none.
    #[slider(
        min = 0.0,
        max = 50.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 50.0,
        unit = Raw
    )]
    pub sparks: f32,

    /// When a particle throws its sparks: all at once as it dies, each time it
    /// hits something, or that many each second as it goes.
    #[choice(label = "Sparks from", options = ["Death", "Bounce", "Flight"], default = 0)]
    pub sparks_from: u32,

    #[slider(
        label = "Spark speed",
        min = 0.0,
        max = 2000.0,
        default = 200.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub spark_speed: f32,

    #[slider(
        label = "Spark inherit",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub spark_inherit: f32,

    #[slider(
        label = "Spark life",
        min = 0.1,
        max = 5.0,
        default = 0.5,
        hard_min = 0.0,
        unit = Seconds
    )]
    pub spark_life: f32,

    #[slider(
        label = "Spark size",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        unit = Percent
    )]
    pub spark_size: f32,

    /// How much of the picture Particulate keeps is left after one second,
    /// per cent. Above nought each frame's particles are drawn over what the
    /// frames before left ([`points::trails::Trails`]). Nought keeps nothing.
    #[slider(
        label = "Trail strength",
        min = 0.0,
        max = 100.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub persistence: f32,

    /// How much the kept picture grows each second, per cent, about the
    /// emitter's position. Below nought it shrinks.
    #[slider(
        label = "Trail zoom",
        min = -100.0,
        max = 100.0,
        default = 0.0,
        hard_min = -100.0,
        unit = Percent
    )]
    pub zoom: f32,

    #[slider(
        label = "Trail turn",
        min = -360.0,
        max = 360.0,
        default = 0.0,
        unit = Degrees
    )]
    pub turn: f32,
}

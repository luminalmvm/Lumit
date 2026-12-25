use crate::fx::builtins::MAP_PLACEMENT_OPTIONS;
use crate::fx::points;
use crate::fx::points::emitter::EmitterShape;
use lumit_fx_macros::Rows;

#[derive(Debug, Clone, Copy, PartialEq, Rows)]
pub struct ClassicEmitter {
    /// Where particles are born. Area shapes emit uniformly over their
    /// interior, Line along its segment, Mask path along the arc-length
    /// polyline.
    ///
    /// The option list is [`EmitterShape::OPTIONS`] rather than a second copy
    /// of the words, so the labels and `EmitterShape::from_code` cannot come to
    /// disagree about which index means what.
    #[choice(label = "Shape", options = *EmitterShape::OPTIONS, default = 0)]
    pub shape: u32,

    /// The emitter's centre, px@comp (point parameters are PIXELS).
    #[slider(label = "Position x", min = 0.0, max = 3840.0, default = 960.0, unit = Px)]
    pub position_x: f32,

    #[slider(label = "Position y", min = 0.0, max = 2160.0, default = 540.0, unit = Px)]
    pub position_y: f32,

    /// The emitter's depth, px@comp: how far in front of the layer's own plane
    /// the particles are born. **Nought is the plane**, which is what a
    /// 2D layer draws and what every project made before the axis existed
    /// reads as; it means something only when the layer is 3D and the
    /// composition has a camera to see it with.
    #[slider(label = "Position z", min = -2000.0, max = 2000.0, default = 0.0, unit = Px)]
    pub position_z: f32,

    /// The emitter's extent across, px@comp. Line reads only this; Point and
    /// Mask path read neither it nor Height.
    #[slider(min = 0.0, max = 2000.0, default = 400.0, hard_min = 0.0, unit = Px)]
    pub width: f32,

    #[slider(min = 0.0, max = 2000.0, default = 400.0, hard_min = 0.0, unit = Px)]
    pub height: f32,

    /// The emitter's extent **through** the plane, px@comp: a Point
    /// becomes a segment of particles receding from the camera, an Ellipse a
    /// cylinder, a Rectangle a box. Line and Mask path stay flat.
    #[slider(min = 0.0, max = 2000.0, default = 0.0, hard_min = 0.0, unit = Px)]
    pub depth: f32,

    #[dial(label = "Emitter angle", default = 0.0)]
    pub emitter_angle: f32,

    /// What a Mask path emitter walks: one of the layer's masks, or the paths
    /// of the Shape layer the effect is on. `mask::effect_path_at` reads it.
    #[choice(label = "Follow", options = ["Mask", "Shape", "Motion path"], default = 0)]
    pub path_from: u32,

    /// Which of the layer's masks particles are born along, when Shape is Mask
    /// path. An empty polyline emits nothing — the documented no-op.
    #[mask_path(label = "Mask path")]
    pub mask_path: bool,

    /// The layer a Layer emitter gives birth from, where its picture is
    /// bright.
    #[layer(label = "Emitter layer")]
    pub emitter_layer: bool,

    /// A picture births follow: a particle is born where it is bright, inside
    /// the emitter's shape. Unset, births fill the shape evenly as before.
    #[layer(label = "Density layer")]
    pub density_layer: bool,

    #[choice(label = "Map placement", options = *MAP_PLACEMENT_OPTIONS, default = 0)]
    pub density_layer_placement: u32,

    /// Births per second of layer time. Its integral **is** the birth schedule
    /// (points.rs), which is what makes a keyframed or driven rate an ordinary
    /// control rather than a new mechanism.
    #[slider(min = 0.0, max = 1000.0, default = 150.0, hard_min = 0.0, unit = Raw)]
    pub emit_rate: f32,

    /// Which way particles leave, in the layer's own plane; −90 is up.
    #[dial(label = "Direction", default = -90.0)]
    pub direction: f32,

    /// How far particles lean **out of** that plane as they leave, degrees:
    /// positive throws them away from the camera, negative towards it. Nought
    /// is flat, which is what a 2D layer draws.
    #[dial(label = "Direction z", default = 0.0)]
    pub direction_z: f32,

    /// The cone about Direction. At 360 they leave every way at once.
    #[slider(
        min = 0.0,
        max = 360.0,
        default = 360.0,
        hard_min = 0.0,
        hard_max = 360.0,
        unit = Degrees
    )]
    pub spread: f32,

    /// The cone about Direction z, degrees — the lean's own spread, a
    /// row of its own so that a full turn of in-plane Spread stays a disc of
    /// directions rather than quietly becoming a sphere. At nought every
    /// particle leaves in the plane, which is the flat behaviour exactly.
    #[slider(
        label = "Spread z",
        min = 0.0,
        max = 180.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 360.0,
        unit = Degrees
    )]
    pub spread_z: f32,

    /// How fast a particle leaves, px@comp per second.
    #[slider(
        label = "Initial speed",
        min = 0.0,
        max = 2000.0,
        default = 90.0,
        hard_min = 0.0,
        unit = Px
    )]
    pub initial_speed: f32,

    /// Per-particle spread of Initial speed, per cent — from the seed, so it
    /// is the same spread on every machine and in every render.
    #[slider(
        label = "Speed jitter",
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub speed_jitter: f32,

    /// Bursts beside the steady flow. Off is the steady flow alone, as
    /// every project made before bursts existed reads.
    #[choice(label = "Burst", options = *points::Burst::OPTIONS, default = 0)]
    pub burst: u32,

    /// How many particles one burst throws. Read at the frame it goes off.
    #[slider(
        label = "Burst count",
        min = 0.0,
        max = 1000.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 1_000_000.0,
        unit = Raw
    )]
    pub burst_count: f32,

    /// Every N frames' N, counted from the layer's first frame.
    #[slider(
        label = "Burst interval",
        min = 1.0,
        max = 120.0,
        default = 24.0,
        hard_min = 1.0,
        unit = Frames
    )]
    pub burst_interval: f32,

    /// On trigger bursts once each time this rises past a half. A beat
    /// driver wired here puts out 1 on each beat and 0 between.
    #[slider(min = 0.0, max = 1.0, default = 0.0, unit = Raw)]
    pub trigger: f32,
}

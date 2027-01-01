//! The points stream, and the closed forms that put a particle where it is
//! ([impl/particulate.md](../../../../docs/impl/particulate.md)
//! §3–§4, [impl/points-stream.md](../../../../docs/impl/points-stream.md) §3).
//!
//! # In plain terms
//!
//! A particle system makes many small things — sparks, dust, snow — that are
//! born, drift about and fade away. The usual way to build one is a
//! **simulation**: each frame takes the last frame's particles and nudges them
//! along. Lumit does it the other way round. Every particle's whole life is
//! decided the moment it is born, from a seeded random number that never
//! changes, and "where is it at frame 500?" is then arithmetic rather than
//! history: put its birth attributes and its age into a formula and read the
//! answer off. No frame depends on any other frame, so scrubbing anywhere is
//! one evaluation, export matches preview, and the same project renders the
//! same pixels for ever. The price is that particles cannot react to each
//! other — no collisions, no flocking — and for the montage staples this
//! exists for, that is the right trade.
//!
//! Three pieces, in the order a frame uses them:
//!
//! 1. **The birth schedule** ([`Schedule`]). The one place a walk exists, and
//!    it walks *one scalar*: frame by frame from the layer's in point it adds
//!    `rate × Δt` to a carry and hands out a whole particle each time the carry
//!    passes one. Every birth gets a **birth index**, counting from the in
//!    point, and that index is the particle's identity for ever — it is the
//!    `id` the stream reports, so a consumer can follow one particle across
//!    frames without anything being remembered between them.
//! 2. **The closed forms** ([`evaluate`]). For each particle that could be
//!    alive at this moment: what its seeded dice said (where it started, which
//!    way it went, how long it lives), and where the four forces have carried
//!    it since. All four — gravity, wind through drag, drag, turbulence as a
//!    displacement — were chosen *because* they can be integrated on paper;
//!    that is the selection criterion, not a styling choice.
//! 3. **The reference draw** ([`raster::draw_stream`]). The CPU oracle for the picture:
//!    a feathered disc stamped per particle, which is the shape the GPU's
//!    instanced quad has to agree with (docs/08 §1.6).
//!
//! One module, two readers: Particulate's own drawing, and — when PS4 lands —
//! the Points sample driver, which reads the very same stream so that what a
//! wire measures is what the viewer sees. A second implementation of these
//! formulas would be a drift waiting to be found.
//!
//! # The third axis
//!
//! A particle carries three coordinates, not two. Everything above is
//! unchanged by that — the same dice, the same schedule, the same algebra with
//! one more component — and what is new is one small thing at the end:
//! [`Projection`], which says where a particle at depth `z` lands on the
//! layer's own flat picture once the **composition's camera** has looked at it.
//! On a 2D layer there is no camera to look with, the projection is
//! [`Projection::FLAT`], and every number this module produces for the picture
//! is bit-for-bit what it was before the axis existed.

use crate::fx::cpu::{curve_at, CURVE_TABLE};
use crate::fx::noise::{hash01, value3};
use crate::mask::MaskPolyline;
use emitter::{birth_point, outline_polyline, Emitter};

pub(crate) mod cells;
pub mod closed;
mod colour;
pub mod emitter;
pub mod raster;
pub mod schedule;
pub mod stepped;
mod stream;
pub(crate) mod thrown;
pub mod trails;

/// Max particles' default: the cap a fresh instance declares, and the
/// budget the reference desktop must draw in a millisecond.
pub const CAP_DEFAULT: i64 = 20_000;

/// Max particles' hard ceiling: the most an instance may ever be typed
/// up to, and the peak scratch the governor grants against (docs/13 §6).
pub const CAP_HARD: i64 = 1_000_000;

/// Where a particle at depth `z` lands on the layer's own flat picture, once
/// the composition's active camera has looked at it.
///
/// # In plain terms
///
/// An effect draws into the layer's own rectangle of pixels, and *then* the
/// compositor turns that rectangle in space and photographs it with the
/// composition's camera. A particle that sits a hundred pixels in front of the
/// rectangle therefore cannot simply be drawn where its `x` and `y` say: it has
/// to be drawn where the camera would *see* it, which is somewhere else on the
/// rectangle, and smaller or larger for being further off or nearer.
///
/// This is that "somewhere else", as one 3×4 table of numbers. It is worked out
/// once a frame by the renderer, from the very matrices the compositor places
/// layers with — `lumit_gpu::composite::camera_matrix` and `lumit_gpu::composite::place_matrix` — so
/// there is no second camera in this engine and nothing here to re-derive. What
/// arrives is the composition of the two, restricted back onto the layer's own
/// plane: `m · (x, y, z, 1)` gives `(X, Y, W)`, the particle lands at
/// `(X/W, Y/W)`, and everything about it — its diameter, its streak — is
/// `1/W` of the size it would have had on the plane.
///
/// [`FLAT`](Self::FLAT) is the identity: `(x, y, 1)` for any `z`, which is a
/// 2D layer and every project saved before the axis existed. It is applied
/// without a branch and lands on exactly the bits it was handed, which is what
/// makes that compatibility guarantee arithmetic rather than a promise.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projection {
    /// Row-major 3×4: `[x, y, z, 1] → (X, Y, W)`, in the units the particle
    /// positions are already in.
    pub m: [[f32; 4]; 3],
}

impl Default for Projection {
    fn default() -> Self {
        Projection::FLAT
    }
}

impl Projection {
    pub const FLAT: Projection = Projection {
        m: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    #[must_use]
    pub fn is_flat(&self) -> bool {
        *self == Projection::FLAT
    }

    #[must_use]
    pub fn moved_by(self, by: [f32; 2]) -> Self {
        let [mut x, mut y, w] = self.m;
        for ((x, y), w) in x.iter_mut().zip(y.iter_mut()).zip(w) {
            *x += by[0] * w;
            *y += by[1] * w;
        }
        Projection { m: [x, y, w] }
    }

    /// Where `p` lands, and by how much it foreshortens: `([x, y], scale)`.
    ///
    /// A particle at or behind the camera's own plane answers a **scale of
    /// nought**, which draws nothing at all: a disc of no radius covers no
    /// pixel, so the degenerate case degrades rather than dividing by a
    /// vanishing `W` and flinging a particle across the frame
    /// (14-ENGINEERING-RULES §4).
    #[must_use]
    pub fn apply(&self, p: [f32; 3]) -> ([f32; 2], f32) {
        let v = [p[0], p[1], p[2], 1.0];
        let dot = |r: &[f32; 4]| r[0] * v[0] + r[1] * v[1] + r[2] * v[2] + r[3];
        let w = dot(&self.m[2]);
        if w <= 1e-4 {
            return ([p[0], p[1]], 0.0);
        }
        let inv = 1.0 / w;
        ([dot(&self.m[0]) * inv, dot(&self.m[1]) * inv], inv)
    }

    /// The same projection, for particle coordinates measured in a raster
    /// `px_scale` times the size the matrix was built at.
    ///
    /// The matrix is built in **px@comp**, because that is what the layer's
    /// placement is in; the draw works in whatever raster the preview is
    /// running at. Scaling the input down and the answer back up is one
    /// rearrangement of the same numbers: only the translation column of the
    /// two position rows grows with the raster, and only the direction part of
    /// the depth row shrinks with it. At full scale nothing moves, so a
    /// full-resolution preview and the export are bit-identical by
    /// construction.
    #[must_use]
    pub fn rescaled(&self, px_scale: f32) -> Projection {
        let s = px_scale.max(1e-6);
        if s == 1.0 {
            return *self;
        }
        let mut m = self.m;
        m[0][3] *= s;
        m[1][3] *= s;
        for c in m[2].iter_mut().take(3) {
            *c /= s;
        }
        Projection { m }
    }
}

/// What a particle is drawn as (particulate.md §2, Render group).
///
/// All three are the same instanced quad with a different coverage inside it,
/// which is why they share one kernel and one CPU reference: a disc is a
/// feathered circle, a streak is that circle swept from `p(t − length)` to
/// `p(t)` — a capsule, and exactly a disc when the length is zero — and a
/// sprite is the referenced layer's picture in the quad instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderMode {
    /// A feathered disc: the reference mode, and what an unset Sprite falls
    /// back to.
    #[default]
    Disc,
    /// The Sprite layer's picture, rotated and scaled per particle. **Unset
    /// draws discs** — a render mode must always draw something.
    Sprite,
    /// A capsule from the particle's position a Streak length ago to where it
    /// is now, found by the closed form again rather than by history.
    Streak,
}

impl RenderMode {
    pub const OPTIONS: &'static [&'static str] = &["Disc", "Sprite", "Streak"];

    /// The mode for a stored Choice index; anything unknown is a Disc, the
    /// declared default (a document from a newer build renders).
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => RenderMode::Sprite,
            2 => RenderMode::Streak,
            _ => RenderMode::Disc,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Burst {
    #[default]
    Off,
    Once,
    /// One burst every Burst interval frames, counted from the first frame.
    Every,
    /// One burst each time Trigger rises past a half.
    Trigger,
}

impl Burst {
    pub const OPTIONS: &'static [&'static str] =
        &["Off", "Once at start", "Every N frames", "On trigger"];

    /// The mode for a stored Choice index; anything unknown is Off.
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => Burst::Once,
            2 => Burst::Every,
            3 => Burst::Trigger,
            _ => Burst::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Edge {
    #[default]
    None,
    /// It dies the first time it leaves the frame and its margin, and stays
    /// dead even if it would come back.
    Kill,
    Wrap,
}

impl Edge {
    pub const OPTIONS: &'static [&'static str] = &["None", "Kill", "Wrap"];

    /// The rule for a stored Choice index; anything unknown is None.
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => Edge::Kill,
            2 => Edge::Wrap,
            _ => Edge::None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Contact {
    /// It comes off the other way, keeping Bounciness of its speed.
    #[default]
    Bounce,
    Slide,
    /// It stays where it hit, and moves with the layer it hit.
    Stick,
    Kill,
}

impl Contact {
    pub const OPTIONS: &'static [&'static str] = &["Bounce", "Slide", "Stick", "Kill"];

    /// The response for a stored Choice index; anything unknown is Bounce.
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => Contact::Slide,
            2 => Contact::Stick,
            3 => Contact::Kill,
            _ => Contact::Bounce,
        }
    }
}

/// The most steps of its own life a particle is looked at to see whether it
/// has left the frame. A step is a frame, or a 64th of the particle's life if
/// that is longer, so the cost stays the same whatever the frame rate.
const EDGE_SAMPLES: f32 = 64.0;

/// The top bit a burst particle's birth index carries. Bursts count apart from
/// the steady flow, so turning one on leaves every steady particle as it was,
/// and a burst needs only the frames a particle can still be seen from rather
/// than the whole history before it. Below the bit sit the frame the burst
/// went off on, from the layer's first frame, and the particle's place in it.
pub const BURST_ID: u64 = 1 << 62;

const BURST_SHIFT: u32 = 24;

/// The most particles one burst may hold, so its places fit below the frame.
pub const BURST_MAX: u32 = (1 << BURST_SHIFT) - 1;

#[must_use]
pub fn burst_count(burst: u32, count: f32, interval: f32, f: i64, rising: bool) -> u32 {
    let fires = match Burst::from_code(burst) {
        Burst::Off => false,
        Burst::Once => f == 0,
        Burst::Every => {
            let n = if interval.is_finite() {
                interval.round().max(1.0) as i64
            } else {
                1
            };
            f >= 0 && f % n == 0
        }
        Burst::Trigger => rising,
    };
    if fires && count.is_finite() {
        count.round().clamp(0.0, BURST_MAX as f32) as u32
    } else {
        0
    }
}

#[must_use]
pub fn burst_base(f: i64) -> u64 {
    BURST_ID | ((f.max(0) as u64) << BURST_SHIFT)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawStyle {
    pub mode: RenderMode,
    /// Disc edge softness, `0..=1`.
    pub feather: f32,
    /// The tail's age offset in seconds — Streak length. Zero everywhere else.
    pub streak_seconds: f32,
    /// The host Mix, `0..=1`. Folded into the particle's own alpha rather than
    /// run as a second pass: for a premultiplied `over`, scaling the source's
    /// coverage by the Mix **is** the dissolve, exactly.
    pub mix: f32,
}

impl DrawStyle {
    pub(crate) fn disc(feather: f32, mix: f32) -> Self {
        Self {
            mode: RenderMode::Disc,
            feather: (feather / 100.0).clamp(0.0, 1.0),
            streak_seconds: 0.0,
            mix: (mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Drive {
    #[default]
    Age,
    /// Speed, from the speed range's low end to its high end.
    Speed,
    /// A number of its own from the seed, the same all its life.
    Random,
}

impl Drive {
    pub const OPTIONS: &'static [&'static str] = &["Age", "Speed", "Random"];

    /// The drive for a stored Choice index; anything unknown is Age.
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => Drive::Speed,
            2 => Drive::Random,
            _ => Drive::Age,
        }
    }
}

/// What a particle looks like and how long it lasts.
///
/// Not `Copy`: it carries the two baked over-life curves, which are the same
/// 257-entry tables the grade family bakes ([`curve_table`]) so both render
/// paths read one shape from one place.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleLook {
    /// Lifetime, seconds.
    pub life: f32,
    /// Per-particle lifetime spread, `0..=1`.
    pub life_jitter: f32,
    /// Diameter at birth, px.
    pub size: f32,
    /// Per-particle size spread, `0..=1`.
    pub size_jitter: f32,
    /// Multiplies `size` by normalised age.
    pub size_curve: [f32; CURVE_TABLE],
    /// Multiplies alpha by normalised age.
    pub opacity_curve: [f32; CURVE_TABLE],
    /// Scene-linear RGBA at birth; values above 1 are legal and useful.
    pub colour: [f32; 4],
    /// Scene-linear RGBA at death, blended to over normalised age.
    pub end_colour: [f32; 4],
    /// Colour over life baked to red, green, blue and alpha tables, or none
    /// for the plain blend from `colour` to `end_colour`.
    pub colour_ramp: Vec<[f32; CURVE_TABLE]>,
    pub rotation_deg: f32,
    /// The per-particle spread of `rotation_deg`, **degrees**: each particle
    /// takes a uniform draw of `±rotation_jitter_deg/2` about it, from the seed
    /// hash.
    pub rotation_jitter_deg: f32,
    /// Spin, degrees per second.
    pub spin_deg: f32,
    /// Rotation follows the direction of travel; `rotation_deg` adds on top.
    pub align_to_motion: bool,
    /// What runs `size_curve`, `opacity_curve` and the blend to `end_colour`.
    pub size_by: Drive,
    pub opacity_by: Drive,
    pub colour_by: Drive,
    /// The speeds, px per second, a Speed drive reads as the curve's left
    /// and right ends.
    pub speed_range: [f32; 2],
}

/// The four v1 forces — exactly the set with closed-form integrals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forces {
    /// px per second², positive down. **Down stays down**: gravity is
    /// the one force with a direction of its own, and giving it a depth
    /// component would be inventing a control the note does not ask for.
    pub gravity: f32,
    /// The air's own speed, px per second, on all three axes. Wind acts
    /// **through** drag: with `drag` at 0 it does nothing at all, which is the
    /// documented behaviour.
    pub wind: [f32; 3],
    /// Exponential approach of the particle's speed towards the wind's, per
    /// second.
    pub drag: f32,
    /// Displacement magnitude, px.
    pub turbulence: f32,
    /// Spatial wavelength of the noise, px.
    pub turbulence_scale: f32,
    /// Evolution rate against age, Hz.
    pub turbulence_speed: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PointsParams {
    pub emitter: Emitter,
    pub particle: ParticleLook,
    pub forces: Forces,
    /// Max particles: the most that may be **live** at once. Over
    /// budget, the newest by birth index survive.
    pub cap: u32,
    pub seed: u32,
    /// Where the composition's camera puts a particle that is off the layer's
    /// plane. [`Projection::FLAT`] — the default — is a 2D layer, and
    /// is what [`crate::fx::effects::particulate::Particulate::points`] hands
    /// back, because a bag of parameters cannot know what the comp is looking
    /// with. The renderer and the driver walk fill it in with
    /// [`projected`](Self::projected).
    pub projection: Projection,
    pub edge: Edge,
    /// How far past the frame's edge a particle may go before [`Edge`]
    /// acts, px.
    pub margin: f32,
    /// The frame's width and height, px, in the layer's own plane. Nought,
    /// which a bag of parameters hands back, is no frame and no edge; the
    /// caller that knows the picture fills it in with
    /// [`framed`](Self::framed).
    pub frame: [f32; 2],
}

impl PointsParams {
    #[must_use]
    pub fn projected(mut self, projection: Projection) -> Self {
        self.projection = projection;
        self
    }

    #[must_use]
    pub fn framed(mut self, w: f32, h: f32) -> Self {
        self.frame = [w, h];
        self
    }

    /// The edge's rectangle, `[left, top, right, bottom]` px, or `None` when
    /// there is no edge to act at.
    fn edge_box(&self) -> Option<[f32; 4]> {
        let [w, h] = self.frame;
        (self.edge != Edge::None && w > 0.0 && h > 0.0).then(|| {
            let m = self.margin;
            [-m, -m, w + m, h + m]
        })
    }
}

/// One frame's particles, structure-of-arrays — the CPU form of the stream
/// (particulate.md §4, `Vec3`).
///
/// The GPU form is the same attributes in buffers; `count` there is what
/// [`len`](Self::len) is here, because a length beside a `Vec` would be a
/// second truth about one number. Every array is the same length and indexed
/// alike: entry *i* of each describes one particle, ordered by **birth index
/// ascending**, which is a fact of the evaluation rather than an artefact of
/// how it was scheduled.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PointsStream {
    /// px in the layer's own three axes, this frame (closed form plus
    /// turbulence) — **unprojected**. A consumer that has not declared
    /// 3D awareness reads [`projected`](Self::projected) instead.
    pub position: Vec<[f32; 3]>,
    /// px per second — the analytic speed plus turbulence's own rate of change.
    pub speed: Vec<[f32; 3]>,
    /// Seconds since birth.
    pub age: Vec<f32>,
    /// This particle's whole lifetime, seconds, so a consumer can normalise the
    /// age without re-deriving the per-particle jitter.
    pub life: Vec<f32>,
    /// px, after Size over life.
    pub size: Vec<f32>,
    /// Radians, after Spin and Align to motion.
    pub rotation: Vec<f32>,
    /// Premultiplied scene-linear RGBA, after the over-life blends.
    pub colour: Vec<[f32; 4]>,
    /// The **birth index** — stable across frames, and what makes trails
    /// possible. There is no separate id space (particulate.md §4).
    pub id: Vec<u64>,
    /// The camera the stream was evaluated under — carried on the
    /// stream itself so that "where does particle *i* appear?" is one call and
    /// not a second thing to thread beside it. [`Projection::FLAT`] on a 2D
    /// layer, and in the driver walk's px@comp evaluation of a 2D layer.
    pub projection: Projection,
    /// How far each point's size is stretched across and down, in its own
    /// turned frame. 1 is unstretched. **Empty means no point is**, which is
    /// what every producer hands out.
    pub stretch: Vec<[f32; 2]>,
    /// Which points are picked, 1 or 0, for the effects that act on only some
    /// of a stream. **Empty means all of them.**
    pub pick: Vec<f32>,
    /// A number each point carries for the effects below to read: which of
    /// several layers to stamp, how far to offset it in time, where it comes
    /// in an order. **Empty means its place in the stream.**
    pub index: Vec<f32>,
    /// The named columns: a value for each point under a name an effect
    /// gave it, for the effects below to read by that name. Never more than
    /// [`NAMED_MAX`] of them. Written through [`named_mut`](Self::named_mut)
    /// and read through [`column`](Self::column) and [`read`](Self::read).
    pub named: Vec<Named>,
    /// How many of this stream's pixels make one px@comp, which is what the
    /// `@x`, `@y`, `@z` and `@size` names are read in at any preview size.
    /// **Nought means 1**, which is what a stream made in px@comp carries.
    pub px_scale: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named {
    pub name: String,
    /// How many of a point's four numbers are its value: 1 for a number, 2
    /// for an offset across and down, 4 for a colour. The rest are 0. Nought
    /// is a name two joined streams held at different widths, which reads
    /// nothing.
    pub width: u8,
    pub values: Vec<[f32; 4]>,
}

/// The most named columns one stream carries, which is far more than a
/// stack of effects writes. A new name past it is not written.
pub const NAMED_MAX: usize = 64;

/// What a name reads, found once so a walk over the points does not look
/// the name up again. It holds for the stream it came from, and for a copy
/// of that stream with points dropped or reordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The number each point carries, which is what an empty name means.
    Number,
    Named(usize),
    /// The names starting with `@`, worked out from the point itself.
    Index,
    Id,
    X,
    Y,
    Z,
    Count,
    IndexNorm,
    Rand01,
    Size,
    Age,
    Picked,
    Nothing,
}

/// Whether an entry produces a points stream, and so wants the birth schedule
/// threaded beside its op (points-stream.md §3.3).
///
/// **One predicate, so one order.** The draw builder fills a schedule per op
/// that answers yes and the render walk consumes one per op that answers yes;
/// two rules spelled two ways would hand a schedule to whichever effect
/// happened to sit above. It lives here rather than on `Signature` because the
/// rule belongs to this programme, not to the shape of a registry entry.
#[must_use]
pub fn wants_schedule(sig: crate::fx::registry::Signature) -> bool {
    sig.outputs()
        .iter()
        .any(|p| p.ty == crate::fx::schema::PortType::Points)
}

#[must_use]
pub fn consumes_points(sig: crate::fx::registry::Signature) -> bool {
    sig.inputs()
        .iter()
        .any(|p| p.ty == crate::fx::schema::PortType::Points)
}

/// Whether an entry wants a [`PointsSchedule`] threaded beside its op at all —
/// because it produces points, consumes them, or both.
///
/// **One predicate, so one order**, which is why this exists as a function
/// rather than as an `||` written out at each site: the draw builder fills a
/// carriage per op that answers yes and the render walk consumes one per op
/// that answers yes, and two rules spelled two ways would hand a carriage to
/// whichever effect happened to sit above.
#[must_use]
pub fn wants_carriage(sig: crate::fx::registry::Signature) -> bool {
    wants_schedule(sig) || consumes_points(sig)
}

/// [`wants_carriage`] for an entry: its signature's reasons, or
/// that it reads a Text layer's look, which rides in the same carriage. The
/// one test the builder and the walk both ask, so their slots line up.
#[must_use]
pub fn wants_carriage_of(def: &dyn crate::fx::registry::EffectDef) -> bool {
    wants_carriage(def.signature()) || def.reads_text_layer() || def.reads_clone_shapes()
}

#[must_use]
pub fn keeps_its_picture(match_name: &str) -> bool {
    matches!(
        match_name,
        "scatter" | "emit_from_image" | "particulate" | "audio_spectrum"
    )
}

/// A mask path in the raster the frame is being drawn at.
///
/// A polyline is flattened in **px@comp** — deliberately, so the same document
/// gives the same curve at any preview divisor — and every other
/// distance the closed forms read has already been multiplied by the raster
/// factor on its way through the bag. One place does the same to the path, so
/// the two render paths cannot come to scale it differently.
#[must_use]
pub fn scale_path(poly: &MaskPolyline, px_scale: f32) -> MaskPolyline {
    let k = px_scale.max(1e-6);
    MaskPolyline {
        points: poly.points.iter().map(|p| [p[0] * k, p[1] * k]).collect(),
        arc: poly.arc.iter().map(|a| a * k).collect(),
        closed: poly.closed,
        // Both are px@comp distances like the points themselves, so they take
        // the same factor — a scaled path whose feather stayed put would soften
        // by a different amount at every preview divisor.
        feather: poly.feather * k,
        expansion: poly.expansion * k,
        corners: poly.corners.clone(),
    }
}

/// The path a points effect on `owner` follows on `target` at comp time `t`:
/// its shapes' outline after any modifiers, or else its first mask, in
/// `owner`'s pixels at composition scale. `target` may be `owner` itself.
/// Empty when it has neither, or is turned edge-on to `owner`.
#[must_use]
pub fn layer_path(
    comp: &crate::model::Composition,
    owner: &crate::model::Layer,
    target: &crate::model::Layer,
    t: f64,
    context: &crate::expression::ExpressionContext,
) -> MaskPolyline {
    use crate::model::LayerKind;
    let at = crate::expression::space::clock(comp, None, t);
    let lt = crate::time::layer_time(at(target), target.start_offset.0);
    let own = crate::expression::ExpressionContext {
        comp: Some(comp.id),
        ..context.clone()
    };
    let _on = crate::expression::OnLayer::reading(own, target, at(target));
    let line = match &target.kind {
        LayerKind::Shape { contents } => crate::shape::outline_at(contents, lt),
        _ => crate::mask::mask_path_at(&target.masks, None, true, lt),
    };
    if target.id == owner.id || line.is_empty() {
        return line;
    }
    let read = crate::expression::space::reader(context, comp.id, &at);
    let world = |l: &crate::model::Layer| {
        crate::expression::space::space(context, comp, l, &at, &read).world
    };
    let Some(back) = world(owner).invert() else {
        return MaskPolyline::default();
    };
    let to_owner = world(target).within(&back);
    let points: Vec<[f32; 2]> = line
        .points
        .iter()
        .map(|p| {
            let (x, y, _) = to_owner.point((f64::from(p[0]), f64::from(p[1]), 0.0));
            [x as f32, y as f32]
        })
        .collect();
    if points.iter().flatten().any(|v| !v.is_finite()) {
        return MaskPolyline::default();
    }
    // Measured again in the new place, keeping the steps with no length that
    // join one path of a run to the next.
    let mut arc = Vec::with_capacity(points.len());
    for i in 0..points.len() {
        let step = match i {
            0 => 0.0,
            _ if line.starts_path(i) => 0.0,
            _ => {
                let (a, b) = (points[i - 1], points[i]);
                (b[0] - a[0]).hypot(b[1] - a[1])
            }
        };
        arc.push(arc.last().copied().unwrap_or(0.0) + step);
    }
    MaskPolyline {
        points,
        arc,
        ..line
    }
}

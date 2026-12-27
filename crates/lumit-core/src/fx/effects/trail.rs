//! Trail: where every point of a stream has been, drawn by asking the
//! producer again rather than by remembering.
//!
//! **In plain terms.** Wire a producer's teal Points socket into this effect and
//! each point grows a tail: a line of dots, or one connected ribbon, running
//! back through the places it was a moment ago and fading as it goes.
//!
//! **Nothing is stored, ever.** A frame that depended on the frame before it
//! cannot be scrubbed to, cannot be rendered out of order, and cannot promise
//! that two renders agree. So Trail evaluates the producer's stream **again**,
//! at `t − k·Spacing`, once per sample, and reads each point's older self out of
//! the answer.
//!
//! **Points are matched by `id`.** A point with no older self simply has a
//! shorter tail: it was not born yet.

use crate::fx::points::{self, PointsStream};
use crate::fx::{
    params::ParamId, params::Params, params::Value, registry::EffectDef, registry::EffectMetadata,
    registry::ResolveCx, registry::Signature, schema::EffectSchema, schema::EnabledCond,
    schema::EnabledWhen, schema::Port, schema::PortType,
};
use lumit_fx_macros::Effect;
use rayon::prelude::*;
use std::borrow::Cow;

pub const POINTS_PORT: &str = "points";

/// What this effect consumes. Not `three_d`: a trail is a line drawn on the
/// layer's own flat picture, so what it wants of a point is where the camera
/// puts it — which is what a 2D reading answers.
const POINTS_IN: &[Port] = &[Port::new(POINTS_PORT, "Points", PortType::Points)];

pub const TRAIL_ENABLED_WHEN: &[EnabledWhen] = &[EnabledWhen {
    param: "colour",
    on: "point_colour",
    cond: EnabledCond::BoolIs(false),
}];

const SMOOTH_PIECES: usize = 6;

/// How many pieces a run is cut into for how far its curve bows away from the
/// straight line, as a share of that line's length. It comes to about a piece
/// for every 8 degrees the run turns. A straight run stays one piece, since
/// every join between two soft capsules shows a little.
const PIECES_PER_BOW: f32 = 57.0;

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

/// The point `t` of the way from `b` to `c`, on the curve that also runs
/// through `a` before them and `d` after.
fn catmull_rom(a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|x| {
        let (a, b, c, d) = (a[x], b[x], c[x], d[x]);
        0.5 * (2.0 * b
            + (c - a) * t
            + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
            + (3.0 * b - a - 3.0 * c + d) * t * t * t)
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrailStyle {
    #[default]
    Dots,
    Segments,
    Smooth,
}

impl TrailStyle {
    pub const OPTIONS: &'static [&'static str] = &["Dots", "Segments", "Smooth"];

    /// The style for a stored Choice index; anything unknown is Dots, the
    /// declared default (a document from a newer build renders).
    #[must_use]
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => TrailStyle::Segments,
            2 => TrailStyle::Smooth,
            _ => TrailStyle::Dots,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "trail",
    label = "Trail",
    version = 1,
    category = Points,
    // Heavier than its siblings: every sample is another whole evaluation of
    // the producer's stream.
    cost = Heavy,
    roi = FullFrame,
    premultiplied = true,
    // Not seeded: nothing here is a function of time under constant parameters.
    // The producer's stream is, and that is the producer's own declaration.
    seeded = false,
    enabled_when = TRAIL_ENABLED_WHEN,
)]
pub struct Trail {
    /// How many places back a tail is drawn through, **including where the
    /// point is now** — so 1 is the point itself and no tail at all.
    #[counter(
        label = "Samples",
        min = 1,
        max = 64,
        default = 8,
        hard_min = 1,
        hard_max = 256,
        unit = Raw
    )]
    pub back_samples: i32,

    /// How far apart in time those places are, seconds of layer time. A comp
    /// frame is the natural setting and the default is close to one.
    #[slider(
        label = "Spacing",
        min = 0.001,
        max = 1.0,
        default = 0.033,
        hard_min = 0.001,
        unit = Seconds
    )]
    pub back_step: f32,

    /// Dots, one connected ribbon, or that ribbon with its corners rounded
    /// ([`TrailStyle`]).
    #[choice(label = "Style", options = *TrailStyle::OPTIONS, default = 0)]
    pub style: u32,

    /// Multiplies each point's own size, per cent — the diameter of a dot, or
    /// the thickness of a segment.
    #[slider(min = 0.0, max = 400.0, default = 60.0, hard_min = 0.0, unit = Percent)]
    pub scale: f32,

    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub feather: f32,

    /// How far the far end of a tail fades, per cent: at 100 the oldest sample
    /// is invisible and the tail dies away, at 0 the whole tail is as solid as
    /// the point.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 100.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Percent
    )]
    pub fade: f32,

    /// How the fade is spread along the tail. 1 fades evenly, more holds the
    /// tail solid near the point and drops away late, and less fades it
    /// straight away.
    #[slider(
        label = "Fade power",
        min = 0.1,
        max = 4.0,
        default = 1.0,
        hard_min = 0.01,
        unit = Raw
    )]
    pub fade_power: f32,

    /// Draw each tail in its point's own colour. Off, every tail takes Colour
    /// and keeps only the point's opacity.
    #[toggle(label = "Use point colour", default = true)]
    pub point_colour: bool,

    #[colour(default = [1.0, 1.0, 1.0, 1.0], max = 4.0)]
    pub colour: [f32; 4],

    /// The most **points** that may grow a tail. A stream longer than this is
    /// trimmed to its newest by birth index. Not animatable — it is a capacity
    /// declaration.
    #[counter(
        label = "Max trails",
        min = 1,
        max = 200_000,
        default = 2_000,
        hard_min = 1,
        hard_max = points::CAP_HARD,
        unit = Raw
    )]
    pub max_trails: i32,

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

impl Trail {
    /// The raster factor, for the one input the declaration cannot scale: a
    /// stream read off a wire is in px@comp and has to be rearranged into the
    /// pixels the frame is drawn at.
    pub const DERIVED_PX_SCALE: ParamId = ParamId::new("derived.px_scale");

    #[must_use]
    pub fn px_scale_of(p: Params<'_>) -> f32 {
        p.float(Self::DERIVED_PX_SCALE, 1.0)
    }

    /// How many samples back the carriage should evaluate, and how far apart —
    /// the two numbers the **draw builder** reads off this effect's stored rows
    /// before any bag exists (points-stream.md §3.3).
    ///
    /// Named by their parameter ids rather than by this effect's name, the way
    /// a producer's birth scan is found by its `emit_rate` row: a later
    /// consumer that wants the same back-samples declares the same two ids and
    /// needs no edit to the builder.
    pub const SAMPLES_PARAM: &'static str = "back_samples";
    pub const STEP_PARAM: &'static str = "back_step";

    /// The tail, drawn: every sample of every point that has one, and — for
    /// Segments — where each dab's capsule runs back to.
    ///
    /// `samples[0]` is this frame and `samples[k]` is `k` steps into the past,
    /// all in the units the caller wants out (px@comp for a reader, raster
    /// pixels for a draw). Fewer samples than Samples asks for is not an error:
    /// a shorter tail is what a shorter list means.
    #[must_use]
    pub fn tail(self, samples: &[PointsStream]) -> (PointsStream, Vec<[f32; 3]>) {
        let mut out = PointsStream {
            projection: samples
                .first()
                .map_or_else(Default::default, |s| s.projection),
            ..PointsStream::default()
        };
        let mut tails: Vec<[f32; 3]> = Vec::new();
        let Some(head) = samples.first() else {
            return (out, tails);
        };
        let by_id: Vec<Cow<'_, PointsStream>> = samples
            .iter()
            .map(|s| {
                let mut s = Cow::Borrowed(s);
                if !s.id.is_sorted() {
                    s.to_mut().sort_by_id();
                }
                s
            })
            .collect();
        // The points that grow a tail at all: the newest by birth index, which
        // is the cap rule the whole family applies.
        let mut heads = head.clone();
        heads.keep_newest(self.max_trails.clamp(0, points::CAP_HARD as i32) as usize);
        let wanted =
            (self.back_samples.clamp(1, points::CAP_HARD as i32) as usize).min(samples.len());
        let scale = (self.scale / 100.0).max(0.0);
        let fade = (self.fade / 100.0).clamp(0.0, 1.0);
        let style = TrailStyle::from_code(self.style);
        let segments = style != TrailStyle::Dots;
        // Smooth draws several dabs where Segments draws one, and fewer of
        // them when that many would be more than the stream may hold.
        let pieces = if style == TrailStyle::Smooth {
            let room = points::CAP_HARD as usize / (heads.len() * wanted).max(1);
            room.clamp(1, SMOOTH_PIECES)
        } else {
            1
        };
        let power = self.fade_power.max(0.0);
        // Premultiplied, as every colour in the working space is.
        let a = self.colour[3];
        let flat = [
            self.colour[0] * a,
            self.colour[1] * a,
            self.colour[2] * a,
            a,
        ];
        // The far end's own share of the point's alpha; the near end keeps all
        // of it. One sample is the near end and nothing else, so it never
        // divides by nought.
        let last = (wanted.saturating_sub(1)).max(1) as f32;

        // **Oldest first**, so the near end of a tail lands on top of the far
        // end. Inside a sample, `id` order, which the stream already carries.
        let run = |k: usize, piece: usize| -> (PointsStream, Vec<[f32; 3]>) {
            let mut out = PointsStream::default();
            let mut tails: Vec<[f32; 3]> = Vec::new();
            let Some(past) = by_id.get(k).map(Cow::as_ref) else {
                return (out, tails);
            };
            // Where each dab's capsule runs back to: the sample before this one
            // in time, which for Dots and for the far end is the dab itself.
            let older = segments
                .then(|| by_id.get(k + 1).map(Cow::as_ref))
                .flatten();
            // Smooth also reads the sample either side of the run, to know
            // which way the tail is bending.
            let smooth = pieces > 1;
            let newer = if smooth && k > 0 {
                by_id.get(k - 1).map(Cow::as_ref)
            } else {
                None
            };
            let oldest = if smooth {
                by_id.get(k + 2).map(Cow::as_ref)
            } else {
                None
            };
            let mut cursor = 0usize;
            let mut older_cursor = 0usize;
            let mut newer_cursor = 0usize;
            let mut oldest_cursor = 0usize;
            let place = |s: Option<&PointsStream>, id: u64, cursor: &mut usize| {
                let s = s?;
                PointsStream::seek_id(s, id, cursor).map(|m| s.position[m])
            };
            for i in 0..heads.len() {
                let id = heads.id[i];
                let Some(j) = PointsStream::seek_id(past, id, &mut cursor) else {
                    continue;
                };
                let at = past.position[j];
                let back = place(older, id, &mut older_cursor);
                // The far end has nowhere to run back to, so it is one
                // dab however many pieces a run has.
                if back.is_none() && piece > 0 {
                    continue;
                }
                let (head, tail, own) = match back {
                    Some(back) if pieces > 1 => {
                        let before = place(newer, id, &mut newer_cursor).unwrap_or(at);
                        let after = place(oldest, id, &mut oldest_cursor).unwrap_or(back);
                        let curve = |t: f32| catmull_rom(before, at, back, after, t);
                        let straight = [0, 1, 2].map(|x| 0.5 * (at[x] + back[x]));
                        let bow = apart(curve(0.5), straight) / apart(at, back).max(1e-6);
                        let own = ((PIECES_PER_BOW * bow).ceil() as usize).clamp(1, pieces);
                        if piece >= own {
                            continue;
                        }
                        let t = |piece: usize| piece as f32 / own as f32;
                        (curve(t(piece)), curve(t(piece + 1)), own)
                    }
                    _ => (at, back.unwrap_or(at), 1),
                };
                let along = (k as f32 + piece as f32 / own as f32) / last;
                let along = along.min(1.0);
                let dim = 1.0
                    - fade
                        * if power == 1.0 {
                            along
                        } else {
                            along.powf(power)
                        };
                let colour = if self.point_colour {
                    past.colour[j]
                } else {
                    flat.map(|c| c * past.colour[j][3])
                };
                out.position.push(head);
                out.speed.push(past.speed[j]);
                out.age.push(past.age[j]);
                out.life.push(past.life[j]);
                out.size.push(past.size[j] * scale);
                out.rotation.push(past.rotation[j]);
                out.colour.push([
                    colour[0] * dim,
                    colour[1] * dim,
                    colour[2] * dim,
                    colour[3] * dim,
                ]);
                out.id.push(id);
                if segments {
                    tails.push(tail);
                }
            }
            (out, tails)
        };
        let runs: Vec<(usize, usize)> = (0..wanted)
            .rev()
            .flat_map(|k| (0..pieces).rev().map(move |piece| (k, piece)))
            .collect();
        let made: Vec<(PointsStream, Vec<[f32; 3]>)> = runs
            .into_par_iter()
            .map(|(k, piece)| run(k, piece))
            .collect();
        for (part, ends) in made {
            out.append(&part);
            tails.extend(ends);
        }
        (out, tails)
    }

    #[must_use]
    pub fn draw_style(self) -> points::DrawStyle {
        points::DrawStyle {
            // A capsule is a disc when its tail is its head, so the mode is the
            // disc's either way and the geometry is in the tails.
            mode: points::RenderMode::Disc,
            feather: (self.feather / 100.0).clamp(0.0, 1.0),
            // Not Particulate's Streak: that one asks the *evaluation* for a
            // tail at an age offset. This one already has its own.
            streak_seconds: 0.0,
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

/// **No CPU reference through the trait**: what it draws is a stream and a
/// camera, neither of which is a number in the bag
/// [`apply_cpu`](EffectDef::apply_cpu) is handed. The §1.6 oracle is
/// [`Trail::tail`] with [`points::raster::draw_stream`].
pub struct TrailDef;

impl EffectDef for TrailDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Trail as EffectMetadata>::SCHEMA
    }

    fn signature(&self) -> Signature {
        Signature::Image {
            inputs: POINTS_IN,
            extra: &[],
        }
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        push(Trail::DERIVED_PX_SCALE, Value::Float(cx.px_scale));
    }
}

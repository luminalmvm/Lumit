//! Timewarp: shows the layer at another time, as an effect, so it retimes a
//! precomp or everything under an adjustment layer as readily as footage.
//!
//! The time it shows is set by a Speed, read from the start of the layer, or
//! keyframed straight as a Source frame. Between two frames of its input it
//! holds the earlier one, mixes the two, or makes the frame in between from the
//! motion it measures (Pixel motion), and that motion can smear the result as a
//! shutter would.
//!
//! The input is the layer as the effects above Timewarp leave it, built again
//! at the moments [`TimewarpDef::own_moments`] names
//! ([`crate::fx::moments`]). Frames are counted at the composition's rate, or
//! at Input rate when one is set, so footage shot faster than the composition
//! can show every frame it has.

use crate::anim::Animation;
use crate::fx::markers::MarkerContext;
use crate::fx::{
    moments::OwnMoments, params::ParamId, params::Params, params::Value, presets::EffectPreset,
    presets::PresetValue, registry::EffectDef, registry::EffectMetadata, registry::ResolveCx,
    schema::EffectSchema, schema::EnabledWhen, schema::ParamGroup,
};
use crate::model::{EffectInstance, EffectValue};
use lumit_fx_macros::Effect;

pub const TIMEWARP_GROUPS: &[ParamGroup] = &[
    ParamGroup {
        label: "",
        params: &["speed"],
        collapsed: false,
        visible_when: Some(("adjust", &[0])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "",
        params: &["source_frame"],
        collapsed: false,
        visible_when: Some(("adjust", &[1])),
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Motion",
        params: &["quality", "smoothness"],
        collapsed: false,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Motion blur",
        params: &["motion_blur", "shutter_angle", "samples"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
    ParamGroup {
        label: "Input",
        params: &["input_rate"],
        collapsed: true,
        visible_when: None,
        visible_when_lens_elements: None,
    },
];

pub const TIMEWARP_ENABLED_WHEN: &[EnabledWhen] = &[
    EnabledWhen::switched("shutter_angle", "motion_blur"),
    EnabledWhen::switched("samples", "motion_blur"),
];

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "timewarp",
    label = "Timewarp",
    version = 1,
    enabled_when = TIMEWARP_ENABLED_WHEN,
    category = Temporal,
    cost = Heavy,
    roi = FullFrame,
    // What it shows moves with the clock under fixed controls.
    seeded = true,
    groups = TIMEWARP_GROUPS,
)]
pub struct Timewarp {
    #[choice(label = "Adjust time by", options = ["Speed", "Source frame"], default = 0)]
    pub adjust: u32,

    /// Per cent of real time, read from the start of the layer. 50 by default,
    /// so the effect shows something when it is added. Negative runs back.
    #[slider(
        min = -400.0,
        max = 400.0,
        default = 50.0,
        hard_min = -10000.0,
        hard_max = 10000.0,
        unit = Percent
    )]
    pub speed: f32,

    /// The frame of the input shown now, at the composition's rate. Keyframed,
    /// it is a time remap curve.
    #[slider(label = "Source frame", min = 0.0, max = 300.0, default = 0.0, unit = Frames)]
    pub source_frame: f32,

    #[choice(options = ["Whole frames", "Frame mix", "Pixel motion"], default = 2)]
    pub method: u32,

    #[choice(options = ["Draft", "Normal", "High"], default = 1)]
    pub quality: u32,

    /// How smooth the measured motion is kept: high tears less, low keeps
    /// edges between moving things sharper.
    #[slider(
        min = 0.0,
        max = 100.0,
        default = 50.0,
        hard_min = 0.0,
        hard_max = 100.0,
        unit = Raw
    )]
    pub smoothness: f32,

    #[toggle(label = "Motion blur", default = false)]
    pub motion_blur: bool,

    /// How long the shutter is open, degrees of one frame.
    #[slider(
        label = "Shutter angle",
        min = 0.0,
        max = 720.0,
        default = 180.0,
        hard_min = 0.0,
        hard_max = 3600.0,
        unit = Degrees
    )]
    pub shutter_angle: f32,

    #[slider(min = 2.0, max = 64.0, default = 16.0, hard_min = 2.0, hard_max = 64.0, unit = Raw)]
    pub samples: f32,

    /// Frames a second the input is counted in. 0 is the composition's rate;
    /// footage shot faster than the composition shows all its frames at its
    /// own.
    #[slider(
        label = "Input rate",
        min = 0.0,
        max = 120.0,
        default = 0.0,
        hard_min = 0.0,
        hard_max = 1000.0,
        unit = Raw
    )]
    pub input_rate: f32,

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimewarpMethod {
    WholeFrames,
    FrameMix,
    PixelMotion,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimewarpParams {
    pub method: TimewarpMethod,
    /// How far from the first moment towards the second the picture sits.
    pub phase: f32,
    /// Streak length as a share of the motion between the two moments, 0 for
    /// no motion blur.
    pub shutter: f32,
    pub samples: i32,
    /// Divide the picture by this before measuring its motion.
    pub divisor: u32,
    /// The motion measurement's detail, as `retime::VectorDetail` codes.
    pub detail: u32,
    pub smoothness: f32,
    /// 0..1, blended against the input at the frame's own time.
    pub mix: f32,
}

/// The layer time Timewarp shows at layer time `lt`, never before the layer's
/// start. Speed is read from the start of the layer, so a keyframed Speed is a
/// ramp. `None` when the instance carries neither row.
#[must_use]
pub fn source_time(e: &EffectInstance, lt: f64, comp_fps: f64, start: f64) -> Option<f64> {
    let fps = comp_fps.max(1.0);
    let t = match e.param("adjust") {
        Some(EffectValue::Choice(1)) => start + e.float_at("source_frame", lt)? / fps,
        _ => match e.param("speed") {
            Some(EffectValue::Float(p)) if matches!(p.animation, Animation::Keyframed(_)) => {
                start + (p.run(lt) - p.run(start)) / 100.0
            }
            Some(EffectValue::Float(p)) => start + p.value_at(lt) * (lt - start) / 100.0,
            _ => return None,
        },
    };
    Some(if t.is_finite() { t.max(start) } else { start })
}

/// How fast the shown time moves at `lt`, input seconds a second.
#[must_use]
pub fn rate_of_change(e: &EffectInstance, lt: f64, comp_fps: f64, start: f64) -> f64 {
    let h = 0.5 / comp_fps.max(1.0);
    let at = |t| source_time(e, t, comp_fps, start).unwrap_or(start);
    // One-sided at the very start, where the time is held at the layer's start.
    let (t0, t1) = if lt - h < start {
        (lt, lt + h)
    } else {
        (lt - h, lt + h)
    };
    (at(t1) - at(t0)) / (t1 - t0)
}

impl Timewarp {
    /// How far between its two moments the picture sits, worked out at resolve
    /// time from the clock rather than declared.
    pub const DERIVED_PHASE: ParamId = ParamId::new("derived.phase");
    /// How many frames of the input pass a frame, for the motion blur.
    pub const DERIVED_ADVANCE: ParamId = ParamId::new("derived.advance");

    #[must_use]
    pub fn packed_from(p: Params<'_>) -> TimewarpParams {
        Self::read(p).packed(
            p.float(Self::DERIVED_PHASE, 0.0),
            f64::from(p.float(Self::DERIVED_ADVANCE, 0.0)),
        )
    }

    /// The numbers the GPU pass reads, with the moments' phase and how fast the
    /// shown time moves through the input, input frames a frame.
    #[must_use]
    pub fn packed(self, phase: f32, advance: f64) -> TimewarpParams {
        let (divisor, detail) = match self.quality {
            0 => (4, 0),
            2 => (1, 2),
            _ => (2, 1),
        };
        let shutter = if self.motion_blur {
            (f64::from(self.shutter_angle.max(0.0)) / 360.0 * advance.abs()) as f32
        } else {
            0.0
        };
        TimewarpParams {
            method: match self.method {
                0 => TimewarpMethod::WholeFrames,
                1 => TimewarpMethod::FrameMix,
                _ => TimewarpMethod::PixelMotion,
            },
            phase,
            shutter,
            samples: self.samples.round().clamp(2.0, 64.0) as i32,
            divisor,
            detail,
            smoothness: self.smoothness.clamp(0.0, 100.0),
            mix: (self.mix / 100.0).clamp(0.0, 1.0),
        }
    }
}

/// The CPU half of Frame mix, and of Pixel motion where neither frame can say
/// what a pixel is: the two moments crossfaded. The WGSL twin is the same
/// expression.
pub fn timewarp_mix(a: &mut [f32], b: &[f32], phase: f32) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += (y - *x) * phase;
    }
}

struct Plane<'a> {
    px: &'a [f32],
    w: usize,
    h: usize,
}

impl Plane<'_> {
    fn load(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.w as i64 - 1) as usize;
        let y = y.clamp(0, self.h as i64 - 1) as usize;
        let i = (y * self.w + x) * 4;
        match self.px.get(i..i + 4) {
            Some(p) => [p[0], p[1], p[2], p[3]],
            None => [0.0; 4],
        }
    }

    /// Bilinear, edge-clamped, on pixel-centre coordinates.
    fn sample(&self, x: f32, y: f32) -> [f32; 4] {
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let (fx, fy) = (x.floor(), y.floor());
        let (tx, ty) = (x - fx, y - fy);
        let (x0, y0) = (fx as i64, fy as i64);
        let lerp = |p: [f32; 4], q: [f32; 4], t: f32| -> [f32; 4] {
            std::array::from_fn(|c| p[c] * (1.0 - t) + q[c] * t)
        };
        let top = lerp(self.load(x0, y0), self.load(x0 + 1, y0), tx);
        let bot = lerp(self.load(x0, y0 + 1), self.load(x0 + 1, y0 + 1), tx);
        lerp(top, bot, ty)
    }
}

const OFF_ABS: f32 = 3.0;
const OFF_REL: f32 = 0.05;
const OFF_MOST: f32 = 4.0;
const SHARE_FLOOR: f32 = 1e-4;
const PATCH_ROWS: f32 = 180.0;
const PATCH_FALL: f32 = 0.14;
const NO_BETTER: [f32; 2] = [0.8, 1.4];
const APART: [f32; 2] = [0.02, 0.06];
const DIFFER: [f32; 2] = [0.04, 0.08];
const AT_ODDS: [f32; 2] = [0.3, 0.6];

#[derive(Clone, Copy)]
struct Passing {
    m: [f32; 2],
    off: [f32; 2],
    there: [f32; 2],
    bad: f32,
}

fn len(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn along(at: [f32; 2], m: [f32; 2], by: f32) -> [f32; 2] {
    [at[0] + by * m[0], at[1] + by * m[1]]
}

fn smoothstep(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn brightness([r, g, b, _]: &[f32; 4]) -> f32 {
    (0.2126 * r + 0.7152 * g + 0.0722 * b).max(0.0).sqrt()
}

fn at_odds(ends: [&[f32; 4]; 2], made: &[f32; 4], plain: &[f32; 4]) -> f32 {
    let differ = (brightness(ends[0]) - brightness(ends[1])).abs();
    let ratio = differ / (brightness(made) - brightness(plain)).abs().max(1e-3);
    smoothstep(DIFFER[0], DIFFER[1], differ) * smoothstep(AT_ODDS[0], AT_ODDS[1], ratio)
}

fn motion_fails(
    lit: [&[f32]; 2],
    (w, h): (usize, usize),
    here: [usize; 2],
    [sent, met]: [[f32; 2]; 2],
) -> f32 {
    let last = [w as f32 - 1.0, h as f32 - 1.0];
    let within = |p: [f32; 2]| (0..2).all(|k| (0.0..=last[k]).contains(&p[k]));
    let read = |plane: &[f32], x: usize, y: usize| {
        plane
            .get(y.min(h - 1) * w + x.min(w - 1))
            .copied()
            .unwrap_or(0.0)
    };
    let between = |plane: &[f32], [x, y]: [f32; 2]| {
        let (left, top) = (x.floor() as usize, y.floor() as usize);
        let (tx, ty) = (x - x.floor(), y - y.floor());
        let row = |y: usize| read(plane, left, y) * (1.0 - tx) + read(plane, left + 1, y) * tx;
        row(top) * (1.0 - ty) + row(top + 1) * ty
    };
    let start = sent.map(f32::round_ties_even);
    let across: [f32; 2] = std::array::from_fn(|k| start[k] - sent[k] + met[k]);
    let step = (h as f32 / PATCH_ROWS).max(1.0);
    let (mut moved, mut still, mut total) = (0.0f32, 0.0f32, 0.0f32);
    for (i, j) in (-2i32..=2).flat_map(|j| (-2i32..=2).map(move |i| (i, j))) {
        if (i + j) & 1 != 0 {
            continue;
        }
        let by = [i, j].map(|v| (step * v as f32).round_ties_even());
        let [p, q] = [start, across].map(|end| [end[0] + by[0], end[1] + by[1]]);
        if !within(p) || !within(q) {
            continue;
        }
        let weight = (-PATCH_FALL * (i * i + j * j) as f32).exp();
        let held: [usize; 2] =
            std::array::from_fn(|k| (here[k] as f32 + by[k]).clamp(0.0, last[k]) as usize);
        let one = read(lit[0], p[0] as usize, p[1] as usize);
        moved += weight * (one - between(lit[1], q)).abs();
        still += weight * (read(lit[0], held[0], held[1]) - read(lit[1], held[0], held[1])).abs();
        total += weight;
    }
    let ratio = moved / still.max(1e-3);
    smoothstep(NO_BETTER[0], NO_BETTER[1], ratio)
        * smoothstep(APART[0], APART[1], moved / total.max(1.0))
}

fn cubic(t: f32) -> [f32; 4] {
    let (t2, t3) = (t * t, t * t * t);
    [
        0.5 * (2.0 * t2 - t3 - t),
        0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
        0.5 * (4.0 * t2 - 3.0 * t3 + t),
        0.5 * (t3 - t2),
    ]
}

impl Plane<'_> {
    fn motion(&self, at: [f32; 2]) -> [f32; 2] {
        let f = self.sample(at[0], at[1]);
        [f[0], f[1]]
    }

    fn holds(&self, at: [f32; 2]) -> bool {
        let inside = |v: f32, n: usize| (-0.5..=n as f32 - 0.5).contains(&v);
        inside(at[0], self.w) && inside(at[1], self.h)
    }

    fn sharp(&self, at: [f32; 2]) -> [f32; 4] {
        let x = at[0].clamp(0.0, (self.w - 1) as f32);
        let y = at[1].clamp(0.0, (self.h - 1) as f32);
        let (across, down) = (cubic(x - x.floor()), cubic(y - y.floor()));
        let near = |i: usize, j: usize| {
            self.load(
                x.floor() as i64 + i as i64 - 1,
                y.floor() as i64 + j as i64 - 1,
            )
        };
        let four = [near(1, 1), near(2, 1), near(1, 2), near(2, 2)];
        std::array::from_fn(|c| {
            let row = |j: usize| (0..4).map(|i| across[i] * near(i, j)[c]).sum::<f32>();
            let sum = (0..4).map(|j| down[j] * row(j)).sum::<f32>();
            let low = four.iter().fold(f32::MAX, |m, p| m.min(p[c]));
            let high = four.iter().fold(f32::MIN, |m, p| m.max(p[c]));
            sum.max(low).min(high)
        })
    }
}

fn passing([fwd, bwd]: [&Plane<'_>; 2], m: [f32; 2], at: [f32; 2], phase: f32) -> Passing {
    let (pa, pb) = (along(at, m, -phase), along(at, m, 1.0 - phase));
    let slack = OFF_REL * len(m) + OFF_ABS;
    let (on, back) = (fwd.motion(pa), bwd.motion(pb));
    let apart = [
        len([on[0] - m[0], on[1] - m[1]]),
        len([back[0] + m[0], back[1] + m[1]]),
    ];
    let there = [fwd.holds(pa), bwd.holds(pb)].map(f32::from);
    let off = apart.map(|d| (d / slack).min(OFF_MOST));
    Passing {
        m,
        off,
        there,
        bad: (0..2).map(|k| 1.0 + (off[k] - 1.0) * there[k]).sum(),
    }
}

fn motion_through(fields: [&Plane<'_>; 2], at: [f32; 2], phase: f32) -> Passing {
    let away = |m: [f32; 2]| [-m[0], -m[1]];
    let on = fields[0].motion(at);
    let back = away(fields[1].motion(at));
    [
        back,
        fields[0].motion(along(at, on, -phase)),
        away(fields[1].motion(along(at, back, 1.0 - phase))),
    ]
    .into_iter()
    .fold(passing(fields, on, at, phase), |best, m| {
        let next = passing(fields, m, at, phase);
        if next.bad < best.bad {
            next
        } else {
            best
        }
    })
}

/// Pixel motion, the CPU oracle `fx_timewarp.wgsl` is held to: the frame at
/// `phase` between `a` and `b` (`w` by `h`). Each pixel takes the motion that
/// passes through it at that moment, and each moment is left out where it does
/// not show it and its own motion there is trusted. `fwd` is the motion from
/// `a` to `b` and `bwd` back, `fw` by `fh` as measured, as x, y in measured
/// pixels and how far it is trusted.
#[must_use]
pub fn timewarp_synth(
    a: &[f32],
    b: &[f32],
    fwd: &[f32],
    bwd: &[f32],
    (w, h): (usize, usize),
    (fw, fh): (usize, usize),
    phase: f32,
) -> Vec<f32> {
    if w == 0 || h == 0 || fw == 0 || fh == 0 {
        return Vec::new();
    }
    let (pa, pb) = (Plane { px: a, w, h }, Plane { px: b, w, h });
    let [on, back] = [fwd, bwd].map(|px| Plane { px, w: fw, h: fh });
    let s = w as f32 / fw as f32;
    let lit = [a, b].map(|px| {
        px.as_chunks()
            .0
            .iter()
            .map(brightness)
            .collect::<Vec<f32>>()
    });
    let mut out = vec![0.0f32; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let here = [x as f32, y as f32];
            let at = here.map(|v| (v + 0.5) / s - 0.5);
            let best = motion_through([&on, &back], at, phase);
            let (from, onto) = (-phase, 1.0 - phase);
            let ends = [from, onto].map(|by| along(here, best.m, by * s));
            let (sa, sb) = (pa.sharp(ends[0]), pb.sharp(ends[1]));
            let seen = best
                .off
                .map(|off| 1.0 - smoothstep(0.5 * OFF_MOST, OFF_MOST, off));
            let trust = [(&on, from), (&back, onto)].map(|(field, by)| {
                let p = along(at, best.m, by);
                field.sample(p[0], p[1])[2]
            });
            let kept: [f32; 2] = std::array::from_fn(|k| {
                (1.0 - (1.0 - seen[k]) * trust[k]) * best.there[k] + SHARE_FLOOR
            });
            let (wa, wb) = ((1.0 - phase) * kept[0], phase * kept[1]);
            let (la, lb) = (pa.load(x as i64, y as i64), pb.load(x as i64, y as i64));
            let plain: [f32; 4] = std::array::from_fn(|c| la[c] * (1.0 - phase) + lb[c] * phase);
            let made: [f32; 4] = std::array::from_fn(|c| (wa * sa[c] + wb * sb[c]) / (wa + wb));
            let shown: [f32; 2] = std::array::from_fn(|k| seen[k] * best.there[k]);
            let both = shown[0].min(shown[1]) * at_odds([&sa, &sb], &made, &plain);
            let mut sure = (2.0 * (shown[0] + shown[1])).min(1.0);
            if both > 0.0 {
                sure *= 1.0 - both * motion_fails([&lit[0], &lit[1]], (w, h), [x, y], ends);
            }
            let i = (y * w + x) * 4;
            for c in 0..4 {
                out[i + c] = plain[c] * (1.0 - sure) + made[c] * sure;
            }
        }
    }
    out
}

pub struct TimewarpDef;

impl EffectDef for TimewarpDef {
    fn schema(&self) -> &'static EffectSchema {
        &<Timewarp as EffectMetadata>::SCHEMA
    }

    /// The frame of the input at or before the shown time, and the one after
    /// it when the picture sits between them or the motion blur needs the
    /// motion. Whole frames holds the earlier frame.
    fn own_moments(
        &self,
        e: &EffectInstance,
        lt: f64,
        markers: &MarkerContext,
    ) -> Option<OwnMoments> {
        let comp_fps = markers.fps;
        let start = markers.clip_of(e.id, lt).map_or(0.0, |clip| clip.from);
        let t = source_time(e, lt, comp_fps, start)?;
        let rate = match e.float_at("input_rate", lt) {
            Some(r) if r >= 1.0 => crate::time::FrameRate::typed(r),
            _ => comp_fps.max(1.0),
        };
        let v = t * rate;
        // A whole frame often lands a hair under itself after the sums above,
        // and must still be that frame.
        let first = (v + 1e-6).floor();
        let a = crate::time::on_grid(first / rate);
        let phase = (v - first).max(0.0) as f32;
        let whole = matches!(e.param("method"), Some(EffectValue::Choice(0)));
        let blur = matches!(e.param("motion_blur"), Some(EffectValue::Bool(true)));
        let between = !whole && phase > 1e-4;
        Some(OwnMoments {
            a,
            b: (between || blur).then(|| {
                let next = crate::time::on_grid((first + 1.0) / rate);
                (next, if whole { 0.0 } else { phase })
            }),
        })
    }

    fn shows_own_moments(&self) -> bool {
        true
    }

    fn resolve_derived(&self, cx: &ResolveCx<'_>, push: &mut dyn FnMut(ParamId, Value)) {
        let fps = cx.markers.fps.max(1.0);
        let phase = self
            .own_moments(cx.inst, cx.lt, cx.markers)
            .and_then(|m| m.b)
            .map_or(0.0, |(_, phase)| phase);
        let rate = match cx.inst.float_at("input_rate", cx.lt) {
            Some(r) if r >= 1.0 => crate::time::FrameRate::typed(r),
            _ => fps,
        };
        let clip = cx.markers.clip_of(cx.inst.id, cx.lt);
        let start = clip.map_or(0.0, |clip| clip.from);
        let advance = rate_of_change(cx.inst, cx.lt, fps, start) * rate / fps;
        push(Timewarp::DERIVED_PHASE, Value::Float(phase));
        push(Timewarp::DERIVED_ADVANCE, Value::Float(advance as f32));
    }

    fn presets(&self) -> &'static [EffectPreset] {
        &[
            EffectPreset {
                name: "Half speed",
                scope: None,
                values: &[("speed", PresetValue::Float(50.0))],
            },
            EffectPreset {
                name: "Quarter speed",
                scope: None,
                values: &[
                    ("speed", PresetValue::Float(25.0)),
                    ("quality", PresetValue::Choice(2)),
                ],
            },
            EffectPreset {
                name: "Slow motion with blur",
                scope: None,
                values: &[
                    ("speed", PresetValue::Float(30.0)),
                    ("motion_blur", PresetValue::Bool(true)),
                ],
            },
            EffectPreset {
                name: "Speed ramp",
                scope: None,
                values: &[(
                    "speed",
                    PresetValue::Keys(&[(0.0, 100.0), (0.5, 20.0), (1.5, 20.0), (2.0, 100.0)]),
                )],
            },
            EffectPreset {
                name: "Fast forward blur",
                scope: None,
                values: &[
                    ("speed", PresetValue::Float(400.0)),
                    ("method", PresetValue::Choice(0)),
                    ("motion_blur", PresetValue::Bool(true)),
                ],
            },
        ]
    }

    /// One picture alone has no other moment to show, so the CPU rung shows
    /// the frame as it is. The moments reach the GPU pass as layer pictures.
    fn apply_cpu(&self, _rgba: &mut [f32], _w: u32, _h: u32, _p: Params<'_>) {}
}

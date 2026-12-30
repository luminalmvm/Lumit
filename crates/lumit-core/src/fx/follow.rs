//! **Time effects that follow their layer's motion.** Echo, Motion blur,
//! Timewarp and Posterize time read their layer at other moments. Read from
//! the layer's own picture, those moments hold nothing its Position, Scale or
//! Rotation keys move, so a Text layer moved by keys left no trail, no blur,
//! no retimed or stepped motion until it was precomposed.
//!
//! The render draws such a layer into a comp-sized picture, placed by its own
//! transform and its parents', as the effects above the time effect leave it,
//! and builds that picture again at each moment the effect reads. The effect
//! and everything after it run on those pictures, in comp space. This module
//! says which layers do that, and at which moments, so the render, the
//! planner and the frame cache all ask the same thing.

use crate::comp_graph::time::settled_on_layer;
use crate::fx::temporal::FlowWant;
use crate::group::retime::{GroupClocks, Moment};
use crate::model::{Composition, Document, EffectInstance, EffectNamespace, Layer, LayerKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Follow {
    Neighbours,
    Moments,
    Hold,
}

const SHOWN_TO: f64 = 1e-4;
const ECHO: &str = "echo";
const MOTION_BLUR: &str = "motion_blur";
const TIMEWARP: &str = "timewarp";
const POSTERIZE: &str = "posterize_time";

fn live(e: &EffectInstance, name: &str) -> bool {
    e.enabled && e.effect.namespace == EffectNamespace::Builtin && e.effect.match_name == name
}

/// Where the time effect that follows `layer`'s motion sits in its stack, and
/// how it reads. A Posterize time anywhere holds the whole layer; otherwise
/// the first live Echo, Motion blur or Timewarp. `None` on a layer that draws
/// no picture of its own, on an adjustment layer (whose time effects read the
/// composite below, motion and all), and on a stack with none of them.
#[must_use]
pub fn split(doc: &Document, layer: &Layer) -> Option<(usize, Follow)> {
    if !layer.switches.fx
        || layer.is_adjustment()
        || matches!(
            layer.kind,
            LayerKind::Camera { .. } | LayerKind::Light { .. } | LayerKind::Null
        )
    {
        return None;
    }
    let found = stack_split(doc, &layer.effects)?;
    let Some(strip) = laid_from(doc, layer) else {
        return Some(found);
    };
    if found.1 == Follow::Hold || found.0 >= strip {
        return Some(found);
    }
    let after = layer.effects.get(strip + 1..)?;
    stack_split(doc, after).map(|(at, follow)| (at + strip + 1, follow))
}

fn laid_from(doc: &Document, layer: &Layer) -> Option<usize> {
    let strip = crate::fx::effects::film_strip::bed::carries(doc, layer)?;
    let own = layer.effects.iter().position(|e| e.id == strip);
    let held = || crate::grade::groups::holder(doc, &layer.effects, strip);
    own.or_else(|| held().map(|(at, ..)| at))
}

#[must_use]
pub fn stack_split(doc: &Document, effects: &[EffectInstance]) -> Option<(usize, Follow)> {
    if let Some(i) = effects.iter().position(|e| live(e, POSTERIZE)) {
        return Some((i, Follow::Hold));
    }
    effects.iter().enumerate().find_map(|(i, e)| {
        if live(e, ECHO) || live(e, MOTION_BLUR) || crate::comp_graph::time::follows(doc, e) {
            Some((i, Follow::Neighbours))
        } else if live(e, TIMEWARP) {
            Some((i, Follow::Moments))
        } else {
            None
        }
    })
}

/// The layer as it is drawn into the picture: the effects above the time
/// effect, or under a hold every effect but the Posterize time itself.
/// Its styles run after its effects, so outside unless the whole layer is
/// held.
#[must_use]
pub fn inner(layer: &Layer, at: usize, follow: Follow) -> Layer {
    let mut inner = layer.clone();
    if follow == Follow::Hold {
        inner.effects.remove(at);
    } else {
        inner.effects.truncate(at);
        inner.styles.clear();
    }
    if let LayerKind::Sequence { clips } = &mut inner.kind {
        for clip in clips {
            (clip.fx, clip.blend) = (false, None);
        }
    }
    inner
}

/// The time effect and every effect after it, with the layer's styles: what
/// runs on the picture. Nothing under a hold.
#[must_use]
pub fn tail(layer: &Layer, at: usize, follow: Follow) -> Layer {
    let mut tail = layer.clone();
    if follow == Follow::Hold {
        tail.effects.clear();
        tail.styles.clear();
    } else {
        tail.effects.drain(..at);
    }
    tail
}

/// The frames, from the frame itself, that a Neighbours `tail` reads at layer
/// time `lt`, each with the offset a motion field measured against it is filed
/// under. An Echo reads only as many as it shows.
fn neighbour_offsets(
    fx: &[EffectInstance],
    lt: f64,
    dt: f64,
    gone: impl Fn(i32) -> bool,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let flow = crate::fx::temporal::stack_flow_sides_wanted(fx, true, gone);
    let mut offsets: Vec<i32> = flow.iter().map(|&(_, side, _)| side).collect();
    if crate::fx::temporal::stack_is_temporal(fx, true) {
        let shown = fx.first().filter(|e| live(e, ECHO)).map_or(16, |e| {
            crate::fx::effects::echo::shown(&settled_on_layer(e, lt), lt)
        });
        offsets.extend(
            crate::fx::temporal::stack_temporal_window(fx, true, lt / dt, 1.0 / dt)
                .into_iter()
                .filter(|&o| o >= -shown),
        );
    }
    offsets.retain(|&o| o != 0);
    offsets.sort_unstable();
    offsets.dedup();
    offsets
        .into_iter()
        .map(|o| (o, crate::fx::temporal::flow_fields_on(&flow, o)))
        .collect()
}

fn whole_frames(spacing: f64, dt: f64) -> Option<i32> {
    let frames = (spacing / dt).round();
    let as_typed = (frames * dt - spacing).abs() < SHOWN_TO;
    (as_typed && frames != 0.0).then_some(frames as i32)
}

/// [`neighbour_offsets`] with the comp time each is built at, around comp
/// time `t`: a frame away, or for an Echo its Echo time once per echo, ahead
/// or back, so the echoes are as far apart as it says. The offset stays the
/// echo's place in the trail, which is what the kernel reads it by.
#[must_use]
#[allow(clippy::type_complexity)]
pub fn neighbour_times(
    fx: &[EffectInstance],
    t: f64,
    lt: f64,
    dt: f64,
) -> Vec<(i32, f64, Vec<(i32, FlowWant)>)> {
    times_around(fx, t, lt, dt, |_| false)
}

#[allow(clippy::type_complexity)]
fn times_around(
    fx: &[EffectInstance],
    t: f64,
    lt: f64,
    dt: f64,
    gone: impl Fn(i32) -> bool,
) -> Vec<(i32, f64, Vec<(i32, FlowWant)>)> {
    let spacing = fx
        .first()
        .filter(|e| live(e, ECHO))
        .and_then(|e| crate::fx::effects::echo::echo_time(&settled_on_layer(e, lt), lt));
    let frames = spacing.and_then(|s| whole_frames(s, dt));
    neighbour_offsets(fx, lt, dt, |o| spacing.is_none() && gone(o))
        .into_iter()
        .map(|(o, measure)| {
            let spacing = spacing.filter(|_| measure.is_empty() && o < 0);
            let tau = match (spacing, frames) {
                (Some(_), Some(n)) => crate::time::frames_on(t, n.saturating_mul(-o), dt),
                (Some(s), None) => t + f64::from(-o) * s,
                (None, _) => crate::time::frames_on(t, o, dt),
            };
            (o, tau, measure)
        })
        .collect()
}

#[must_use]
#[allow(clippy::type_complexity)]
pub fn neighbour_moments(
    doc: &Document,
    clocks: &GroupClocks<'_>,
    tail: &Layer,
    (t, frame): (f64, f64),
    lt: f64,
    dt: f64,
) -> Vec<(i32, Moment, Vec<(i32, FlowWant)>)> {
    let on = clocks.on(tail.id, frame);
    let own = clocks.comp_time(tail.id, t);
    let crosses = |o| {
        let time = crate::time::frames_on(own, o, dt);
        let then = Moment { time, on };
        !clocks.in_span_at(tail, &then)
            || shot_changes(doc, tail, lt, clocks.local_time_at(tail, &then))
    };
    let _on = crate::expression::OnLayer::of(tail, lt);
    times_around(&tail.effects, own, lt, dt, crosses)
        .into_iter()
        .map(|(o, time, measure)| (o, Moment { time, on }, measure))
        .collect()
}

fn shot_changes(doc: &Document, layer: &Layer, a: f64, b: f64) -> bool {
    match &layer.kind {
        LayerKind::Precomp { comp } => doc.comp(*comp).is_some_and(|nested| {
            let at = |lt| crate::model::nested_source_time(layer, nested, lt);
            crate::fx::temporal::cut_between(&nested.layers, at(a), at(b))
        }),
        LayerKind::Sequence { clips } => crate::multicam::shot_changes(doc, clips, a, b),
        _ => false,
    }
}

#[must_use]
pub fn measured_times(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
) -> Vec<Moment> {
    let Some((at, how @ Follow::Neighbours)) = split(doc, layer) else {
        return Vec::new();
    };
    let dt = comp.frame_seconds();
    let lt = clocks.local_time(layer, t);
    neighbour_moments(doc, clocks, &tail(layer, at, how), (t, t), lt, dt)
        .into_iter()
        .filter(|(_, _, m)| m.iter().any(|(_, want)| *want == FlowWant::Full))
        .map(|(_, at, _)| at)
        .collect()
}

/// The moments the picture of `layer` is built at around comp time `t`,
/// other than `t` itself: its neighbours, its moments, or the time it is held
/// at. Empty for a layer that follows nothing. `frame` is the frame's time.
#[must_use]
pub fn times(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
    frame: f64,
) -> Vec<Moment> {
    let Some((at, follow)) = split(doc, layer) else {
        return Vec::new();
    };
    let dt = comp.frame_seconds();
    let lt = clocks.local_time(layer, t);
    let _on = crate::expression::OnLayer::of(layer, lt);
    let start = layer.start_offset.0.to_f64();
    let on_clock = |lt: f64| Moment {
        time: lt + start,
        on: clocks.on(layer.id, frame),
    };
    match follow {
        Follow::Neighbours => {
            let tail = tail(layer, at, follow);
            neighbour_moments(doc, clocks, &tail, (t, frame), lt, dt)
                .into_iter()
                .map(|(_, tau, _)| tau)
                .collect()
        }
        Follow::Moments => {
            let markers = crate::fx::markers::MarkerContext::for_layer(comp, layer);
            crate::fx::moments::stack_own_moments(
                layer.id,
                &tail(layer, at, follow).effects,
                true,
                lt,
                &markers,
            )
            .map_or_else(Vec::new, |(_, m)| {
                m.times().into_iter().map(on_clock).collect()
            })
        }
        Follow::Hold => vec![on_clock(crate::fx::temporal::effect_time_on(layer, lt))],
    }
}

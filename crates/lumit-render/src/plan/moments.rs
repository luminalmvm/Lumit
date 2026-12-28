use lumit_core::fx::temporal::{flow_fields_on, FlowWant};
use lumit_core::model::Layer;
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use lumit_core::fx::follow::{self, Follow};
use lumit_core::fx::temporal::shutter::Open;
use lumit_core::group::retime::{GroupClocks, Moment};

use super::PlanContext;

pub(super) fn has(times: &[f64], tau: f64) -> bool {
    times.iter().any(|at| at.to_bits() == tau.to_bits())
}

pub(super) fn mixes(times: &[f64], at: &Moment) -> bool {
    at.on.is_none() && has(times, at.time)
}

pub(super) fn of_nested(
    ctx: &PlanContext<'_>,
    (comp, layer, nested): (&Composition, &Layer, &Composition),
    clocks: &GroupClocks<'_>,
    (t, lt, st): (f64, f64, f64),
    (rebuilt, shutter): (&[Moment], &[Open]),
    collapsed: bool,
) -> (Vec<f64>, Vec<f64>) {
    let dt = comp.frame_seconds();
    let nested_at_moment = |at: &Moment| {
        let lt = clocks.local_time_at(layer, at);
        lumit_core::model::nested_source_time(layer, nested, lt)
    };
    let nested_at = |lt: f64| lumit_core::model::nested_source_time(layer, nested, lt);
    let own = lumit_core::fx::temporal::precomp_shutter(comp, layer, nested, clocks, t);
    let own = own.into_iter().flat_map(|(_, times)| times);
    let open = |held| move |open: &&Open| open.held == held;
    let (stepped, open) = (
        shutter.iter().filter(open(true)),
        shutter.iter().filter(open(false)),
    );
    let open = open.map(|open| open.local);
    let passed = ctx.between.iter().map(|&at| clocks.local_time(layer, at));
    let between: Vec<f64> = own
        .map(|(_, at)| at)
        .chain(open.chain(passed).map(nested_at))
        .collect();
    let mut out: Vec<f64> = rebuilt.iter().map(nested_at_moment).collect();
    out.extend(&between);
    out.extend(stepped.map(|open| nested_at(open.local)));
    if !collapsed && !layer.is_adjustment() {
        let stepped = |o| {
            let lt = clocks.local_step(layer, t, o, dt);
            lumit_core::model::nested_source_time(layer, nested, lt)
        };
        let crosses = |o| lumit_core::fx::temporal::cut_between(&nested.layers, st, stepped(o));
        let offsets = super::rebuild_offsets(layer, lt, dt, crosses);
        out.extend(offsets.into_iter().map(|(o, _)| stepped(o)));
    }
    (out, between)
}

fn held_as(doc: &Document, layer: &Layer) -> Option<Layer> {
    let (at, how) = follow::split(doc, layer).filter(|(_, how)| *how == Follow::Hold)?;
    Some(follow::inner(layer, at, how))
}

fn held_at(
    (doc, comp): (&Document, &Composition),
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
) -> Option<f64> {
    if clocks.on(layer.id, t).is_some() {
        return None;
    }
    let times = follow::times(doc, comp, clocks, layer, t, t);
    times.first().map(|held| held.time)
}

pub(super) fn under_hold(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
) -> Vec<Moment> {
    let Some((held, at)) = held_as(doc, layer).zip(held_at((doc, comp), clocks, layer, t)) else {
        return Vec::new();
    };
    let own =
        lumit_core::fx::moments::own_moments_at(doc, comp, clocks, &held, &Moment::plain(at), t);
    let mut out = follow::times(doc, comp, clocks, &held, at, at);
    out.extend(own);
    out
}

pub(super) fn under_adjustments(
    into: &mut Vec<Moment>,
    (doc, comp, clocks): (&Document, &Composition, &GroupClocks<'_>),
    layer: &Layer,
    (held, shutter): (Option<f64>, &[Open]),
    t: f64,
) {
    let (fx, on) = (&layer.effects, layer.switches.fx);
    let own = lumit_core::fx::temporal::stack_accumulation_mb(fx, on, 0.0).is_some();
    let opens = shutter.iter().filter(|_| !own).map(|open| open.time);
    for at in held.into_iter().chain(opens) {
        let at = Moment::plain(at);
        let asked = lumit_core::fx::moments::own_moments_at(doc, comp, clocks, layer, &at, t);
        let strip = lumit_core::fx::effects::film_strip::on(layer);
        for moment in asked.into_iter().chain(strip.then_some(at)) {
            if !into.contains(&moment) {
                into.push(moment);
            }
        }
    }
}

fn stepped_then(
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    (stepped, rebuilt): (&[f64], &[&[Moment]]),
) -> Vec<Vec<Moment>> {
    use lumit_core::fx::temporal::posterize_sample_times;
    let mut out: Vec<Vec<Moment>> = vec![Vec::new(); comp.layers.len()];
    let steps = |e: &lumit_core::model::EffectInstance| {
        e.enabled && e.effect.match_name == "posterize_time"
    };
    if !comp.layers.iter().any(|l| l.effects.iter().any(steps)) {
        return out;
    }
    let mut seen: Vec<f64> = Vec::new();
    for at in rebuilt.iter().flat_map(|at| at.iter()) {
        if at.on.is_some() || has(&seen, at.time) {
            continue;
        }
        seen.push(at.time);
        let sampled = posterize_sample_times(comp, clocks, at.time);
        let shown = sampled.into_iter().zip(stepped);
        for ((out, (held, shown)), rebuilt) in out.iter_mut().zip(shown).zip(rebuilt) {
            let held = Moment::plain(held.time);
            if held.time != at.time
                && held.time != *shown
                && rebuilt.contains(at)
                && !out.contains(&held)
            {
                out.push(held);
            }
        }
    }
    out
}

pub(super) fn read_across(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
    (stepped, opened, rebuilt): (&[f64], &[Vec<Open>], &[&[Moment]]),
) -> Vec<Vec<Moment>> {
    use lumit_core::model::EffectValue;
    let mut out = stepped_then(comp, clocks, (stepped, rebuilt));
    let mut read = vec![false; comp.layers.len()];
    let timed = |idx: usize| {
        let open = opened[idx].iter().map(|open| Moment::plain(open.time));
        std::iter::once(Moment::plain(stepped[idx]))
            .chain(open)
            .chain(rebuilt[idx].iter().copied())
    };
    let first = comp.layers.iter().position(Layer::is_adjustment);
    for (idx, l) in comp.layers.iter().enumerate().rev() {
        if first.is_none_or(|first| first >= idx)
            || !(read[idx] || lumit_core::occlusion::shown(comp, l))
        {
            continue;
        }
        let lt = clocks.local_time(l, stepped[idx]);
        let worn = lumit_core::sequence::transition::read_at(doc, l, lt);
        let l = worn.as_ref().unwrap_or(l);
        let rows = lumit_core::model_material::and_effects(l).filter(|e| e.enabled);
        let rows = rows.flat_map(|e| &e.params).filter_map(|p| match p.value {
            EffectValue::Layer(id) => id,
            _ => None,
        });
        let sources = lumit_eval::matte::sources(comp, l).map(|(_, src)| src.id);
        let sources: Vec<Uuid> = sources.chain(rows).collect();
        for at in 0..idx {
            let crossed = comp.layers[at..idx].iter().any(Layer::is_adjustment);
            if !crossed || !sources.contains(&comp.layers[at].id) {
                continue;
            }
            read[at] = true;
            let asked: Vec<Moment> = timed(idx).chain(out[idx].iter().copied()).collect();
            for moment in asked {
                if moment != Moment::plain(t)
                    && !timed(at).any(|own| own == moment)
                    && !out[at].contains(&moment)
                {
                    out[at].push(moment);
                }
            }
        }
    }
    for (layer, asked) in comp.layers.iter().zip(&mut out) {
        for at in 0..asked.len() {
            let own =
                lumit_core::fx::moments::own_moments_at(doc, comp, clocks, layer, &asked[at], t);
            asked.extend(own);
        }
    }
    out
}

pub(super) fn of_held_nested(
    ctx: &PlanContext<'_>,
    (comp, layer, nested): (&Composition, &Layer, &Composition),
    clocks: &GroupClocks<'_>,
    (t, lt, st): (f64, f64, f64),
    others: (&[Moment], &[Open]),
) -> (Vec<f64>, Vec<f64>) {
    let Some((mut held, at)) =
        held_as(ctx.doc, layer).zip(held_at((ctx.doc, comp), clocks, layer, t))
    else {
        return Default::default();
    };
    held.effects
        .retain(|e| e.effect.match_name != "accumulation_mb");
    let ctx = &PlanContext {
        between: &[],
        ..*ctx
    };
    let within = (comp, &held, nested);
    of_nested(ctx, within, clocks, (at, lt, st), others, false)
}

pub(super) fn shown_by(
    layer: &lumit_core::model::Layer,
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Vec<(Uuid, Moment)> {
    let lt = clocks.local_time(layer, t);
    let layer = &*lumit_core::grade::groups::seen_at(doc, layer, lt);
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let effects = layer.effects.iter().filter(|e| e.enabled);
    let held = lumit_core::model_material::held_moments(layer, comp, lt);
    effects
        .flat_map(|e| clone_moments_of(e, doc, comp, clocks, t, lt))
        .chain(held.into_iter().map(|(id, at)| (id, Moment::plain(at))))
        .chain(read_by_strips(layer, doc, comp, clocks, t))
        .collect()
}

fn read_by_strips(
    layer: &Layer,
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Vec<(Uuid, Moment)> {
    use lumit_core::fx::effects::film_strip::live;
    use lumit_core::model::EffectValue;
    let last = layer.effects.iter().rposition(live).unwrap_or(0);
    let above = layer.effects.iter().take(last).filter(|e| e.enabled);
    let rows = above.flat_map(|e| &e.params).filter_map(|p| match p.value {
        EffectValue::Layer(id) => id.filter(|id| *id != layer.id),
        _ => None,
    });
    let read: Vec<Uuid> = rows.collect();
    if read.is_empty() || !layer.switches.fx {
        return Vec::new();
    }
    let now = Moment::plain(t);
    lumit_core::fx::moments::own_moments_at(doc, comp, clocks, layer, &now, t)
        .into_iter()
        .filter(|at| *at != now)
        .flat_map(|at| read.iter().map(move |id| (*id, at)))
        .collect()
}

fn clone_moments_of(
    e: &lumit_core::model::EffectInstance,
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
    lt: f64,
) -> Vec<(Uuid, Moment)> {
    let (now, times) = (Moment::plain(t), (t, t));
    use lumit_core::fx::effects::clone_to_points::CloneToPoints;
    if e.effect.match_name == "time_loop" {
        use lumit_core::fx::effects::time_loop::TimeLoop;
        return TimeLoop::planned(e, comp, clocks, times, lt)
            .into_iter()
            .filter(|(_, at)| *at != now)
            .collect();
    }
    if e.effect.match_name == "particulate" {
        use lumit_core::fx::effects::particulate::sprite_time;
        return sprite_time::planned(e, comp, clocks, times, lt).map_or_else(Vec::new, |plan| {
            plan.others().map(|at| (plan.layer, at)).collect()
        });
    }
    if e.effect.match_name != "clone_to_points" {
        return Vec::new();
    }
    CloneToPoints::planned(e, doc, comp, clocks, times, lt, None)
        .into_iter()
        .flatten()
        .filter(|p| p.at != now)
        .map(|p| (p.layer, p.at))
        .collect()
}

pub(crate) fn push_moments(
    shutter: &mut Vec<crate::decode::ShutterSample>,
    moments: impl IntoIterator<Item = (f64, f64, bool)>,
    (fps, sample_fps): (f64, Option<f64>),
    src_frames: usize,
) {
    for (offset, source_at, mixed) in moments {
        if offset == 0.0
            || shutter
                .iter()
                .any(|s| s.offset.to_bits() == offset.to_bits())
        {
            continue;
        }
        let (source_frame, blend) =
            lumit_core::pixels::frame_pick(source_at, fps, src_frames, mixed, sample_fps);
        shutter.push(crate::decode::ShutterSample {
            offset,
            source_frame,
            blend,
        });
    }
}

/// The neighbour frames a Precomp or adjustment layer's stack reads at layer
/// time `lt`, each with whether a flow consumer wants motion measured against
/// it. These layers have no decoded frames, so their picture is built again at
/// each offset. The planner and the builder both ask here, so the footage one
/// fetches is the footage the other draws. Empty for a stack that reads only
/// its own frame.
///
/// The second half of each entry is the key each field measured against that
/// picture is filed under and how it is wanted, empty when nothing measures
/// it. On the frame before a cut (`crosses`, asked per offset) Motion blur is
/// measured a frame back and filed as its own `1` turned round, so the next
/// shot is never read as motion.
pub(crate) fn rebuild_offsets(
    layer: &lumit_core::model::Layer,
    lt: f64,
    comp_dt: f64,
    crosses: impl Fn(i32) -> bool,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    stack_offsets(&layer.effects, layer.switches.fx, lt, comp_dt, crosses)
}

pub(crate) fn stack_offsets(
    effects: &[lumit_core::model::EffectInstance],
    fx_on: bool,
    lt: f64,
    comp_dt: f64,
    crosses: impl Fn(i32) -> bool,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let flow = lumit_core::fx::temporal::stack_flow_sides_wanted(effects, fx_on, crosses);
    let mut offsets: Vec<i32> = flow.iter().map(|&(_, side, _)| side).collect();
    if lumit_core::fx::temporal::stack_is_temporal(effects, fx_on) {
        // Asked at the layer's frame, as a footage layer's window is.
        offsets.extend(lumit_core::fx::temporal::stack_temporal_window(
            effects,
            fx_on,
            lt / comp_dt,
            1.0 / comp_dt,
        ));
    }
    offsets.retain(|&o| o != 0);
    offsets.sort_unstable();
    offsets.dedup();
    offsets
        .into_iter()
        .map(|o| (o, flow_fields_on(&flow, o)))
        .collect()
}

/// How far comp time `tau` is from the frame time `t`, in comp frames: the
/// key a clip's picture at another moment is filed under and found by
/// ([`CompLayerPixels::shutter`](crate::decode::CompLayerPixels::shutter)).
pub(crate) fn moment_offset(tau: f64, t: f64, comp_dt: f64) -> f64 {
    (tau - t) / comp_dt
}

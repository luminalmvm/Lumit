use lumit_core::model::{Composition, Document, Layer};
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
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let nested_at_moment = |at: &Moment| {
        let lt = clocks.local_time_at(layer, at);
        lumit_core::model::nested_source_time(layer, nested, lt)
    };
    let nested_at = |lt: f64| lumit_core::model::nested_source_time(layer, nested, lt);
    let own = lumit_core::fx::temporal::precomp_shutter(comp, layer, nested, clocks, t);
    let own = own.into_iter().flat_map(|(_, times)| times);
    let open = shutter.iter().map(|open| open.local);
    let passed = ctx.between.iter().map(|&at| clocks.local_time(layer, at));
    let between: Vec<f64> = own
        .map(|(_, at)| at)
        .chain(open.chain(passed).map(nested_at))
        .collect();
    let mut out: Vec<f64> = rebuilt.iter().map(nested_at_moment).collect();
    out.extend(&between);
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

fn held_as(layer: &Layer) -> Option<Layer> {
    let (at, how) = follow::split(layer).filter(|(_, how)| *how == Follow::Hold)?;
    Some(follow::inner(layer, at, how))
}

fn held_at(comp: &Composition, clocks: &GroupClocks<'_>, layer: &Layer, t: f64) -> Option<f64> {
    if clocks.on(layer.id, t).is_some() {
        return None;
    }
    let times = follow::times(comp, clocks, layer, t, t);
    times.first().map(|held| held.time)
}

pub(super) fn under_hold(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    t: f64,
) -> Vec<Moment> {
    let Some((held, at)) = held_as(layer).zip(held_at(comp, clocks, layer, t)) else {
        return Vec::new();
    };
    let own =
        lumit_core::fx::moments::own_moments_at(doc, comp, clocks, &held, &Moment::plain(at), t);
    let mut out = follow::times(comp, clocks, &held, at, at);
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
        for moment in asked {
            if !into.contains(&moment) {
                into.push(moment);
            }
        }
    }
}

pub(super) fn of_held_nested(
    ctx: &PlanContext<'_>,
    (comp, layer, nested): (&Composition, &Layer, &Composition),
    clocks: &GroupClocks<'_>,
    (t, lt, st): (f64, f64, f64),
    others: (&[Moment], &[Open]),
) -> (Vec<f64>, Vec<f64>) {
    let Some((mut held, at)) = held_as(layer).zip(held_at(comp, clocks, layer, t)) else {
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

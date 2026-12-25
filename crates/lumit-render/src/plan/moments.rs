use lumit_core::fx::temporal::{flow_fields_on, FlowWant};
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use lumit_core::group::retime::{GroupClocks, Moment};

pub(super) fn shown_by(
    layer: &lumit_core::model::Layer,
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Vec<(Uuid, Moment)> {
    let lt = clocks.local_time(layer, t);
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
    moments: impl IntoIterator<Item = (f64, f64)>,
    fps: f64,
    src_frames: usize,
) {
    for (offset, source_at) in moments {
        if offset == 0.0
            || shutter
                .iter()
                .any(|s| s.offset.to_bits() == offset.to_bits())
        {
            continue;
        }
        let (source_frame, _) =
            lumit_core::pixels::frame_pick(source_at, fps, src_frames, false, None);
        shutter.push(crate::decode::ShutterSample {
            offset,
            source_frame,
            blend: None,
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

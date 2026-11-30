use lumit_core::fx::temporal::FlowWant;
use lumit_core::model::{Composition, Layer};
use lumit_core::sequence::{Clip, ClipSource};
use uuid::Uuid;

use super::{collect_comp_jobs, rebuild_offsets, PlanContext};
use crate::decode::CompJob;

pub(crate) fn neighbours(
    layer: &Layer,
    clip: &Clip,
    nested: &Composition,
    t: f64,
    comp_dt: f64,
) -> Vec<(i32, Vec<(i32, FlowWant)>)> {
    let at =
        |o: i32| lumit_core::time::layer_time(t + f64::from(o) * comp_dt, layer.start_offset.0);
    let st = clip.nested_time(nested, at(0));
    let crosses = |o| {
        let nt = clip.nested_time(nested, at(o));
        !clip.contains(at(o)) || lumit_core::fx::temporal::cut_between(&nested.layers, st, nt)
    };
    let mut offsets = rebuild_offsets(layer, at(0), comp_dt, crosses);
    offsets.retain(|(o, _)| clip.contains(at(*o)));
    offsets
}

#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    layer: &Layer,
    clip: &Clip,
    (t, sample_t, comp_dt): (f64, f64, f64),
    moments: &[f64],
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
) {
    let ClipSource::Comp(nested_id) = clip.source else {
        return;
    };
    let lt_of = |tau: f64| lumit_core::time::layer_time(tau, layer.start_offset.0);
    let lt = lt_of(sample_t);
    // A clip that is a copy of a graphics template is planned
    // in the document its values make, so a picture it puts in
    // the template is the one fetched.
    let placed = ctx.shared.and_then(|shared| {
        lumit_core::template::placed::for_clip(shared, comp, layer, clip, lt, sample_t)
    });
    let within = placed.as_ref().map(|placed| PlanContext {
        doc: placed,
        shared: Some(placed),
        ..*ctx
    });
    let (ctx, doc) = match (&within, &placed) {
        (Some(within), Some(placed)) => (within, &**placed),
        _ => (ctx, ctx.doc),
    };
    // A multicam clip decodes its angle and no other.
    let Some(nested) =
        lumit_core::multicam::nested_for(doc, clip).filter(|_| !visited.contains(&nested_id))
    else {
        return;
    };
    let nested = nested.as_ref();
    let st = clip.nested_time(nested, lt);
    let live = sample_t == t && clip.contains(lt);
    let own = live.then(|| neighbours(layer, clip, nested, t, comp_dt));
    let own = own
        .into_iter()
        .flatten()
        .map(|(o, _)| t + f64::from(o) * comp_dt);
    let nested_moments: Vec<f64> = moments
        .iter()
        .copied()
        .chain(own)
        .map(lt_of)
        .filter(|&at| clip.contains(at))
        .map(|at| clip.nested_time(nested, at))
        .collect();
    if sample_t == t
        && nested_moments.is_empty()
        && ctx
            .held
            .zip(placed.as_ref().or(ctx.shared))
            .is_some_and(|(held, read)| held(read, nested, st, None, ctx.chain))
    {
        return;
    }
    visited.push(nested_id);
    collect_comp_jobs(ctx, nested, st, &nested_moments, jobs, visited, false);
    visited.pop();
}

use lumit_core::model::{Composition, Layer};
use lumit_core::sequence::{Clip, ClipSource};
use uuid::Uuid;

use super::{collect_comp_jobs, PlanContext};
use crate::decode::CompJob;

#[allow(clippy::too_many_arguments)]
pub(super) fn plan(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    layer: &Layer,
    clip: &Clip,
    (t, sample_t, _): (f64, f64, f64),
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
    let nested_times = |taus: &[f64]| -> Vec<f64> {
        let times = taus.iter().copied().map(lt_of);
        times
            .filter(|&at| clip.contains(at))
            .map(|at| clip.nested_time(nested, at))
            .collect()
    };
    let nested_moments = nested_times(moments);
    let between = nested_times(ctx.between);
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
    let ctx = &PlanContext {
        between: &between,
        ..*ctx
    };
    collect_comp_jobs(ctx, nested, st, &nested_moments, jobs, visited, false);
    visited.pop();
}

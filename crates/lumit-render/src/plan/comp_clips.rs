use lumit_core::fx::temporal::shutter::Open;
use lumit_core::group::retime::Moment;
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
    ((t, sample_t, lt), shutter): ((f64, f64, f64), &[Open]),
    (moments, ahead): (&[f64], &[f64]),
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
) {
    let ClipSource::Comp(nested_id) = clip.source else {
        return;
    };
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
    let Some(nested) = lumit_core::multicam::nested_for(doc, clip)
        .filter(|_| !lumit_core::nesting::stops(visited, &nested_id))
    else {
        return;
    };
    let nested = nested.as_ref();
    let st = clip.nested_time(nested, lt);
    let nested_times = |times: &mut dyn Iterator<Item = f64>| -> Vec<f64> {
        times
            .filter(|&at| clip.contains(at))
            .map(|at| clip.nested_time(nested, at))
            .collect()
    };
    let clocks = lumit_core::group::retime::GroupClocks::new(comp);
    let passed = ctx.between.iter().map(|&at| clocks.local_time(layer, at));
    let open = shutter.iter().filter(|open| !open.held);
    let mut mixed = open.map(|open| open.local).chain(passed);
    let between = nested_times(&mut mixed);
    let ahead = nested_times(&mut ahead.iter().copied());
    let ahead: Vec<Moment> = ahead.into_iter().map(Moment::plain).collect();
    let mut nested_moments = nested_times(&mut moments.iter().copied());
    nested_moments.extend(&between);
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
    let frame_st = |filed| clip.nested_time(nested, clocks.local_time(layer, filed));
    let ctx = &PlanContext {
        between: &between,
        ahead: &ahead,
        filed: ctx.filed.map(frame_st),
        inputs: None,
        ..*ctx
    };
    collect_comp_jobs(ctx, nested, st, &nested_moments, jobs, visited, false);
    visited.pop();
}

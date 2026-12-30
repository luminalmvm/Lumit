use lumit_core::fx::cells;
use lumit_core::fx::effects::film_strip::DEEPEST;
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, Layer};
use uuid::Uuid;

use super::{collect, PlanContext};
use crate::decode::CompJob;

pub(crate) fn named(id: Uuid, name: u128) -> Uuid {
    Uuid::from_u128(id.as_u128() ^ name)
}

pub(super) fn plan(
    ctx: &PlanContext<'_>,
    (comp, clocks): (&Composition, &GroupClocks<'_>),
    layer: &Layer,
    drawn: impl Iterator<Item = Moment>,
    jobs: &mut Vec<CompJob>,
    visited: &mut Vec<Uuid>,
) {
    let doc = ctx.doc;
    if !cells::wears(doc, layer) {
        return;
    }
    let within = |film: bool| PlanContext {
        shaders: None,
        held: None,
        seen_through: None,
        magnified: 1.0,
        chain: &[],
        between: &[],
        ahead: &[],
        filed: None,
        inputs: None,
        strips: ctx.strips + u8::from(film),
        ..*ctx
    };
    let mut planned = Vec::new();
    for at in drawn {
        let (own, t) = cells::on_own_clock(comp, clocks, layer.id, &at);
        for (effect, t) in cells::drawn(doc, &own, layer, t) {
            for cell in cells::of(doc, &own, layer, effect, t) {
                if planned.contains(&cell) || cell.film && ctx.strips >= DEEPEST {
                    continue;
                }
                let mut seen = cell.seen(doc, &own);
                if !cell.adjusts {
                    seen = cell.alone(seen);
                }
                let from = jobs.len();
                collect::walk(
                    &within(cell.film),
                    &seen,
                    cell.at,
                    &[],
                    jobs,
                    visited,
                    false,
                );
                for job in &mut jobs[from..] {
                    job.layer = named(job.layer, cell.name());
                    job.needs_host = true;
                }
                planned.push(cell);
            }
        }
    }
}

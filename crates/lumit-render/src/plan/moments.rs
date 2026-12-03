use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use super::moment_offset;

pub(super) fn clone_moments_of(
    e: &lumit_core::model::EffectInstance,
    doc: &Document,
    comp: &Composition,
    t: f64,
    lt: f64,
) -> Vec<(Uuid, f64)> {
    use lumit_core::fx::effects::clone_to_points::CloneToPoints;
    if e.effect.match_name == "time_loop" {
        return lumit_core::fx::effects::time_loop::TimeLoop::planned(e, comp, t, lt)
            .into_iter()
            .filter(|(_, at)| at.to_bits() != t.to_bits())
            .collect();
    }
    if e.effect.match_name == "particulate" {
        return lumit_core::fx::effects::particulate::sprite_time::planned(e, comp, t, lt)
            .map_or_else(Vec::new, |plan| {
                plan.times
                    .into_iter()
                    .filter(|at| at.to_bits() != t.to_bits())
                    .map(|at| (plan.layer, at))
                    .collect()
            });
    }
    if e.effect.match_name != "clone_to_points" {
        return Vec::new();
    }
    CloneToPoints::planned(e, doc, comp, t, lt, None)
        .into_iter()
        .flatten()
        .filter(|p| p.time.to_bits() != t.to_bits())
        .map(|p| (p.layer, p.time))
        .collect()
}

pub(crate) fn push_moments(
    shutter: &mut Vec<crate::decode::ShutterSample>,
    moments: &[f64],
    t: f64,
    comp_dt: f64,
    fps: f64,
    src_frames: usize,
    source_at: impl Fn(f64) -> f64,
) {
    for &tau in moments {
        let offset = moment_offset(tau, t, comp_dt);
        if offset == 0.0
            || shutter
                .iter()
                .any(|s| s.offset.to_bits() == offset.to_bits())
        {
            continue;
        }
        let (source_frame, _) =
            lumit_core::pixels::frame_pick(source_at(tau), fps, src_frames, false, None);
        shutter.push(crate::decode::ShutterSample {
            offset,
            source_frame,
            blend: None,
        });
    }
}

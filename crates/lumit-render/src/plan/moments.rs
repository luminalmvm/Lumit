use lumit_core::model::{Composition, Document, Layer};
use uuid::Uuid;

use super::{moment_offset, PlanContext};

pub(super) fn has(times: &[f64], tau: f64) -> bool {
    times.iter().any(|at| at.to_bits() == tau.to_bits())
}

pub(super) fn of_nested(
    ctx: &PlanContext<'_>,
    (comp, layer, nested): (&Composition, &Layer, &Composition),
    (t, lt, st): (f64, f64, f64),
    (rebuilt, shutter): (&[f64], &[f64]),
    collapsed: bool,
) -> (Vec<f64>, Vec<f64>) {
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let nested_at = |tau: f64| {
        let lt = lumit_core::time::layer_time(tau, layer.start_offset.0);
        lumit_core::model::nested_source_time(layer, nested, lt)
    };
    let own = lumit_core::fx::temporal::precomp_shutter(comp, layer, nested, t);
    let own = own.into_iter().flat_map(|(_, times)| times);
    let between: Vec<f64> = own
        .map(|(_, at)| at)
        .chain(ctx.between.iter().map(|&tau| nested_at(tau)))
        .collect();
    let mut out: Vec<f64> = rebuilt.iter().map(|&tau| nested_at(tau)).collect();
    out.extend(shutter.iter().map(|off| nested_at(t + off * dt)));
    out.extend(&between);
    if !collapsed && !layer.is_adjustment() {
        let crosses = |o| {
            let at = nested_at(t + f64::from(o) * dt);
            lumit_core::fx::temporal::cut_between(&nested.layers, st, at)
        };
        let offsets = super::rebuild_offsets(layer, lt, dt, crosses);
        out.extend(
            offsets
                .into_iter()
                .map(|(o, _)| nested_at(t + f64::from(o) * dt)),
        );
    }
    (out, between)
}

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
    (moments, between): (&[f64], &[f64]),
    t: f64,
    comp_dt: f64,
    (fps, sample_fps): (f64, Option<f64>),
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
        let (source_frame, blend) = lumit_core::pixels::frame_pick(
            source_at(tau),
            fps,
            src_frames,
            has(between, tau),
            sample_fps,
        );
        shutter.push(crate::decode::ShutterSample {
            offset,
            source_frame,
            blend,
        });
    }
}

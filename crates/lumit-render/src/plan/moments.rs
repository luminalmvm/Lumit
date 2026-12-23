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
    let layer = &*lumit_core::grade::groups::seen_at(doc, layer, lt);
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

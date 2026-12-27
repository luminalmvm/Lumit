use super::{holds_doc, lock};
use lumit_core::model::Document;
use std::sync::Arc;
use uuid::Uuid;

/// The loaded mix summarised over `[start_s, end_s)` - `min`, `max`, `rms`
/// per bucket, the shape the waveform lanes draw - and how long the mix runs,
/// or `None` when the engine does not hold `comp`'s mix as `doc` has it
/// (nothing loaded, another comp's, or an edit still on its way in). With
/// `bus`, what is routed into that Bus layer, through each source's fader and
/// send level, before its own rack and fader; `None` as well when the bus is
/// not in the mix.
/// The plan's `Arc` is cloned under the lock and walked outside it, so a wide
/// window never holds the audio bookkeeping up.
pub(crate) fn mix_peaks(
    comp: Uuid,
    doc: &Arc<Document>,
    bus: Option<Uuid>,
    start_s: f64,
    end_s: f64,
    buckets: usize,
) -> Option<(Vec<f32>, f64)> {
    let loaded = {
        let st = lock();
        // Not `worker_busy`: a prepare marks the worker busy the moment it is
        // kicked, and the row asks for one on every poll, so refusing while
        // one runs is refusing always.
        if !holds_doc(&st, comp, doc) {
            return None;
        }
        st.loaded_plan.clone()?
    };
    let node = match bus {
        Some(bus) => Some(
            loaded
                .info
                .node_of(bus)
                .filter(|&n| loaded.info.nodes.get(usize::from(n)).is_some_and(|n| n.bus))?,
        ),
        None => None,
    };
    let duration = loaded.plan.total_frames as f64 / f64::from(loaded.rate);
    let peaks = lumit_render::mix::peaks::node_peaks(
        &loaded.plan,
        loaded.rate,
        node,
        start_s,
        end_s,
        buckets,
        &mut |sound| crate::peaks::pyramid_for(sound),
    );
    Some((peaks, duration))
}

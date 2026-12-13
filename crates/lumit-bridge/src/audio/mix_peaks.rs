use super::lock;
use lumit_core::model::Document;
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn stamp(comp: Uuid, signature: u64, rate: u32) -> String {
    format!("{comp}:{signature:x}:{rate}")
}

pub(crate) fn mix_stamp(comp: Uuid, doc: &Arc<Document>) -> Option<String> {
    let st = lock();
    let loaded = st.loaded_plan.as_ref()?;
    if st.loaded_comp != Some(comp)
        || !loaded
            .doc
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, doc))
    {
        return None;
    }
    st.loaded_sig.map(|sig| stamp(comp, sig, loaded.rate))
}

/// The loaded mix summarised over `[start_s, end_s)` - `min`, `max`, `rms`
/// per bucket, the shape the waveform lanes draw - and how long the mix runs,
/// or `None` when `comp` is not the mix the engine holds (nothing loaded, or
/// another comp's). With `bus`, what is routed into that Bus layer, through
/// each source's fader and send level, before its own rack and fader; `None`
/// as well when the bus is not in the mix. A prepare running alongside is not
/// a refusal: the plan in hand is the mix as it was a moment ago, which is
/// what the row wants over an empty lane, and the next ask has the new one.
/// The plan's `Arc` is cloned under the lock and walked outside it, so a wide
/// window never holds the audio bookkeeping up.
pub(crate) fn mix_peaks(
    comp: Uuid,
    bus: Option<Uuid>,
    start_s: f64,
    end_s: f64,
    buckets: usize,
    expected_stamp: Option<&str>,
) -> Result<Option<(Vec<f32>, f64, f64)>, std::io::Error> {
    let (loaded, current_stamp) = {
        let st = lock();
        // Not `worker_busy`: a prepare marks the worker busy the moment it is
        // kicked, and the row asks for one on every poll, so refusing while
        // one runs is refusing always. The loaded plan is only ever replaced
        // by a prepare that finished, so the worst this answers is the mix as
        // it stood one poll ago.
        if st.loaded_comp != Some(comp) {
            return Ok(None);
        }
        let Some(loaded) = st.loaded_plan.as_ref() else {
            return Ok(None);
        };
        let Some(signature) = st.loaded_sig else {
            return Ok(None);
        };
        let current_stamp = stamp(comp, signature, loaded.rate);
        if expected_stamp.is_some_and(|expected| current_stamp != expected) {
            return Ok(None);
        }
        (loaded.clone(), current_stamp)
    };
    let duration = loaded.plan.total_frames as f64 / f64::from(loaded.rate);
    let Some(bus) = bus else {
        let values = super::master_peaks::peaks(current_stamp, loaded, start_s, end_s, buckets)?;
        let covered_end = if values.len() == buckets * 3 {
            end_s
        } else {
            start_s + (end_s - start_s) * (values.len() / 3) as f64 / buckets.max(1) as f64
        };
        return Ok(Some((values, duration, covered_end)));
    };
    let Some(node) = loaded
        .info
        .node_of(bus)
        .filter(|&n| loaded.info.nodes.get(usize::from(n)).is_some_and(|n| n.bus))
    else {
        return Ok(None);
    };
    let peaks = lumit_render::mix::peaks::bus_peaks(
        &loaded.plan,
        loaded.rate,
        node,
        start_s,
        end_s,
        buckets,
        &mut |sound| crate::peaks::pyramid_for(sound),
    );
    Ok(Some((peaks, duration, end_s)))
}

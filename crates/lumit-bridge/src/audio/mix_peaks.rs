use super::{lock, AudioState, Loaded};
use lumit_core::model::Document;
use std::sync::Arc;
use uuid::Uuid;

pub(super) fn stamp(comp: Uuid, signature: u64, rate: u32) -> String {
    format!("{comp}:{signature:x}:{rate}")
}

enum PreparedMix<'a> {
    Silent,
    Plan(&'a Loaded, u64),
}

impl PreparedMix<'_> {
    fn stamp(&self, comp: Uuid) -> String {
        match self {
            Self::Silent => format!("{comp}:silent"),
            Self::Plan(loaded, signature) => stamp(comp, *signature, loaded.rate),
        }
    }
}

fn prepared_mix<'a>(
    st: &'a AudioState,
    comp: Uuid,
    doc: &Arc<Document>,
) -> Option<PreparedMix<'a>> {
    if st
        .silent_mix
        .as_ref()
        .is_some_and(|(of, held)| *of == comp && held.as_ptr() == Arc::as_ptr(doc))
    {
        return Some(PreparedMix::Silent);
    }
    let loaded = st.loaded_plan.as_ref()?;
    if st.loaded_comp != Some(comp)
        || !loaded
            .doc
            .as_ref()
            .is_some_and(|held| Arc::ptr_eq(held, doc))
    {
        return None;
    }
    Some(PreparedMix::Plan(loaded, st.loaded_sig?))
}

pub(crate) fn mix_stamp(comp: Uuid, doc: &Arc<Document>) -> Option<String> {
    prepared_mix(&lock(), comp, doc).map(|mix| mix.stamp(comp))
}

pub(crate) fn mix_peaks(
    comp: Uuid,
    doc: &Arc<Document>,
    bus: Option<Uuid>,
    start_s: f64,
    end_s: f64,
    buckets: usize,
    expected_stamp: Option<&str>,
) -> Result<Option<(Vec<f32>, f64, f64)>, std::io::Error> {
    let (loaded, current_stamp) = {
        let st = lock();
        let Some(mix) = prepared_mix(&st, comp, doc) else {
            return Ok(None);
        };
        let current_stamp = mix.stamp(comp);
        if expected_stamp.is_some_and(|expected| current_stamp != expected) {
            return Ok(None);
        }
        let loaded = match mix {
            PreparedMix::Silent => None,
            PreparedMix::Plan(loaded, _) => Some(loaded.clone()),
        };
        (loaded, current_stamp)
    };
    let Some(loaded) = loaded else {
        return Ok(doc.comp(comp).and_then(|c| {
            if bus.is_some_and(|id| !c.layers.iter().any(|l| l.id == id && l.is_bus())) {
                return None;
            }
            Some((vec![0.0; buckets * 3], c.duration.0.to_f64(), end_s))
        }));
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

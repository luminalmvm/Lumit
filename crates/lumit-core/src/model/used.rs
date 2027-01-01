use super::{Document, LayerKind};
use crate::sequence::{Clip, ClipSource};
use std::collections::BTreeMap;
use uuid::Uuid;

fn reach(clip: &Clip) -> (f64, f64) {
    if clip.retime.is_none() {
        let (a, b) = (clip.source_in.to_f64(), clip.source_out.to_f64());
        return (a.min(b), a.max(b));
    }
    let (from, length) = (clip.place_start.to_f64(), clip.place_duration.to_f64());
    (0..=64)
        .map(|i| clip.held_source_time(from + length * f64::from(i) / 64.0))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), s| {
            (low.min(s), high.max(s))
        })
}

impl Document {
    /// The stretches of each footage item and composition that a composition
    /// shows, in seconds of its own time, in order and joined where they meet.
    #[must_use]
    pub fn used_ranges(&self) -> BTreeMap<Uuid, Vec<(f64, f64)>> {
        let mut found = BTreeMap::<Uuid, Vec<(f64, f64)>>::new();
        let mut add = |id: Uuid, (from, to): (f64, f64)| {
            let from = from.max(0.0);
            if to > from {
                found.entry(id).or_default().push((from, to));
            }
        };
        for layer in self.comps().flat_map(|comp| &comp.layers) {
            match &layer.kind {
                LayerKind::Footage { item: id } | LayerKind::Precomp { comp: id } => {
                    add(*id, layer.source_reach());
                }
                LayerKind::Sequence { clips } => {
                    for clip in clips {
                        if let ClipSource::Footage(id) | ClipSource::Comp(id) = clip.source {
                            add(id, reach(clip));
                        }
                    }
                }
                _ => {}
            }
        }
        for ranges in found.values_mut() {
            ranges.sort_by(|a, b| a.0.total_cmp(&b.0));
            ranges.dedup_by(|next, last| {
                let joined = next.0 <= last.1 + 1e-6;
                if joined {
                    last.1 = last.1.max(next.1);
                }
                joined
            });
        }
        found
    }
}

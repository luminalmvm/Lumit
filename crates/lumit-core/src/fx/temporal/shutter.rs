use super::{holds_below, sample_of, stack_accumulation_mb};
use crate::group::retime::GroupClocks;
use crate::model::{Composition, Document, Layer};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Open {
    pub offset: f64,
    pub time: f64,
    pub local: f64,
    pub held: bool,
}

impl Open {
    pub fn plain(
        comp: &Composition,
        clocks: &GroupClocks<'_>,
        layer: &Layer,
        from: f64,
        offset: f64,
    ) -> Self {
        let dt = 1.0 / comp.frame_rate.fps().max(1.0);
        let time = super::held_in(comp, from + offset * dt);
        Self {
            offset,
            time,
            local: clocks.local_time(layer, time),
            held: false,
        }
    }

    fn through(self, clocks: &GroupClocks<'_>, layer: &Layer) -> Self {
        let held = sample_of(clocks, layer, self.time);
        let time = held.map_or(self.time, |held| held.time);
        Self {
            offset: self.offset,
            time,
            local: held
                .and_then(|held| held.held_on_group)
                .unwrap_or_else(|| clocks.local_time(layer, time)),
            held: self.held || held.is_some(),
        }
    }
}

/// The sub-frame offsets, in comp frames, each layer's **footage** is wanted at
/// for the accumulation motion blur adjustments above it (docs/08 §3.26,
/// docs/impl/temporal-rerender.md §2). 1:1 with `layers`, top-to-bottom; empty
/// for a layer no live accumulation adjustment covers, which is every layer in
/// an ordinary comp, so the decode planner pays nothing there.
///
/// **In plain terms.** Accumulation motion blur re-renders the scene below it
/// at several moments inside one frame. Transforms and effects re-resolve at
/// those moments for free; footage does not, because a decoded frame is a
/// decoded frame. This is the list of moments the decode planner has to fetch
/// (or synthesise) each covered clip at, so that a clip playing under the
/// adjustment smears the way a moving layer does.
///
/// Every live accumulation adjustment above a layer contributes its offsets,
/// as a union: with two stacked, the inner one's own re-render wants its
/// samples of the footage and the outer one's re-render (inside which the inner
/// is held to a still) wants its own. A **plain layer carrying the effect**
/// wants its own offsets too, for itself alone: there it averages its own clip
/// over the shutter rather than re-rendering anything beneath. Sorted and
/// deduplicated on the exact value, since each consumer looks its offsets up
/// by the same maths that made them. Visibility and span are read at `t_comp`,
/// as the draw builder reads them for the draw itself.
pub fn opened(
    doc: &Document,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
) -> Vec<Vec<Open>> {
    let mut below_hold = t;
    let mut above: Vec<Open> = Vec::new();
    let mut out = Vec::with_capacity(comp.layers.len());
    for layer in &comp.layers {
        let live = layer.switches.visible && clocks.in_span(layer, below_hold);
        let own = |into: &mut Vec<Open>| {
            let lt = clocks.local_time(layer, below_hold);
            let worn = crate::sequence::transition::read_at(doc, layer, lt).filter(|_| live);
            let worn = worn.as_ref().unwrap_or(layer);
            let _on = crate::expression::OnLayer::of(worn, lt);
            let shutter = live.then(|| stack_accumulation_mb(&worn.effects, worn.switches.fx, lt));
            for offset in shutter
                .flatten()
                .map(|p| p.sample_offsets())
                .unwrap_or_default()
            {
                if !into.iter().any(|o| o.offset.to_bits() == offset.to_bits()) {
                    into.push(Open::plain(comp, clocks, layer, below_hold, offset));
                }
            }
            into.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        };
        if !layer.is_adjustment() {
            let mut mine: Vec<Open> = above.iter().map(|o| o.through(clocks, layer)).collect();
            own(&mut mine);
            out.push(mine);
            continue;
        }
        out.push(above.clone());
        if !crate::occlusion::shown(comp, layer) {
            continue;
        }
        for open in &mut above {
            if clocks.in_span(layer, open.time) {
                *open = open.through(clocks, layer);
            }
        }
        own(&mut above);
        if holds_below(comp, clocks, layer, below_hold) {
            below_hold = sample_of(clocks, layer, below_hold).map_or(below_hold, |s| s.time);
        }
    }
    out
}

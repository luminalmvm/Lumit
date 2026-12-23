use std::sync::Arc;

use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, Document};
use uuid::Uuid;

use super::{feed_f64, feed_layer, Quality, SourceStamper};

/// **The moments an effect shows its own input at** (Timewarp,
/// `lumit_core::fx::moments`): the layer built again at each, or on an
/// adjustment layer every layer below it, fed as they are at that moment. The
/// moments are the ones the builder renders, from the same code.
#[allow(clippy::too_many_arguments)]
pub(crate) fn feed_own_moments(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    feed_clip_moments(h, doc, comp, layer, t, quality, stamper, visited)?;
    let clocks = GroupClocks::new(comp);
    let times =
        lumit_core::fx::moments::own_moments_at(doc, comp, &clocks, layer, &Moment::plain(t), t);
    if times.is_empty() {
        return Some(());
    }
    h.update(b"own-moments/");
    let below = comp
        .layers
        .iter()
        .position(|l| l.id == layer.id)
        .map_or(&[][..], |i| &comp.layers[i + 1..]);
    for m in times {
        let (tau, comp) = (m.time, &*clocks.on_clock(comp, m.on));
        let clocks = GroupClocks::new(comp);
        feed_f64(h, tau);
        // The layer itself is built at every moment, in its span or not. The
        // layers below an adjustment are drawn as the comp draws them there,
        // their own moments with them.
        if !layer.is_adjustment() {
            let lt = lumit_core::time::layer_time(tau, layer.start_offset.0);
            feed_layer(h, doc, comp, layer, tau, lt, quality, stamper, visited)?;
            continue;
        }
        for l in below {
            let live = l.switches.visible && !l.audio_only && clocks.in_span(l, tau);
            h.update(&[u8::from(live)]);
            if live {
                let lt = lumit_core::time::layer_time(tau, l.start_offset.0);
                feed_layer(h, doc, comp, l, tau, lt, quality, stamper, visited)?;
                feed_own_moments(h, doc, comp, l, tau, quality, stamper, visited)?;
            }
        }
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn feed_clip_moments(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &lumit_core::model::Layer,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    use lumit_core::fx::temporal::{stack_is_temporal, stack_temporal_window};
    let lumit_core::model::LayerKind::Sequence { clips } = &layer.kind else {
        return Some(());
    };
    let dt = 1.0 / comp.frame_rate.fps().max(1.0);
    let at = comp.layers.iter().position(|l| l.id == layer.id);
    let shutter = lumit_core::fx::temporal::accumulation_shutter_offsets(&comp.layers, t);
    let plays_comp = clips
        .iter()
        .any(|c| matches!(c.source, lumit_core::sequence::ClipSource::Comp(_)));
    let lt = GroupClocks::new(comp).local_time(layer, t);
    let worn = lumit_core::grade::groups::seen_at(doc, layer, lt);
    let (fx, on) = (&worn.effects, layer.switches.fx);
    let window = if plays_comp && stack_is_temporal(fx, on) {
        stack_temporal_window(fx, on, lt / dt, 1.0 / dt)
    } else {
        Vec::new()
    };
    let neighbours = window.into_iter().filter(|&o| o != 0).map(f64::from);
    for off in at
        .and_then(|at| shutter.get(at))
        .into_iter()
        .flatten()
        .copied()
        .chain(neighbours)
    {
        let tau = t + off * dt;
        h.update(b"clip-moment/");
        feed_f64(h, off);
        let lt = lumit_core::time::layer_time(tau, layer.start_offset.0);
        feed_layer(h, doc, comp, layer, tau, lt, quality, stamper, visited)?;
    }
    Some(())
}

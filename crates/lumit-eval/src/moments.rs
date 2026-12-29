use std::sync::Arc;

use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, Document, Layer};
use lumit_core::retime::Interpolation;
use uuid::Uuid;

use super::{feed_f64, feed_interp, feed_layer, feed_planes, feed_roto, Quality, SourceStamper};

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
    feed_shutter(h, (doc, comp), layer, t, quality, stamper, visited)?;
    super::graph_time_key::feed_host(h, doc, comp, layer, t, quality, stamper, visited)?;
    let clocks = GroupClocks::new(comp);
    let times =
        lumit_core::fx::moments::own_moments_at(doc, comp, &clocks, layer, &Moment::plain(t), t);
    let below = comp
        .layers
        .iter()
        .position(|l| l.id == layer.id)
        .map_or(&[][..], |i| &comp.layers[i + 1..]);
    if layer.is_adjustment() {
        for tau in below_times(comp, &clocks, layer, t) {
            h.update(b"below-then/");
            crate::lights::feed_view_then(h, doc, (comp, tau), stamper);
            feed_below(h, doc, comp, below, tau, quality, stamper, visited)?;
            h.update(&between_key(doc, comp, tau, stamper).to_le_bytes());
        }
    }
    feed_cells(h, doc, comp, layer, t, quality, stamper, visited)?;
    if times.is_empty() {
        return Some(());
    }
    h.update(b"own-moments/");
    for m in times {
        let (whole, seen_at) = clocks.seen_then(comp, &m, t);
        let seen = (&*whole, seen_at);
        crate::lights::feed_view_then(h, doc, seen, stamper);
        let (tau, comp) = (m.time, &*clocks.on_clock(comp, m.on));
        feed_f64(h, tau);
        // The layer itself is built at every moment, in its span or not. The
        // layers below an adjustment are drawn as the comp draws them there,
        // their own moments with them.
        if !layer.is_adjustment() {
            let lt = lumit_core::time::layer_time(tau, layer.start_offset.0);
            feed_layer(h, doc, comp, layer, tau, lt, quality, stamper, visited)?;
            continue;
        }
        feed_below(h, doc, comp, below, tau, quality, stamper, visited)?;
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn feed_cells(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    use lumit_core::fx::{cells, effects::film_strip::DEEPEST};
    let within = visited.iter().rev().take_while(|id| id.is_max()).count();
    if within >= usize::from(DEEPEST) || !cells::wears(doc, layer) {
        return Some(());
    }
    let clocks = GroupClocks::new(comp);
    let (own, t_own) = cells::on_own_clock(comp, &clocks, layer.id, &Moment::plain(t));
    let on = clocks.on(layer.id, t);
    let mut named = Vec::new();
    for (strip, at) in cells::drawn(doc, &own, layer, t_own) {
        for cell in cells::of(doc, &own, layer, strip, at) {
            if named.contains(&cell) {
                continue;
            }
            h.update(b"cell/");
            visited.push(Uuid::max());
            let seen = cell.seen(doc, &own);
            let name = super::comp_key_visited(doc, &seen, cell.at, quality, stamper, visited);
            visited.pop();
            h.update(&name?.0.to_le_bytes());
            if on.is_some() {
                let (view, then) = clocks.seen_then(comp, &Moment { time: cell.at, on }, t);
                crate::lights::feed_view_then(h, doc, (&view, then), stamper);
            }
            named.push(cell);
        }
    }
    Some(())
}

fn below_times(comp: &Composition, clocks: &GroupClocks<'_>, layer: &Layer, t: f64) -> Vec<f64> {
    use lumit_core::fx::temporal;
    let lt = clocks.local_time(layer, t);
    let _on = lumit_core::expression::OnLayer::of(layer, lt);
    let (fx, on) = (&layer.effects, layer.switches.fx);
    let held = temporal::stack_posterize(fx, on, lt)
        .map(|p| temporal::posterize_held_time(t, p.rate, p.phase));
    let dt = comp.frame_seconds();
    let shutter = temporal::stack_accumulation_mb(fx, on, lt)
        .map(|p| p.sample_offsets())
        .unwrap_or_default();
    [shutter.first(), shutter.last()]
        .into_iter()
        .flatten()
        .map(|off| temporal::held_in(comp, t + off * dt))
        .chain(held)
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn feed_below(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    below: &[Layer],
    tau: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let clocks = GroupClocks::new(comp);
    for l in below {
        let live = l.switches.visible && !l.audio_only && clocks.in_span(l, tau);
        h.update(&[u8::from(live)]);
        if live {
            let lt = clocks.local_time(l, tau);
            feed_layer(h, doc, comp, l, tau, lt, quality, stamper, visited)?;
            feed_own_moments(h, doc, comp, l, tau, quality, stamper, visited)?;
        }
    }
    Some(())
}

#[must_use]
pub fn between_key(
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    stamper: &dyn SourceStamper,
) -> u128 {
    let mut h = blake3::Hasher::new();
    feed_between(&mut h, doc, comp, t, stamper, &mut vec![comp.id]);
    let mut k = [0u8; 16];
    k.copy_from_slice(&h.finalize().as_bytes()[..16]);
    u128::from_le_bytes(k)
}

pub(crate) fn memo_tag(quality: Quality, visited: &[Uuid]) -> u32 {
    quality.divisor | (u32::from(visited.contains(&Uuid::nil())) << 31)
}

fn feed_shutter(
    h: &mut blake3::Hasher,
    (doc, comp): (&Arc<Document>, &Composition),
    layer: &lumit_core::model::Layer,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let lumit_core::model::LayerKind::Precomp { comp: id } = layer.kind else {
        return Some(());
    };
    let Some(nested) = doc
        .comp(id)
        .filter(|_| !crate::key_memo::seen(visited, &id))
    else {
        return Some(());
    };
    if visited.contains(&Uuid::nil()) {
        return Some(());
    }
    let clocks = GroupClocks::new(comp);
    let Some((p, moments)) =
        lumit_core::fx::temporal::precomp_shutter(comp, layer, nested, &clocks, t)
    else {
        return Some(());
    };
    h.update(b"shutter/");
    for (at, nt) in moments {
        let lt = clocks.local_time(layer, at);
        let placed = lumit_core::template::placed::for_layer(doc, comp, layer, lt, at, None);
        let doc = placed.as_ref().unwrap_or(doc);
        let nested = doc.comp(nested.id).unwrap_or(nested);
        let forced = p
            .forced_layer_mb()
            .map(|mb| lumit_core::fx::temporal::motion_blur_forced(nested, mb));
        let shown = forced.as_ref().unwrap_or(nested);
        visited.extend([id, Uuid::nil()]);
        let name = super::comp_key_visited(doc, shown, nt, quality, stamper, visited);
        let values = layer
            .graph_inputs
            .as_ref()
            .filter(|i| lumit_core::fx::effects::template::comp_of(i).is_none());
        let inputs = values.map_or(Some(()), |inputs| {
            super::feed_effect_stack(
                h,
                true,
                std::slice::from_ref(inputs),
                Some((layer, clocks.comp_time(layer.id, t))),
                comp,
                doc,
                t,
                nt,
                quality,
                stamper,
                visited,
                true,
            )
        });
        visited.truncate(visited.len() - 2);
        inputs?;
        if let Some(inputs) = values {
            let key = super::instance_key(doc, nested, inputs, nt, quality, stamper)?;
            h.update(&key.to_le_bytes());
        }
        h.update(&name?.0.to_le_bytes());
        h.update(&between_key(doc, nested, nt, stamper).to_le_bytes());
    }
    Some(())
}

fn feed_between(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    t: f64,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) {
    use lumit_core::comp_graph::GraphNode;
    use lumit_core::model::{LayerKind, ProjectItem};
    use lumit_core::sequence::{shown_at, ClipSource, Shown};
    use lumit_core::template::placed;
    let mut within = |h: &mut blake3::Hasher, doc: &Arc<Document>, nested: &Composition, t| {
        if !visited.contains(&nested.id) {
            visited.push(nested.id);
            feed_between(h, doc, nested, t, stamper, visited);
            visited.pop();
        }
    };
    for node in comp.graph.iter().flat_map(|graph| &graph.nodes) {
        let item = match node {
            GraphNode::Read { item, .. } => Some(item),
            GraphNode::Input { input, .. } => input.preview.as_ref(),
            GraphNode::Fx(inst) => {
                if let Some((nested, _)) = lumit_core::comp_graph::time::applied(doc, inst) {
                    within(h, doc, nested, t);
                }
                None
            }
            GraphNode::Output { .. } => None,
        };
        match item.and_then(|item| doc.item(*item)) {
            Some(ProjectItem::Composition(nested)) => within(h, doc, nested, t),
            Some(ProjectItem::Footage(f)) => feed_position(h, f.id, t, None, stamper),
            _ => {}
        }
    }
    let headers = comp.groups.iter();
    let headers = headers.filter(|g| lumit_core::group::header_live(g));
    for inst in headers.flat_map(|g| &g.effects) {
        if let Some((graph, _)) = lumit_core::comp_graph::time::applied(doc, inst) {
            within(h, doc, graph, t);
        }
    }
    let clocks = GroupClocks::new(comp);
    for layer in comp.layers.iter().filter(|l| clocks.in_span(l, t)) {
        let lt = clocks.local_time(layer, t);
        for inst in layer.effects.iter().filter(|_| layer.switches.fx) {
            if let Some((graph, _)) = lumit_core::comp_graph::time::applied(doc, inst) {
                let at = lumit_core::fx::temporal::effect_time_on(layer, lt);
                within(h, doc, graph, at);
            }
        }
        match &layer.kind {
            LayerKind::Footage { item } => {
                let shown = Some((layer, &layer.interpolation, lt));
                feed_position(h, *item, layer.source_time_at(lt), shown, stamper);
            }
            LayerKind::Precomp { comp: id } => {
                let placed = placed::for_layer(doc, comp, layer, lt, t, None);
                let doc = placed.as_ref().unwrap_or(doc);
                if let Some(nested) = doc.comp(*id) {
                    let at = lumit_core::model::nested_source_time(layer, nested, lt);
                    within(h, doc, nested, at);
                }
            }
            LayerKind::Sequence { clips } => {
                let shown = match shown_at(clips, lt) {
                    Shown::Nothing => [None, None],
                    Shown::One { clip, .. } => [Some(clip), None],
                    Shown::Two {
                        outgoing, incoming, ..
                    } => [Some(outgoing), Some(incoming)],
                };
                for clip in shown.into_iter().flatten() {
                    if let ClipSource::Footage(item) = clip.source {
                        let shown = Some((layer, &clip.interpolation, lt));
                        feed_position(h, item, clip.held_source_time(lt), shown, stamper);
                        continue;
                    }
                    let placed = placed::for_clip(doc, comp, layer, clip, lt, t);
                    let doc = placed.as_ref().unwrap_or(doc);
                    if let Some(nested) = lumit_core::multicam::nested_for(doc, clip) {
                        within(h, doc, &nested, clip.nested_time(&nested, lt));
                    }
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn flow_pair(
    layer: &Layer,
    nested: &Composition,
    (lt, comp_fps): (f64, f64),
    visited: &[Uuid],
) -> Option<(f64, f64, f32)> {
    if visited.contains(&Uuid::nil()) {
        return None;
    }
    lumit_core::precomp_flow::pair(layer, nested, lt, comp_fps)
}

fn feed_position(
    h: &mut blake3::Hasher,
    item: Uuid,
    at: f64,
    shown: Option<(&Layer, &Interpolation, f64)>,
    stamper: &dyn SourceStamper,
) {
    let Some(fps) = stamper.source_fps(item).filter(|fps| *fps > 0.0) else {
        return;
    };
    if let Some((_, flow @ Interpolation::Flow(_), lt)) = shown {
        feed_interp(h, flow, lt, stamper);
        feed_f64(h, at);
    }
    let v = (at * fps).max(0.0);
    let (floor, part) = (v.floor(), v.fract() as f32);
    let frame = |v: f64| stamper.stamp(item, v / fps, false);
    let pair = [frame(floor), frame(floor + 1.0)];
    if part > 0.0 && pair[0] != pair[1] {
        h.update(b"between/");
        h.update(item.as_bytes());
        for (identity, frame) in pair.into_iter().flatten() {
            h.update(identity.as_bytes());
            h.update(&frame.to_le_bytes());
            if let Some((layer, ..)) = shown {
                feed_roto(h, layer, frame, stamper);
                feed_planes(h, layer, frame, stamper);
            }
        }
        h.update(&part.to_le_bytes());
    }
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
    let dt = comp.frame_seconds();
    let at = comp.layers.iter().position(|l| l.id == layer.id);
    let clocks = GroupClocks::new(comp);
    let shutter = lumit_core::fx::temporal::shutter::opened(doc, comp, &clocks, t);
    let plays_comp = clips
        .iter()
        .any(|c| matches!(c.source, lumit_core::sequence::ClipSource::Comp(_)));
    let lt = clocks.local_time(layer, t);
    let worn = lumit_core::grade::groups::seen_at(doc, layer, lt);
    let (fx, on) = (&worn.effects, layer.switches.fx);
    let window = if plays_comp && stack_is_temporal(fx, on) {
        let _on = lumit_core::expression::OnLayer::of(layer, lt);
        stack_temporal_window(fx, on, lt / dt, 1.0 / dt)
    } else {
        Vec::new()
    };
    let near = |o: i32| {
        let (off, lt) = (f64::from(o), clocks.local_step(layer, t, o, dt));
        (off, t + off * dt, lt)
    };
    let neighbours = window.into_iter().filter(|&o| o != 0);
    for (off, tau, lt) in at
        .and_then(|at| shutter.get(at))
        .into_iter()
        .flatten()
        .map(|open| (open.offset, open.time, open.local))
        .chain(neighbours.map(near))
    {
        h.update(b"clip-moment/");
        feed_f64(h, off);
        crate::lights::feed_view_then(h, doc, (comp, tau), stamper);
        feed_layer(h, doc, comp, layer, tau, lt, quality, stamper, visited)?;
        if plays_comp {
            h.update(&between_key(doc, comp, tau, stamper).to_le_bytes());
        }
    }
    Some(())
}

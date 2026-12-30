use std::cell::Cell;
use std::sync::Arc;

use lumit_core::comp_graph::demands::{self, Docs, Visit};
use lumit_core::comp_graph::time::{reads_other_times, At, Clock};
use lumit_core::comp_graph::{CompGraph, GraphNode, GraphView, InputKind};
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, Document, EffectInstance, Layer, ProjectItem};
use uuid::Uuid;

use super::moments::{between_key, feed_own_moments};
use super::{
    comp_key_visited, feed_boxes, feed_drivers, feed_f64, feed_layer, Quality, SourceStamper,
};

#[derive(Clone, Copy, Default)]
pub(super) enum Seen {
    #[default]
    Own,
    Boxes,
    Applied(Clock),
    Inside,
}

thread_local! {
    static SEEN: Cell<Seen> = const { Cell::new(Seen::Own) };
}

pub(super) fn under<R>(seen: Seen, make: impl FnOnce() -> R) -> R {
    let before = SEEN.replace(seen);
    let made = make();
    SEEN.set(before);
    made
}

pub(super) fn under_boxes<R>(make: impl FnOnce() -> R) -> R {
    under(Seen::Boxes, make)
}

pub(super) fn applied<R>(
    (comp, layer): (&Composition, Option<&Layer>),
    make: impl FnOnce() -> R,
) -> R {
    let seen = match (SEEN.get(), layer) {
        (Seen::Boxes, _) => Seen::Inside,
        (_, Some(layer)) => Seen::Applied(Clock::on(comp, layer)),
        (_, None) => Seen::Applied(Clock::of(comp)),
    };
    under(seen, make)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    graph: &CompGraph,
    t: f64,
    view: GraphView<'_>,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let clock = match SEEN.get() {
        Seen::Inside => return Some(()),
        Seen::Applied(clock) => clock,
        Seen::Own | Seen::Boxes => Clock::of(comp),
    };
    if !reads_other_times(doc, graph) {
        return Some(());
    }
    let docs = Docs::from(doc);
    let looked = (view.quiet, view.pictures_fed);
    let root = At::new(t, t);
    let asked = demands::demands(docs, (comp, graph), looked, clock, root, visited);
    h.update(b"graph-times/");
    let mut fed = vec![t.to_bits()];
    for at in asked.times {
        let bits = at.t.to_bits();
        let nth = fed.iter().position(|t| *t == bits);
        h.update(&[u8::from(at.still()), u8::from(at.sample)]);
        h.update(&(nth.unwrap_or(fed.len()) as u32).to_le_bytes());
        if nth.is_none() {
            fed.push(bits);
            under_boxes(|| feed_boxes(h, doc, comp, graph, at.t, view, quality, stamper, visited))?;
            feed_drivers(h, doc, comp, graph, at.t, stamper);
        }
        if at.sample {
            h.update(&between_key(doc, comp, at.t, stamper).to_le_bytes());
        }
    }
    for visit in &asked.reads {
        feed_edge(h, doc, visit, quality, stamper, visited)?;
    }
    Some(())
}

fn feed_edge(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    visit: &Visit,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let within = visit.path.last().and_then(|id| doc.comp(*id));
    let node = within.and_then(|c| c.graph.as_ref()?.node(visit.node));
    let item = match node {
        Some(GraphNode::Read { item, .. }) => Some(*item),
        Some(GraphNode::Input { input, .. }) => input.preview,
        _ => None,
    };
    let at = &visit.at;
    if at.measured {
        let read = item.into_iter();
        crate::moved_key::feed_reads(h, doc, read, (at.base, at.t), visited);
    }
    match item.and_then(|id| doc.item(id)) {
        Some(ProjectItem::Footage(f)) => {
            let shown = stamper
                .source_fps(f.id)
                .zip(stamper.stamp(f.id, at.t.max(0.0), false));
            let past = shown.is_some_and(|(fps, (_, frame))| (at.t * fps).floor() > frame as f64);
            h.update(&[u8::from(at.t < 0.0), u8::from(past)]);
        }
        Some(ProjectItem::Composition(nested)) if !super::key_memo::seen(visited, &nested.id) => {
            let frame = 1.0 / nested.frame_rate.fps().max(1.0);
            let shown = at.read(Some(nested.duration.0.to_f64()), frame);
            h.update(&[2, u8::from(shown.is_some())]);
            let Some(((t, _), mb)) = shown.zip(at.forced) else {
                return Some(());
            };
            let forced = lumit_core::fx::temporal::motion_blur_forced(nested, mb);
            visited.extend([nested.id, Uuid::nil()]);
            let key = comp_key_visited(doc, &forced, t, quality, stamper, visited);
            visited.truncate(visited.len() - 2);
            h.update(&key?.0.to_le_bytes());
        }
        _ => {}
    }
    Some(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_placed(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    nested: &Composition,
    (host, inst): ((&Composition, Option<&Layer>), &EffectInstance),
    (comp_time, t): (f64, f64),
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let Some(graph) = nested.graph.as_ref().filter(|g| reads_other_times(doc, g)) else {
        return Some(());
    };
    let quiet = demands::host_values(doc.into(), host, inst, graph, (comp_time, t));
    let view = GraphView {
        values: &quiet,
        quiet: &quiet,
        pictures_fed: false,
    };
    under(Seen::Own, || {
        feed(h, doc, nested, graph, t, view, quality, stamper, visited)
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn feed_host(
    h: &mut blake3::Hasher,
    doc: &Arc<Document>,
    comp: &Composition,
    layer: &Layer,
    t: f64,
    quality: Quality,
    stamper: &dyn SourceStamper,
    visited: &mut Vec<Uuid>,
) -> Option<()> {
    let clocks = GroupClocks::new(comp);
    let asked = demands::host_moments(doc.into(), comp, &clocks, layer, &Moment::plain(t), t);
    if asked.is_empty() {
        return Some(());
    }
    h.update(b"graph-host/");
    let seen = lumit_core::grade::groups::seen_at(doc, layer, clocks.local_time(layer, t));
    let below = comp.layers.iter().position(|l| l.id == layer.id);
    let below = below.map_or(&[][..], |i| &comp.layers[i + 1..]);
    for host in asked {
        let forced = host
            .at
            .forced
            .map(|mb| lumit_core::fx::temporal::motion_blur_forced(comp, mb));
        let comp = forced.as_ref().unwrap_or(comp);
        let (whole, seen_at) = clocks.seen_then(comp, &host.moment, t);
        let view = (&*whole, seen_at);
        let comp = &*clocks.on_clock(comp, host.moment.on);
        let (clocks, tau) = (GroupClocks::new(comp), host.moment.time);
        super::lights::feed_view_then(h, doc, view, stamper);
        h.update(&(host.nth as u32).to_le_bytes());
        h.update(&[u8::from(host.at.sample), u8::from(host.at.bounded)]);
        let effect = seen.effects.iter().find(|e| e.id == host.effect);
        let read = effect.filter(|_| host.nth > 0).and_then(|e| {
            let (_, graph) = lumit_core::comp_graph::time::applied(doc, e)?;
            let mut rows = graph.inputs().filter(|i| i.kind == InputKind::Picture);
            let id = e.layer_ref(&rows.nth(host.nth)?.id)?;
            comp.layers.iter().find(|l| l.id == id).cloned()
        });
        let own = (host.nth == 0 && !layer.is_adjustment()).then(|| {
            let mut own = Layer::clone(&seen);
            let at = own.effects.iter().position(|e| e.id == host.effect);
            own.effects.truncate(at.unwrap_or(own.effects.len()));
            own
        });
        let shown: Vec<&Layer> = match (&own, &read) {
            (Some(own), _) => vec![own],
            (None, Some(read)) => vec![read],
            (None, None) if host.nth == 0 => below.iter().collect(),
            (None, None) => Vec::new(),
        };
        for l in shown {
            let through = host.nth == 0 && layer.is_adjustment();
            let live = l.switches.visible && !l.audio_only;
            let in_span = clocks.in_span(l, tau);
            h.update(&[u8::from(in_span)]);
            if through && !(live && in_span) {
                continue;
            }
            let lt = clocks.local_time(l, tau);
            if host.at.measured {
                let now = clocks.local_time(l, t);
                crate::moved_key::feed_layer(h, doc, l, (now, lt), visited);
            }
            feed_layer(h, doc, comp, l, tau, lt, quality, stamper, visited)?;
            if through {
                feed_own_moments(h, doc, comp, l, tau, quality, stamper, visited)?;
            }
            if host.at.sample {
                let mut alone = comp.clone();
                alone.layers = vec![l.clone()];
                h.update(&between_key(doc, &alone, tau, stamper).to_le_bytes());
            }
        }
        if let Some(mb) = host.at.forced {
            for v in [mb.shutter_angle, mb.shutter_phase] {
                feed_f64(h, v);
            }
            h.update(&mb.samples.to_le_bytes());
        }
    }
    Some(())
}

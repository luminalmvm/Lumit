use lumit_core::comp_graph::demands::{self, Docs, HostMoment, Visit};
use lumit_core::comp_graph::time::{measures_motion, At, Clock};
use lumit_core::comp_graph::{read_layer, CompGraph, GraphNode};
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind};
use uuid::Uuid;

use super::moments::has;
use super::{collect_comp_jobs, fit_texture, media_source, moment_offset, PlanContext};
use crate::decode::{CompJob, Cut, ShutterSample};

pub(super) type Values = Vec<(String, EffectValue)>;

#[derive(Clone, Copy)]
pub(super) struct Host<'a> {
    pub(super) comp: &'a Composition,
    pub(super) layer: Option<&'a Layer>,
    pub(super) t: f64,
    pub(super) between: &'a [f64],
}

impl Host<'_> {
    pub(super) fn clock(&self) -> Clock {
        match self.layer {
            Some(layer) => Clock::on(self.comp, layer),
            None => Clock::of(self.comp),
        }
    }

    pub(super) fn values(
        &self,
        ctx: &PlanContext<'_>,
        inst: &EffectInstance,
        graph: &CompGraph,
        lt: f64,
    ) -> Values {
        demands::host_values(
            docs(ctx),
            (self.comp, self.layer),
            inst,
            graph,
            (self.t, lt),
        )
    }
}

fn docs<'a>(ctx: &PlanContext<'a>) -> Docs<'a> {
    Docs {
        doc: ctx.doc,
        shared: ctx.shared,
    }
}

pub(super) fn handed<'a>(
    (comp, layer, nested): (&'a Composition, &'a Layer, &'a Composition),
    t: f64,
) -> impl Fn(&PlanContext<'_>, f64) -> Values + 'a {
    move |ctx, at| {
        let placed = layer.graph_inputs.as_ref().zip(nested.graph.as_ref());
        placed.map_or_else(Vec::new, |(inst, graph)| {
            let host = Host {
                comp,
                layer: Some(layer),
                t,
                between: &[],
            };
            host.values(ctx, inst, graph, at)
        })
    }
}

struct Wanted {
    node: Uuid,
    path: Vec<Uuid>,
    base: f64,
    stills: Vec<(At, Option<f64>)>,
}

fn add(wanted: &mut Vec<Wanted>, visit: &Visit, base: f64, still: Option<(At, Option<f64>)>) {
    let same = |w: &Wanted| {
        w.node == visit.node && w.path == visit.path && w.base.to_bits() == base.to_bits()
    };
    let at = wanted.iter().position(same).unwrap_or_else(|| {
        wanted.push(Wanted {
            node: visit.node,
            path: visit.path.clone(),
            base,
            stills: Vec::new(),
        });
        wanted.len() - 1
    });
    if let Some(still) = still {
        if !wanted[at].stills.iter().any(|(at, _)| *at == still.0) {
            wanted[at].stills.push(still);
        }
    }
}

pub(super) fn collect(
    ctx: &PlanContext<'_>,
    (comp, graph): (&Composition, &CompGraph),
    values: &dyn Fn(f64) -> Values,
    fed: bool,
    clock: Clock,
    (t, moments): (f64, &[f64]),
    jobs: &mut Vec<CompJob>,
    visited: &[Uuid],
) {
    let mut roots = vec![At::new(t, t).sampled(has(ctx.between, t))];
    for &m in moments {
        let at = At::new(m, t).sampled(has(ctx.between, m));
        if !roots.contains(&at) {
            roots.push(at);
        }
    }
    let mut visits: Vec<Visit> = Vec::new();
    for at in roots {
        let values = values(at.t);
        let asked = demands::demands(docs(ctx), (comp, graph), (&values, fed), clock, at, visited);
        for visit in asked.reads {
            if !visits.contains(&visit) {
                visits.push(visit);
            }
        }
    }
    let mut comps = Vec::new();
    let mut files = Vec::new();
    for visit in &visits {
        let Some((_, layer)) = node_of(ctx, &visit.path, visit.node) else {
            continue;
        };
        match layer.kind {
            LayerKind::Precomp { comp: id } => {
                let Some(nested) = ctx.doc.comp(id).filter(|c| !visit.path.contains(&c.id)) else {
                    continue;
                };
                let frame = 1.0 / nested.frame_rate.fps().max(1.0);
                let end = Some(nested.duration.0.to_f64());
                if let Some((t, base)) = visit.at.read(end, frame) {
                    let at = visit.at.placed(t, base);
                    add(&mut comps, visit, base, at.still().then_some((at, Some(t))));
                }
            }
            LayerKind::Footage { item } => {
                let length = crate::source::effective_media(ctx.doc, ctx.probes, item)
                    .and_then(|(_, probe)| probe.video())
                    .map(|(fps, _, _, frames)| (frames as f64 / fps, 1.0 / fps));
                let (end, frame) = length.unzip();
                let shown = visit.at.on_file().read(end, frame.unwrap_or_default());
                let still = (visit.at, shown.map(|(t, _)| t));
                let still = Some(still).filter(|_| visit.at.still());
                add(&mut files, visit, visit.at.base, still);
            }
            _ => {}
        }
    }
    for want in &comps {
        comp_jobs(ctx, want, jobs);
    }
    let native = measures_motion(ctx.doc, graph);
    for want in &files {
        jobs.extend(file_job(ctx, want, native));
    }
}

fn node_of<'a>(
    ctx: &PlanContext<'a>,
    path: &[Uuid],
    node: Uuid,
) -> Option<(&'a Composition, Layer)> {
    let within = ctx.doc.comp(*path.last()?)?;
    let item = match within.graph.as_ref()?.node(node)? {
        GraphNode::Read { item, .. } => *item,
        GraphNode::Input { input, .. } => input.preview?,
        _ => return None,
    };
    let layer = read_layer(node, ctx.doc.item(item)?, within)?;
    Some((within, layer))
}

fn comp_jobs(ctx: &PlanContext<'_>, want: &Wanted, jobs: &mut Vec<CompJob>) {
    let Some((_, layer)) = node_of(ctx, &want.path, want.node) else {
        return;
    };
    let LayerKind::Precomp { comp } = layer.kind else {
        return;
    };
    let Some(nested) = ctx.doc.comp(comp) else {
        return;
    };
    if want.stills.is_empty()
        && ctx
            .held
            .zip(ctx.shared)
            .is_some_and(|(held, read)| held(read, nested, want.base, None, ctx.chain))
    {
        return;
    }
    let times: Vec<f64> = want.stills.iter().map(|(at, _)| at.t).collect();
    let mixed = want.stills.iter().filter(|(at, _)| at.sample);
    let between: Vec<f64> = mixed.map(|(at, _)| at.t).collect();
    let ctx = &PlanContext {
        between: &between,
        inputs: None,
        ..*ctx
    };
    let mut path = want.path.clone();
    path.push(comp);
    collect_comp_jobs(ctx, nested, want.base, &times, jobs, &mut path, false);
}

fn file_job(ctx: &PlanContext<'_>, want: &Wanted, native: bool) -> Option<CompJob> {
    let (within, layer) = node_of(ctx, &want.path, want.node)?;
    let LayerKind::Footage { item } = layer.kind else {
        return None;
    };
    let (media, probe) = crate::source::effective_media(ctx.doc, ctx.probes, item)?;
    let mut job = CompJob {
        channels: None,
        layer: want.node,
        at: want.base,
        item,
        source: media_source(ctx.doc, item, media),
        source_frame: 0,
        target_width: None,
        natural_w: within.width,
        natural_h: within.height,
        blend: None,
        flow: None,
        temporal: Vec::new(),
        flow_neighbours: Vec::new(),
        slate: true,
        shutter: Vec::new(),
        shutter_flow: None,
        cuts: Vec::new(),
    };
    if probe.slates() {
        return Some(job);
    }
    let (fps, width, height, frames) = probe.video()?;
    let pick = |t: f64, mixed: bool| lumit_core::pixels::frame_pick(t, fps, frames, mixed, None);
    (job.slate, job.natural_w, job.natural_h) = (false, width, height);
    let shown = ctx.quality.target_width(width).filter(|_| !native);
    job.target_width = fit_texture(shown, width, height);
    (job.source_frame, job.blend) = pick(want.base, false);
    let dt = 1.0 / within.frame_rate.fps().max(1.0);
    for (at, shown) in &want.stills {
        let offset = moment_offset(at.t, want.base, dt);
        let filed = |o: f64| o.to_bits() == offset.to_bits();
        if job.shutter.iter().any(|s| filed(s.offset)) {
            continue;
        }
        let Some(shown) = *shown else {
            job.cuts.push(Cut::Moment(offset, None));
            continue;
        };
        let (source_frame, blend) = pick(shown, at.sample);
        job.shutter.push(ShutterSample {
            offset,
            source_frame,
            blend,
        });
    }
    Some(job)
}

#[derive(Default)]
pub(super) struct Hosted {
    pub(super) own: Vec<Moment>,
    pub(super) between: Vec<f64>,
}

fn asked(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    (at, t): (&Moment, f64),
) -> Vec<HostMoment> {
    demands::host_moments(docs(ctx), comp, clocks, layer, at, t)
}

pub(super) fn hosted(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    (at, t): (impl Iterator<Item = Moment>, f64),
) -> Hosted {
    let mut out = Hosted::default();
    for at in at {
        for host in asked(ctx, comp, clocks, layer, (&at, t)) {
            if host.nth == 0 {
                out.own.push(host.moment);
            }
            if host.at.sample && host.nth == 0 {
                out.between.push(host.moment.time);
            }
        }
    }
    out
}

pub(super) fn read_elsewhen(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    layer: &Layer,
    (t, moments): (f64, &[f64]),
    between: &mut Vec<f64>,
) -> Vec<(Uuid, Moment)> {
    let mut out = Vec::new();
    for at in std::iter::once(t).chain(moments.iter().copied()) {
        for host in asked(ctx, comp, clocks, layer, (&Moment::plain(at), t)) {
            let row = |e: &EffectInstance| {
                let (_, graph) = lumit_core::comp_graph::time::applied(ctx.doc, e)?;
                let picture = lumit_core::comp_graph::InputKind::Picture;
                let mut rows = graph.inputs().filter(|i| i.kind == picture);
                e.layer_ref(&rows.nth(host.nth)?.id)
            };
            let on = layer.effects.iter().find(|e| e.id == host.effect);
            let Some(read) = on.filter(|_| host.nth > 0).and_then(row) else {
                continue;
            };
            if host.at.sample {
                between.push(host.moment.time);
            }
            out.push((read, host.moment));
        }
    }
    out
}

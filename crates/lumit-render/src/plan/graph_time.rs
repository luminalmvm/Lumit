use lumit_core::comp_graph::demands::{self, Docs, HostMoment, Visit};
use lumit_core::comp_graph::time::{measures_motion, At, Clock};
use lumit_core::comp_graph::{read_layer, CompGraph, GraphNode};
use lumit_core::fx::moments::own_moments_at;
use lumit_core::fx::temporal::{effect_time_on, shutter::Open};
use lumit_core::group::retime::{GroupClocks, Moment};
use lumit_core::group::LayerGroup;
use lumit_core::model::{Composition, EffectInstance, EffectValue, Layer, LayerKind};
use uuid::Uuid;

use super::moments::{has, mixes};
use super::{
    collect_comp_jobs, fit_texture, media_source, moment_offset, nested_graph_jobs, PlanContext,
};
use crate::decode::{CompJob, Cut, ShutterSample};

pub(super) type Values = Vec<(String, EffectValue)>;

#[derive(Clone, Copy)]
pub(super) struct Host<'a> {
    pub(super) comp: &'a Composition,
    pub(super) layer: Option<&'a Layer>,
    pub(super) t: f64,
    pub(super) between: &'a [f64],
    pub(super) ahead: &'a [Moment],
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
                ahead: &[],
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
    (values, fed): (&dyn Fn(f64) -> Values, bool),
    clock: Clock,
    (t, moments): (f64, &[f64]),
    jobs: &mut Vec<CompJob>,
    visited: &[Uuid],
) {
    let mut roots = vec![At::new(t, t).sampled(has(ctx.between, t))];
    for &m in moments {
        let ahead = ctx.ahead.contains(&Moment::plain(m));
        let at = At::new(m, t).sampled(has(ctx.between, m)).measured(ahead);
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
                let Some(nested) = ctx
                    .doc
                    .comp(id)
                    .filter(|c| !lumit_core::nesting::stops(&visit.path, &c.id))
                else {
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
                let shown = shown.map(|(t, _)| t);
                let still = visit.at.still().then_some((visit.at, shown));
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
    let measured = want.stills.iter().filter(|(at, _)| at.measured);
    let ahead: Vec<Moment> = measured.map(|(at, _)| Moment::plain(at.t)).collect();
    let ctx = &PlanContext {
        between: &between,
        ahead: &ahead,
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
        needs_host: false,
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
        share: 1.0,
        slate: true,
        shutter: Vec::new(),
        shutter_flow: None,
        cuts: Vec::new(),
    };
    if probe.slates() {
        (job.natural_w, job.natural_h) = probe.slate_size(within);
        return Some(job);
    }
    let (fps, width, height, frames) = probe.video()?;
    let pick = |t: f64, mixed: bool| lumit_core::pixels::frame_pick(t, fps, frames, mixed, None);
    (job.slate, job.natural_w, job.natural_h) = (false, width, height);
    let shown = ctx.quality.target_width(width).filter(|_| !native);
    job.target_width = fit_texture(shown, width, height);
    (job.source_frame, job.blend) = pick(want.base, false);
    let dt = within.frame_seconds();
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
        let (source_frame, blend) = match at.measured && !at.sample {
            true => super::ahead::between(want.base, shown, (fps, frames)),
            false => pick(shown, at.sample),
        };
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
    pub(super) tagged: Tagged,
}

#[derive(Clone, Default)]
pub(super) struct Tagged {
    pub(super) between: Vec<f64>,
    pub(super) ahead: Vec<Moment>,
}

impl Tagged {
    fn add(&mut self, host: &HostMoment) {
        if host.at.sample {
            self.between.push(host.moment.time);
        } else if host.at.measured {
            self.ahead.push(host.moment);
        }
    }

    pub(super) fn extend(&mut self, more: Self) {
        self.between.extend(more.between);
        self.ahead.extend(more.ahead);
    }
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
                out.tagged.add(&host);
                out.own.push(host.moment);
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
    tagged: &mut Tagged,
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
            tagged.add(&host);
            out.push((read, host.moment));
        }
    }
    out
}

pub(super) fn under_adjustments(
    ctx: &PlanContext<'_>,
    comp: &Composition,
    clocks: &GroupClocks<'_>,
    t: f64,
    (stepped, opened): (&[f64], &[Vec<Open>]),
    (into, tagged): (&mut [Vec<Moment>], &mut Tagged),
) {
    let mut add = |at: usize, moment: Moment| {
        if !into[at].contains(&moment) {
            into[at].push(moment);
        }
    };
    for (idx, layer) in comp.layers.iter().enumerate() {
        let open = opened[idx].iter().map(|open| open.time);
        let times = std::iter::once(stepped[idx]).chain(open);
        let times: Vec<f64> = times.filter(|at| *at != t).collect();
        if times.is_empty() || !layer.switches.visible || layer.audio_only {
            continue;
        }
        let at = times.iter().copied().map(Moment::plain);
        let hosted = hosted(ctx, comp, clocks, layer, (at, t));
        tagged.extend(hosted.tagged);
        let graphs = |e: &EffectInstance| lumit_core::comp_graph::time::applied(ctx.doc, e);
        if !layer.is_adjustment() && layer.effects.iter().any(|e| graphs(e).is_some()) {
            for at in times.iter().copied().map(Moment::plain) {
                own_moments_at(ctx.doc, comp, clocks, layer, &at, t)
                    .into_iter()
                    .for_each(|moment| add(idx, moment));
            }
        }
        let shows = match layer.is_adjustment() {
            true => idx + 1..comp.layers.len(),
            false => idx..idx + 1,
        };
        for moment in hosted.own {
            shows.clone().for_each(|at| add(at, moment));
        }
        for (id, moment) in read_elsewhen(ctx, comp, clocks, layer, (t, &times), tagged) {
            if let Some(at) = comp.layers.iter().position(|l| l.id == id) {
                add(at, moment);
            }
        }
    }
}

pub(super) struct Hosts<'a> {
    pub(super) comp: &'a Composition,
    pub(super) clocks: &'a GroupClocks<'a>,
    pub(super) t: f64,
    pub(super) stepped: &'a [f64],
    pub(super) opened: &'a [Vec<Open>],
    pub(super) moments: &'a [Vec<Moment>],
}

impl Hosts<'_> {
    pub(super) fn on_layer(
        &self,
        ctx: &PlanContext<'_>,
        (idx, layer): (usize, &Layer),
        e: &EffectInstance,
        lt: f64,
        jobs: &mut Vec<CompJob>,
        visited: &mut Vec<Uuid>,
    ) {
        let clocks = self.clocks;
        let on = |at: &Moment| clocks.local_time_at(layer, at);
        let open = self.opened[idx].iter().map(|open| open.local);
        let mixed = self.moments[idx].iter().filter(|m| mixes(ctx.between, m));
        let smooth = self.opened[idx].iter().filter(|open| !open.held);
        let smooth = smooth.map(|open| open.local);
        let between: Vec<f64> = mixed.map(on).chain(smooth).collect();
        let measured = self.moments[idx].iter().filter(|m| ctx.ahead.contains(m));
        let ahead: Vec<Moment> = measured.map(on).map(Moment::plain).collect();
        let held = |at: f64| effect_time_on(layer, at);
        let from = held(clocks.local_time(layer, ctx.filed.unwrap_or(self.t)));
        let stepped = clocks.local_time(layer, self.stepped[idx]);
        let moments = self.moments[idx].iter().map(on);
        let times = moments.chain(open).chain([lt, stepped]);
        let steps = |at: &f64| Some(held(*at)).filter(|held| (held - at).abs() > 1e-9);
        let times = times.flat_map(|at| [Some(at), steps(&at)]).flatten();
        let times: Vec<f64> = times.filter(|at| *at != from).collect();
        let host = Host {
            comp: self.comp,
            layer: Some(layer),
            t: self.t,
            between: &between,
            ahead: &ahead,
        };
        nested_graph_jobs(ctx, &host, e, from, &times, jobs, visited);
    }

    pub(super) fn on_group(
        &self,
        ctx: &PlanContext<'_>,
        group: &LayerGroup,
        jobs: &mut Vec<CompJob>,
        visited: &mut Vec<Uuid>,
    ) {
        let from = ctx.filed.unwrap_or(self.t);
        let layers = self.comp.layers.iter().enumerate();
        let members: Vec<usize> = layers
            .filter(|(_, l)| group.members.contains(&l.id))
            .map(|(idx, _)| idx)
            .collect();
        let times = members.iter().flat_map(|&idx| {
            let open = self.opened[idx].iter().map(|open| open.time);
            let moments = self.moments[idx].iter().map(|at| at.time);
            let drawn = [self.t, self.stepped[idx]].into_iter();
            drawn.chain(open).chain(moments)
        });
        let times: Vec<f64> = times.filter(|at| *at != from).collect();
        let smooth = members.iter().flat_map(|&idx| &self.opened[idx]);
        let smooth = smooth.filter(|open| !open.held).map(|open| open.time);
        let between: Vec<f64> = smooth.chain(ctx.between.iter().copied()).collect();
        let host = Host {
            comp: self.comp,
            layer: None,
            t: self.t,
            between: &between,
            ahead: ctx.ahead,
        };
        for e in &group.effects {
            nested_graph_jobs(ctx, &host, e, from, &times, jobs, visited);
        }
    }
}

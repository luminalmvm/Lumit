use super::{
    composite_scale, CompJob, Composition, DecodePool, Document, HeadlessRenderer, LayerKind,
    Present, Quality,
};
use lumit_core::fx::catalogue::BUILTIN_DEFS;
use lumit_core::model::{EffectInstance, EffectNamespace, EffectValue, Layer};
use lumit_core::sequence::{shown_at, ClipSource, Shown};
use lumit_gpu::composite::{scaled_size, Compositor};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

fn plain(doc: &Document, effects: &[EffectInstance]) -> bool {
    let from_the_picture = |e: &EffectInstance| {
        let known = BUILTIN_DEFS.get(&e.effect.match_name);
        e.effect.namespace == EffectNamespace::Builtin
            && known.is_some_and(|def| {
                def.schema().traits.temporal == [0] && !def.wants_own_moments(e, Uuid::nil())
            })
            && e.effect.match_name != lumit_core::roto::ROTO_BRUSH
            && e.effect.match_name != lumit_core::comp_graph::NODE_GRAPH
            && lumit_core::planes::task_of(e).is_none()
            && !lumit_core::fx::effects::grade_group::is_reference(e)
            && !e
                .params
                .iter()
                .any(|p| matches!(p.value, EffectValue::Layer(Some(_))))
    };
    effects.iter().filter(|e| e.enabled).all(from_the_picture)
        && lumit_core::fx::follow::stack_split(doc, effects).is_none()
}

fn supported(doc: &Document, layer: &Layer, item: Uuid, t: f64) -> bool {
    let shows = match &layer.kind {
        LayerKind::Footage { item: own } => *own == item,
        LayerKind::Sequence { clips } => {
            let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
            match shown_at(clips, lt) {
                Shown::One { clip, gain } => {
                    clip.source == ClipSource::Footage(item)
                        && gain == 1.0
                        && clip.inputs.is_none()
                        && clip.grade_versions.is_none()
                        && plain(doc, &clip.effects)
                }
                _ => false,
            }
        }
        _ => false,
    };
    shows
        && layer.switches.visible
        && !layer.switches.guide
        && !layer.audio_only
        && !layer.adjustment
        && layer.styles.is_empty()
        && layer.paint.is_empty()
        && layer.masks.is_empty()
        && layer.puppet.is_none()
        && crate::puppet::previewing(layer.id).is_none()
        && layer.graph == Default::default()
        && layer.grade_versions.is_none()
        && plain(doc, &layer.effects)
}

fn builds_below_again(doc: &Document, comp: &Composition, layer: &Layer, t: f64) -> bool {
    use lumit_core::fx::{moments, temporal};
    if !layer.is_adjustment() || !layer.switches.visible {
        return false;
    }
    let lt = lumit_core::time::layer_time(t, layer.start_offset.0);
    let seen = &*lumit_core::grade::groups::seen_at(doc, layer, lt);
    let _on = lumit_core::expression::OnLayer::of(seen, lt);
    let (fx, on) = (&seen.effects, seen.switches.fx);
    let markers = lumit_core::fx::markers::MarkerContext::for_layer(comp, seen);
    temporal::stack_posterize(fx, on, lt).is_some()
        || temporal::stack_accumulation_mb(fx, on, lt).is_some()
        || temporal::stack_is_temporal(fx, on)
        || moments::stack_own_moments(seen.id, fx, on, lt, &markers).is_some()
        || lumit_core::fx::effects::film_strip::on(seen)
}

fn read_by_others(comp: &Composition, t: f64) -> HashSet<Uuid> {
    let mut read: HashSet<Uuid> = [comp.environment_source(t), comp.environment_backdrop(t)]
        .into_iter()
        .flatten()
        .collect();
    let named = |e: &EffectInstance| {
        let layers = e.params.iter().filter_map(|p| match p.value {
            EffectValue::Layer(id) => id,
            _ => None,
        });
        layers.collect::<Vec<_>>()
    };
    for layer in &comp.layers {
        read.extend(layer.matte.map(|m| m.layer));
        read.extend(lumit_core::model_material::and_effects(layer).flat_map(named));
        if let LayerKind::Sequence { clips } = &layer.kind {
            read.extend(clips.iter().flat_map(|c| &c.effects).flat_map(named));
        }
    }
    read
}

impl HeadlessRenderer {
    fn paints(&self, job: &CompJob) -> bool {
        match (&job.blend, &job.flow) {
            (None, _) => true,
            (Some(_), Some(flow)) => {
                flow.engine == lumit_core::retime::FlowEngineChoice::Dis
                    && lumit_flow::FlowEngine::takes_video(
                        job.target_width.unwrap_or(job.natural_w),
                    )
                    && self.pool.paints_video(job.item)
            }
            _ => false,
        }
    }

    pub(super) fn video_layers(
        &self,
        doc: &Document,
        comp: &Composition,
        t: f64,
        jobs: &[CompJob],
        quality: Quality,
        present: Present,
    ) -> HashSet<Uuid> {
        let none = HashSet::new();
        #[cfg(test)]
        if self.pool.skip_video() {
            return none;
        }
        let (w, h) = (comp.width, comp.height);
        let (tw, th) = scaled_size(w, h, composite_scale(quality));
        let side = lumit_core::largest_picture::side();
        if jobs.is_empty()
            || comp.graph.is_some()
            || !comp.groups.is_empty()
            || comp.blending != Default::default()
            || !matches!(present, Present::Rgba8 | Present::Bgra8)
            || self.region_px(w, h).is_some()
            || self.ground.is_some()
            || self.colour.loaded().is_some()
            || crate::build::outlines_only()
            || crate::nearest::active()
            || crate::cancel::requested()
            || [tw, th].iter().any(|&n| n == 0 || n > side)
        {
            return none;
        }
        let mut asked: HashMap<Uuid, usize> = HashMap::new();
        for job in jobs {
            *asked.entry(job.layer).or_default() += 1;
        }
        let held = lumit_core::fx::temporal::posterize_sample_times(
            comp,
            &lumit_core::group::retime::GroupClocks::default(),
            t,
        );
        let layers: HashMap<Uuid, &Layer> = comp
            .layers
            .iter()
            .zip(held)
            .filter(|(_, at)| at.time == t)
            .map(|(l, _)| (l.id, l))
            .collect();
        let fits = |job: &&CompJob| {
            !job.slate
                && job.channels.is_none()
                && self.paints(job)
                && job.temporal.is_empty()
                && job.flow_neighbours.is_empty()
                && job.shutter.is_empty()
                && job.cuts.is_empty()
                && job.source.sequence_fps.is_none()
                && job.source.interpret.is_plain()
                && !lumit_media::reads_own(&job.source)
                && [job.natural_w, job.natural_h]
                    .iter()
                    .all(|&n| n > 0 && n <= side)
                && asked.get(&job.layer) == Some(&1)
                && layers.get(&job.layer).is_some_and(|l| {
                    supported(doc, l, job.item, t)
                        && crate::colour::item_colour_space(doc, job.item).is_none()
                })
        };
        let mut found: HashSet<Uuid> = jobs.iter().filter(fits).map(|j| j.layer).collect();
        if !found.is_empty() {
            let mut read = read_by_others(comp, t);
            let mut layers = comp.layers.iter();
            if layers.any(|l| builds_below_again(doc, comp, l, t)) {
                read.extend(layers.map(|l| l.id));
            }
            found.retain(|id| !read.contains(id));
        }
        let shared: HashSet<Uuid> = jobs
            .iter()
            .filter(|job| !found.contains(&job.layer))
            .flat_map(|job| std::iter::once(job).chain(crate::overlap::under(job)))
            .map(|job| job.item)
            .collect();
        for job in jobs.iter().filter(|job| shared.contains(&job.item)) {
            found.remove(&job.layer);
        }
        found
    }
}

pub(super) struct Batch<'a> {
    ctx: &'a lumit_gpu::GpuContext,
    compositor: &'a Compositor,
    pub(super) sources: crate::build::walk::Sources,
    framed: bool,
    held: Vec<Arc<lumit_budget::Reservation>>,
}

impl<'a> Batch<'a> {
    pub(super) fn start(
        ctx: &'a lumit_gpu::GpuContext,
        compositor: &'a Compositor,
        pool: &mut DecodePool,
        (jobs, raw): (&[CompJob], &HashSet<Uuid>),
        comp: &Composition,
        scale: f32,
        samples: u32,
    ) -> Option<Self> {
        let framed = comp
            .layers
            .iter()
            .all(|l| raw.contains(&l.id) || !l.switches.visible);
        if framed {
            let (tw, th) = scaled_size(comp.width, comp.height, scale);
            let one = lumit_gpu::texture_bytes(ctx.working(), tw, th);
            ctx.try_begin_frame(one.saturating_mul(6 + u64::from(samples)))
                .ok()?;
        }
        let mut batch = Self {
            ctx,
            compositor,
            sources: Default::default(),
            framed,
            held: Vec::new(),
        };
        pool.begin_video(jobs, raw);
        ctx.in_one_go(|| {
            for job in jobs.iter().filter(|job| raw.contains(&job.layer)) {
                if crate::cancel::requested() {
                    break;
                }
                let Some((src, held)) = pool.video_source(ctx, job) else {
                    break;
                };
                batch.held.push(held);
                let natural = (job.natural_w, job.natural_h);
                batch
                    .sources
                    .insert(job.layer, (src, job.source_key(), natural));
            }
        });
        if batch.sources.len() != raw.len() {
            batch.sources.clear();
        }
        Some(batch)
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        if self.framed {
            self.ctx.end_frame();
            self.compositor.drop_unreserved();
        }
    }
}

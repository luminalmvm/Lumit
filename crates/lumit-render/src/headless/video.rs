use super::{
    composite_scale, CompJob, Composition, DecodePool, Document, HeadlessRenderer, LayerKind,
    Present, Quality,
};
use lumit_gpu::composite::{scaled_size, Compositor};
use std::sync::Arc;

fn supported(layer: &lumit_core::model::Layer) -> bool {
    matches!(layer.kind, LayerKind::Footage { .. })
        && !layer.switches.three_d
        && !layer.switches.guide
        && !layer.audio_only
        && !layer.adjustment
        && layer.parent.is_none()
        && layer.matte.is_none()
        && layer.styles.is_empty()
        && layer.paint.is_empty()
        && layer.masks.is_empty()
        && layer.puppet.is_none()
        && layer.graph == Default::default()
        && layer.grade_versions.is_none()
        && layer.effects.iter().all(|e| {
            matches!(
                e.effect.match_name.as_str(),
                "blur"
                    | "contrast"
                    | "curves"
                    | "exposure"
                    | "invert"
                    | "levels"
                    | "offset"
                    | "tint"
            ) && !e
                .params
                .iter()
                .any(|p| matches!(p.value, lumit_core::model::EffectValue::Layer(Some(_))))
        })
}

impl HeadlessRenderer {
    pub(super) fn video_ready(
        &self,
        doc: &Document,
        comp: &Composition,
        jobs: &[CompJob],
        quality: Quality,
        present: Present,
    ) -> bool {
        #[cfg(test)]
        if self.pool.skip_video() {
            return false;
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
            || comp
                .layers
                .iter()
                .any(|l| !supported(l) || (comp.motion_blur.enabled && l.switches.motion_blur))
        {
            return false;
        }
        let mut layers: std::collections::HashMap<_, _> =
            comp.layers.iter().map(|l| (l.id, l)).collect();
        jobs.iter().all(|job| {
            !job.slate
                && job.channels.is_none()
                && job.blend.is_none()
                && job.flow.is_none()
                && job.temporal.is_empty()
                && job.flow_neighbours.is_empty()
                && job.shutter.is_empty()
                && job.cuts.is_empty()
                && job.target_width.is_none_or(|w| w >= job.natural_w)
                && job.source.sequence_fps.is_none()
                && job.source.interpret.is_plain()
                && !lumit_media::reads_own(&job.source)
                && [tw, th, job.natural_w, job.natural_h]
                    .iter()
                    .all(|&n| n > 0 && n <= side)
                && layers.remove(&job.layer).is_some_and(|l| {
                    l.switches.visible
                        && matches!(l.kind, LayerKind::Footage {item} if item == job.item)
                        && crate::colour::footage_colour_space(doc, &l.kind).is_none()
                })
        })
    }
}

pub(super) struct Batch<'a> {
    ctx: &'a lumit_gpu::GpuContext,
    compositor: &'a Compositor,
    pub(super) sources: crate::build::walk::Sources,
    held: Vec<Arc<lumit_budget::Reservation>>,
}

impl<'a> Batch<'a> {
    pub(super) fn start(
        ctx: &'a lumit_gpu::GpuContext,
        compositor: &'a Compositor,
        pool: &mut DecodePool,
        jobs: &[CompJob],
        comp: &Composition,
        scale: f32,
        samples: u32,
    ) -> Option<Self> {
        let (tw, th) = scaled_size(comp.width, comp.height, scale);
        let one = lumit_gpu::texture_bytes(ctx.working(), tw, th);
        ctx.try_begin_frame(one.saturating_mul(6 + u64::from(samples)))
            .ok()?;
        let mut batch = Self {
            ctx,
            compositor,
            sources: Default::default(),
            held: Vec::new(),
        };
        pool.begin_video(jobs);
        for job in jobs {
            if crate::cancel::requested() {
                break;
            }
            let Some((src, held)) = pool.video_source(ctx, job) else {
                break;
            };
            batch.held.push(held);
            batch.sources.insert(job.layer, (src, job.source_key()));
        }
        if batch.sources.len() != jobs.len() {
            batch.sources.clear();
        }
        Some(batch)
    }
}

impl Drop for Batch<'_> {
    fn drop(&mut self) {
        self.ctx.end_frame();
        self.compositor.drop_unreserved();
    }
}

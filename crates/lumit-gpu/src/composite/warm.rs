use super::Compositor;
use crate::{fx::FxEngine, mesh::MeshFx, GpuContext};

impl Compositor {
    pub(crate) fn prepare_builtin_pipelines(
        &self,
        ctx: &GpuContext,
        fx: &FxEngine,
        checkpoint: &impl Fn() -> bool,
    ) -> bool {
        use wgpu::CompareFunction::{Equal, Less};
        for samples in [1, 2, 4, 8] {
            if !checkpoint() {
                return false;
            }
            if ctx.sample_count(samples) == samples {
                self.pipelines(ctx, samples, None);
            }
            if ctx.cut_sample_count(ctx.sample_count(samples)).max(1) == samples {
                self.pipelines(ctx, samples, Some(Less));
                self.join_set(ctx, samples);
                self.pipelines(ctx, samples, Some(Equal));
                if !MeshFx::prepare_pipelines(ctx, &fx.mesh, samples, checkpoint) {
                    return false;
                }
            }
        }
        let _ = &*self.pipeline_add_f32;
        let _ = &*self.pipeline_accum_copy;
        true
    }
}

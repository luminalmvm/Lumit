use super::{Compositor, PipelineSet};
use crate::GpuContext;
#[cfg(any(
    target_os = "macos",
    all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
))]
use crate::{fx::FxEngine, mesh::MeshFx};

impl Compositor {
    /// The pipeline set for `samples`, building and keeping it on first use.
    ///
    /// A poisoned lock cannot happen (nothing here panics while holding it) but
    /// must not panic if it somehow did, so the fallback is to build a set and
    /// not cache it: a slower frame, never a dead engine
    /// (docs/14-ENGINEERING-RULES.md — no panics in engine crates).
    pub(super) fn pipelines(
        &self,
        ctx: &GpuContext,
        samples: u32,
        cut: Option<wgpu::CompareFunction>,
    ) -> std::sync::Arc<PipelineSet> {
        self.pipelines_in(ctx, samples, ctx.working(), cut)
    }

    pub(super) fn pipelines_in(
        &self,
        ctx: &GpuContext,
        samples: u32,
        format: wgpu::TextureFormat,
        cut: Option<wgpu::CompareFunction>,
    ) -> std::sync::Arc<PipelineSet> {
        let same = crate::same_read::asked();
        let key = (samples, format, cut, same);
        let build = || {
            std::sync::Arc::new(Self::build_set(
                &ctx.device,
                if same {
                    self.same_read_shader
                        .get_or_init(|| Self::layer_shader(ctx))
                } else {
                    &self.shader
                },
                &self.pipeline_layout,
                samples,
                format,
                cut,
                "fs_layer",
            ))
        };
        if let Some(pipeline) = self
            .pipelines
            .lock()
            .ok()
            .and_then(|map| map.get(&key).cloned())
        {
            return pipeline;
        }
        let built = build();
        self.pipelines.lock().map_or_else(
            |_| built.clone(),
            |mut map| std::sync::Arc::clone(map.entry(key).or_insert_with(|| built.clone())),
        )
    }

    #[cfg(any(
        target_os = "macos",
        all(feature = "desktop-vulkan", any(windows, target_os = "linux"))
    ))]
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
                let _asked = crate::same_read::ask(true);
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
        let _ = &**self.accum_copy(ctx);
        true
    }
}

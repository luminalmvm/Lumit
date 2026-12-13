use super::Compositor;
use crate::{fx::FxEngine, mesh::MeshFx, GpuContext};
use std::sync::{atomic::Ordering, Arc};

impl Compositor {
    pub fn warm_models(self: &Arc<Self>, ctx: &GpuContext, fx: &FxEngine, samples: u32) {
        use wgpu::CompareFunction::{Equal, Less};
        let samples = ctx.cut_sample_count(ctx.sample_count(samples)).max(1);
        let key = (samples, ctx.working(), Some(Equal));
        if self
            .pipelines
            .lock()
            .is_ok_and(|map| map.contains_key(&key))
            || self.warming_models.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let comp = Arc::clone(self);
        let ctx = ctx.clone_handle();
        let mesh = Arc::clone(&fx.mesh);
        let started = std::thread::Builder::new()
            .name("lumit-warm-models".into())
            .spawn(move || {
                MeshFx::prepare(&ctx, &mesh, samples);
                comp.pipelines(&ctx, samples, None);
                comp.pipelines(&ctx, samples, Some(Less));
                comp.join_set(&ctx, samples);
                comp.pipelines(&ctx, samples, Some(Equal));
                comp.warming_models.store(false, Ordering::Release);
            });
        if started.is_err() {
            self.warming_models.store(false, Ordering::Release);
        }
    }
}

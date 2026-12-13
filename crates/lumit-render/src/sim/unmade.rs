use lumit_gpu::GpuContext;
use uuid::Uuid;

pub(crate) fn refused(ctx: &GpuContext, effect: Uuid, pipeline: &wgpu::ComputePipeline) -> bool {
    let Some(why) = lumit_gpu::fx::phys_pipes::broken(pipeline) else {
        if crate::gpufx::ofx::error_of(effect).is_some() {
            crate::gpufx::ofx::note(effect, None);
        }
        return false;
    };
    crate::gpufx::ofx::note(effect, Some(why.clone()));
    ctx.refuse_unmade(why);
    true
}

pub(crate) fn made(
    ctx: &GpuContext,
    effect: Uuid,
    pipeline: Option<wgpu::ComputePipeline>,
) -> Option<wgpu::ComputePipeline> {
    pipeline.filter(|p| !refused(ctx, effect, p))
}

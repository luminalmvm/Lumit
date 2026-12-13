use wgpu::{ComputePipeline, ComputePipelineDescriptor, RenderPipeline, RenderPipelineDescriptor};

pub trait DevicePipelines {
    fn cached_compute_pipeline(&self, desc: &ComputePipelineDescriptor<'_>) -> ComputePipeline;
    fn cached_render_pipeline(&self, desc: &RenderPipelineDescriptor<'_>) -> RenderPipeline;
}

impl DevicePipelines for wgpu::Device {
    fn cached_compute_pipeline(&self, desc: &ComputePipelineDescriptor<'_>) -> ComputePipeline {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if desc.cache.is_none() {
            if let Some(session) = desktop::for_device(self) {
                if let Some(cache) = session.cache() {
                    let pipeline = self.create_compute_pipeline(&ComputePipelineDescriptor {
                        cache: Some(cache),
                        ..desc.clone()
                    });
                    session.changed();
                    return pipeline;
                }
            }
        }
        self.create_compute_pipeline(desc)
    }

    fn cached_render_pipeline(&self, desc: &RenderPipelineDescriptor<'_>) -> RenderPipeline {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        if desc.cache.is_none() {
            if let Some(session) = desktop::for_device(self) {
                if let Some(cache) = session.cache() {
                    let pipeline = self.create_render_pipeline(&RenderPipelineDescriptor {
                        cache: Some(cache),
                        ..desc.clone()
                    });
                    session.changed();
                    return pipeline;
                }
            }
        }
        self.create_render_pipeline(desc)
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub(crate) mod desktop;

pub struct Foreground {
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    session: Option<std::sync::Arc<desktop::Session>>,
}

pub fn foreground(device: &wgpu::Device) -> Foreground {
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    let session = desktop::for_device(device).inspect(|session| session.enter_foreground());
    #[cfg(not(all(feature = "desktop-vulkan", any(windows, target_os = "linux"))))]
    let _ = device;
    Foreground {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        session,
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
impl Drop for Foreground {
    fn drop(&mut self) {
        if let Some(session) = &self.session {
            session.leave_foreground();
        }
    }
}

#[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
pub fn background_ready(ctx: &crate::GpuContext, cancelled: impl Fn() -> bool) -> bool {
    desktop::for_device(&ctx.device).is_some_and(|session| {
        let lease = std::sync::Arc::downgrade(&session);
        drop(session);
        desktop::wait_for_background(&lease, ctx, cancelled)
    })
}

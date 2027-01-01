use super::HeadlessRenderer;
use lumit_gpu::engines::SharedGpu;

pub struct Engines {
    pub(super) gpu: SharedGpu,
    #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
    pub(super) video: crate::vulkan_sources::VideoDevice,
}

impl From<SharedGpu> for Engines {
    fn from(gpu: SharedGpu) -> Self {
        Self {
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            video: crate::vulkan_sources::VideoDevice::open(&gpu.ctx),
            gpu,
        }
    }
}

impl Engines {
    pub fn warm() -> Result<Self, lumit_gpu::GpuError> {
        let engines = SharedGpu::build()?;
        engines.prepare_builtins();
        Ok(engines.into())
    }

    /// Wait for the card to finish with everything the last project dropped.
    pub fn settle(&self) {
        self.gpu.ctx.settle();
    }

    pub fn rest(&self) {
        self.gpu.ctx.rest();
    }
}

impl HeadlessRenderer {
    pub fn new() -> Result<Self, String> {
        let gpu = SharedGpu::build().map_err(|e| e.to_string())?;
        Ok(Self::from_engines(gpu.into()))
    }

    #[must_use]
    pub fn reusing(engines: Engines) -> Self {
        engines.gpu.reset();
        let mut renderer = Self::from_engines(engines);
        renderer.rest_owed = true;
        renderer
    }

    pub fn rest_once(&mut self) {
        if std::mem::take(&mut self.rest_owed) {
            self.gpu.rest();
        }
    }

    #[must_use]
    pub fn into_engines(self) -> Option<Engines> {
        let mut parts = self.parts?;
        if let Some(effects) = std::sync::Arc::get_mut(&mut parts.fx) {
            effects.drop_project_textures();
        }
        for fx in parts.fx.initialised() {
            crate::gpufx_phys::let_go(fx);
            crate::gpufx_timewarp::let_go(fx);
            lumit_gpu::fx::denoise::DenoiseKernels::let_go(fx);
            lumit_gpu::fx::clone_deformer::CloneDeformerKernels::let_go(fx);
        }
        crate::sim::start_again(&self.gpu);
        parts.compositor.drop_attachment(&self.gpu);
        parts.colour.drop_pack_room();
        Some(Engines {
            gpu: SharedGpu {
                ctx: self.gpu,
                colour: parts.colour,
                compositor: parts.compositor,
                fx: parts.fx,
                scope: self.scope,
            },
            #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
            video: self.video_sources.park(),
        })
    }
}

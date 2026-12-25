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
}

impl HeadlessRenderer {
    pub fn new() -> Result<Self, String> {
        let gpu = SharedGpu::build().map_err(|e| e.to_string())?;
        Ok(Self::from_engines(gpu.into()))
    }

    #[must_use]
    pub fn reusing(engines: Engines) -> Self {
        engines.gpu.reset();
        Self::from_engines(engines)
    }

    #[must_use]
    pub fn into_engines(self) -> Option<Engines> {
        let mut parts = self.parts?;
        if let Some(effects) = std::sync::Arc::get_mut(&mut parts.fx) {
            effects.drop_project_textures();
        }
        parts.compositor.drop_attachment(&self.gpu);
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

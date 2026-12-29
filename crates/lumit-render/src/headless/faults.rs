//! Telling a frame the card drew from one it could not.

use super::HeadlessRenderer;
use lumit_gpu::device::Fault;

impl HeadlessRenderer {
    /// Watch what the card refuses, until [`Self::faults`]. See
    /// [`lumit_gpu::GpuContext::watch_faults`].
    pub fn watch_faults(&self) {
        self.gpu.watch_faults();
    }

    /// The first thing that went wrong since [`Self::watch_faults`], if
    /// anything did. A lost device is struck against what was running, as
    /// the render worker does.
    #[must_use]
    pub fn faults(&self) -> Option<Fault> {
        let fault = self.gpu.faults();
        if fault.is_some() {
            let _ = self.device_lost();
        }
        fault
    }

    pub(super) fn whole<T>(
        &mut self,
        draw: impl Fn(&mut Self) -> Result<T, String>,
    ) -> Result<T, String> {
        for _ in 0..2 {
            let errors = self.gpu.errors();
            let made = draw(self);
            self.gpu.reclaim();
            if self.device_lost() {
                return Err("the graphics device was lost".into());
            }
            if self.gpu.errors() == errors {
                return made;
            }
            self.start_again();
        }
        Err("the graphics card could not finish the frame".into())
    }

    pub(super) fn let_go_if_starved(&mut self) -> bool {
        let starved = self.gpu.starved();
        let seen = std::mem::replace(&mut self.starved_seen, starved);
        let lost = starved != seen || self.gpu.device_lost();
        if lost {
            self.let_go_of_lost_work();
        }
        lost
    }

    fn let_go_of_lost_work(&mut self) {
        self.pool.forget_flow();
        self.pool.let_go_of_flow();
        self.retained = None;
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        {
            self.video_sources.clear_textures();
            self.pipeline_preparation = None;
        }
        if let Some(parts) = self.parts.as_mut() {
            parts.fx = std::sync::Arc::new(parts.fx.fresh());
            parts.fx_cache.get_mut().clear();
            parts.flow.get_mut().let_go_of_pictures();
            parts.flow.get_mut().let_go_of_flow();
            parts.lut_cache.take();
        }
        self.drop_attachments();
        if let Ok(mut sampled) = crate::gpufx::SAMPLED.lock() {
            if let Some(shelf) = sampled.as_mut() {
                shelf.clear();
            }
        }
        crate::sim::start_again(&self.gpu);
    }

    pub fn start_again(&mut self) {
        self.let_go_of_lost_work();
        self.clear_frame_textures();
        self.settle_gpu();
    }
}

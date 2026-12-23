use super::{Hop, SharedTexture};
use crate::GpuContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[must_use]
pub struct Showing {
    submitted: Option<wgpu::SubmissionIndex>,
    shown: Arc<AtomicBool>,
}

impl Showing {
    #[must_use]
    pub fn done(&self, gpu: &GpuContext) -> bool {
        if !self.shown.load(Ordering::Acquire) && !gpu.device_lost() {
            gpu.forget_finished(gpu.device.poll(wgpu::Maintain::Poll));
        }
        self.shown.load(Ordering::Acquire) || gpu.device_lost()
    }

    pub fn wait(&self, gpu: &GpuContext) {
        if let Some(submitted) = self.submitted.clone().filter(|_| !self.done(gpu)) {
            let wait = wgpu::Maintain::WaitForSubmissionIndex(submitted);
            gpu.forget_finished(gpu.device.poll(wait));
        }
    }
}

impl SharedTexture {
    pub fn show(
        &self,
        gpu: &GpuContext,
        display: &wgpu::Texture,
        then: impl FnOnce() + Send + 'static,
    ) -> Showing {
        let shown = Arc::new(AtomicBool::new(false));
        let submitted = self.copy_to_shared(gpu, display);
        if !matches!(self.hop, Hop::Straight(_)) || gpu.device_lost() {
            self.finish(gpu);
            then();
            shown.store(true, Ordering::Release);
            return Showing {
                submitted: None,
                shown,
            };
        }
        let done = Arc::clone(&shown);
        gpu.queue.on_submitted_work_done(move || {
            then();
            done.store(true, Ordering::Release);
        });
        Showing {
            submitted: Some(submitted),
            shown,
        }
    }
}

use super::{Hop, SharedTexture};
use crate::GpuContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const LOOK_EVERY: Duration = Duration::from_micros(500);
const LOOK_FOR: Duration = Duration::from_secs(2);

type OnItsWay = (wgpu::Device, Arc<AtomicBool>);

fn watch(device: &wgpu::Device, shown: &Arc<AtomicBool>) {
    static WATCHER: OnceLock<Option<Sender<OnItsWay>>> = OnceLock::new();
    let watcher = WATCHER.get_or_init(|| {
        let (sender, pictures) = std::sync::mpsc::channel::<OnItsWay>();
        std::thread::Builder::new()
            .name("lumit-shown".into())
            .spawn(move || {
                for (device, shown) in pictures {
                    let since = Instant::now();
                    while !shown.load(Ordering::Acquire) && since.elapsed() < LOOK_FOR {
                        std::thread::sleep(LOOK_EVERY);
                        device.poll(wgpu::Maintain::Poll);
                    }
                }
            })
            .ok()
            .map(|_| sender)
    });
    if let Some(watcher) = watcher {
        let _ = watcher.send((device.clone(), Arc::clone(shown)));
    }
}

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
            while !self.shown.load(Ordering::Acquire) && !gpu.device_lost() {
                std::thread::yield_now();
            }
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
        watch(&gpu.device, &shown);
        Showing {
            submitted: Some(submitted),
            shown,
        }
    }
}

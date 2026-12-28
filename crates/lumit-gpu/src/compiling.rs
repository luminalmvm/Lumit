/// A pipeline compiling on the thread pool.
///
/// Compiling shaders is nearly all of what building an engine costs and no
/// pipeline waits on another, so an engine starts all of its own first and
/// collects them as it is put together.
pub(crate) struct Compiling<T> {
    done: std::sync::mpsc::Receiver<T>,
    compile: std::sync::Arc<dyn Fn() -> T + Send + Sync>,
}

impl<T: Send + 'static> Compiling<T> {
    pub(crate) fn start(compile: impl Fn() -> T + Send + Sync + 'static) -> Self {
        let compile: std::sync::Arc<dyn Fn() -> T + Send + Sync> = std::sync::Arc::new(compile);
        let (send, done) = std::sync::mpsc::channel();
        let job = std::sync::Arc::clone(&compile);
        // The browser build has no pool to compile on, so `wait` compiles it.
        #[cfg(not(target_arch = "wasm32"))]
        rayon::spawn(move || {
            let _ = send.send(job());
        });
        #[cfg(target_arch = "wasm32")]
        let _ = (send, job);
        Self { done, compile }
    }

    pub(crate) fn try_take(&self) -> Option<T> {
        match self.done.try_recv() {
            Ok(built) => Some(built),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Some((self.compile)()),
        }
    }

    pub(crate) fn wait(self) -> T {
        run_own_jobs_before_blocking();
        self.done.recv().unwrap_or_else(|_| (self.compile)())
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn wait_or(self, _stop: &dyn Fn() -> bool) -> Result<T, Self> {
        Ok(self.wait())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn wait_or(self, stop: &dyn Fn() -> bool) -> Result<T, Self> {
        use std::sync::mpsc::RecvTimeoutError;
        run_own_jobs_before_blocking();
        loop {
            match self.done.recv_timeout(std::time::Duration::from_millis(20)) {
                Ok(made) => return Ok(made),
                Err(RecvTimeoutError::Disconnected) => return Ok((self.compile)()),
                Err(RecvTimeoutError::Timeout) if stop() => return Err(self),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

fn run_own_jobs_before_blocking() {
    #[cfg(not(target_arch = "wasm32"))]
    while rayon::yield_local() == Some(rayon::Yield::Executed) {}
}

use crate::pipeline_cache::DevicePipelines as _;
pub fn kernels<const N: usize>(
    ctx: &crate::GpuContext,
    options: &wgpu::PipelineCompilationOptions<'_>,
    of: [(&str, &wgpu::ShaderModule, &wgpu::PipelineLayout); N],
) -> [wgpu::ComputePipeline; N] {
    use rayon::prelude::*;
    let device = &ctx.device;
    let made = [const { std::sync::OnceLock::new() }; N];
    let make = |k: usize| -> wgpu::ComputePipeline {
        let (entry, module, layout) = of[k];
        made[k]
            .get_or_init(|| {
                device.cached_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(layout),
                    module,
                    entry_point: Some(entry),
                    compilation_options: options.clone(),
                    cache: None,
                })
            })
            .clone()
    };
    (0..N).into_par_iter().for_each(|k| drop(make(k)));
    std::array::from_fn(make)
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[allow(clippy::expect_used)]
mod tests {
    use super::Compiling;

    #[test]
    fn a_compile_that_waits_for_its_own_parts_finishes_on_one_thread() {
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(1)
            .build()
            .expect("pool");
        let whole = pool.install(|| {
            Compiling::start(|| {
                let parts = [1, 2, 3].map(|n| Compiling::start(move || n));
                let last = Compiling::start(|| 4);
                parts.map(Compiling::wait).iter().sum::<i32>()
                    + last.wait_or(&|| false).unwrap_or_default()
            })
        });
        let built = whole.done.recv_timeout(std::time::Duration::from_secs(20));
        assert_eq!(built, Ok(10));
    }
}

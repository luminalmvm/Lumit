use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_gpu::GpuContext;

#[cfg(windows)]
static SHIPPED: AtomicBool = AtomicBool::new(false);

pub fn open() {
    #[cfg(windows)]
    {
        static OPENED: std::sync::Once = std::sync::Once::new();
        OPENED.call_once(|| {
            let shipped = std::env::current_exe().ok().and_then(|exe| {
                let dir = exe.parent()?;
                let lib = dir
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("lib"));
                dir.ancestors()
                    .take(1 + usize::from(lib))
                    .map(|dir| dir.join("data").join("shaders"))
                    .find(|dir| dir.is_dir())
            });
            SHIPPED.store(shipped.is_some(), Ordering::Relaxed);
            let own = lumit_project::cache_dir().map(|dir| dir.join("shaders"));
            wgpu_hal::dx12::fxc_cache::set_dirs(shipped, own);
        });
    }
}

pub(crate) struct Warm(Arc<AtomicBool>);

impl Drop for Warm {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn warm(ctx: &GpuContext) -> Option<Warm> {
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    let started = SHIPPED.load(Ordering::Relaxed) && start(ctx, Arc::clone(&stop));
    #[cfg(not(windows))]
    let started = {
        let _ = ctx;
        false
    };
    started.then(|| Warm(stop))
}

#[cfg(windows)]
fn start(ctx: &GpuContext, stop: Arc<AtomicBool>) -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Relaxed) || RUNNING.swap(true, Ordering::Relaxed) {
        return false;
    }
    let kernels = kernels(ctx);
    let ctx = ctx.clone_handle();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .thread_name(|_| "lumit-warm".into())
        .build();
    let started = pool.map(|pool| {
        std::thread::Builder::new()
            .name("lumit-warm".into())
            .spawn(move || {
                let done = pool.install(move || {
                    let quit = || stop.load(Ordering::Relaxed) || ctx.device_lost();
                    kernels.into_iter().all(|kernel| {
                        let go = !quit();
                        if go {
                            kernel(&quit);
                        }
                        go
                    })
                });
                DONE.fetch_or(done, Ordering::Relaxed);
                RUNNING.store(false, Ordering::Relaxed);
            })
    });
    let ok = matches!(started, Ok(Ok(_)));
    if !ok {
        RUNNING.store(false, Ordering::Relaxed);
    }
    ok
}

pub type Kernel = Box<dyn FnOnce(&dyn Fn() -> bool) + Send>;

#[cfg(windows)]
#[must_use]
pub fn kernels(ctx: &GpuContext) -> Vec<Kernel> {
    let one = |make: fn(&GpuContext)| -> Kernel {
        let ctx = ctx.clone_handle();
        Box::new(move |_| make(&ctx))
    };
    let mut kernels = vec![one(|ctx| {
        drop(lumit_gpu::fx::denoise::DenoiseKernels::new(ctx))
    })];
    kernels.extend(lumit_gpu::fx::lens_kernels().map(one));
    kernels
}

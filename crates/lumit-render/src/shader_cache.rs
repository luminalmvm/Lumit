use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use lumit_gpu::GpuContext;

#[cfg(windows)]
pub fn open() {
    if let Some(dir) = lumit_project::cache_dir() {
        lumit_gpu::device::guard_startup_with(dir.clone());
        lumit_gpu::pipeline_cache::keep_in(dir.join("shaders"));
    }
}

pub(crate) struct Warm(Arc<AtomicBool>);

impl Drop for Warm {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

type Ahead = Vec<Box<dyn FnOnce() + Send>>;

pub(crate) fn warm(ctx: &GpuContext, engine: impl FnOnce() -> Ahead) -> Option<Warm> {
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(windows)]
    let started = ctx.pipeline_cache().is_some() && start(ctx, engine, Arc::clone(&stop));
    #[cfg(not(windows))]
    let started = {
        let _ = (ctx, engine);
        false
    };
    started.then(|| Warm(stop))
}

#[cfg(windows)]
fn start(ctx: &GpuContext, engine: impl FnOnce() -> Ahead, stop: Arc<AtomicBool>) -> bool {
    static DONE: AtomicBool = AtomicBool::new(false);
    static RUNNING: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Relaxed) || RUNNING.swap(true, Ordering::Relaxed) {
        return false;
    }
    let kernels = kernels(ctx, engine());
    let ctx = ctx.clone_handle();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(2)
        .thread_name(|_| "lumit-warm".into())
        .build();
    let started = pool.map(|pool| {
        std::thread::Builder::new()
            .name("lumit-warm".into())
            .spawn(move || {
                let _opening = lumit_gpu::device::opening();
                let done = pool.install(move || {
                    let quit = || {
                        stop.load(Ordering::Relaxed)
                            || ctx.device_lost()
                            || lumit_gpu::device::quitting()
                    };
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

#[cfg(windows)]
type Kernel = Box<dyn FnOnce(&dyn Fn() -> bool) + Send>;

#[cfg(windows)]
fn kernels(ctx: &GpuContext, mut engine: Ahead) -> Vec<Kernel> {
    use lumit_gpu::fx::phys_pipes::{PhysPipes, STEP_BEHAVIOURS};
    use lumit_gpu::fx::{
        phys_draw, phys_flake, phys_floor, phys_grid, phys_lit, phys_map, phys_mirror, phys_points,
        phys_ribbon, phys_trace,
    };
    let words = Arc::new(lumit_core::fx::phys::emit_plan::kernel_words());
    let parts = |parts: u32| -> Kernel {
        let (ctx, words) = (ctx.clone_handle(), Arc::clone(&words));
        Box::new(move |stop| {
            let pipes = PhysPipes::with_trace(&ctx, &words, Some(parts), true);
            if parts == 0 {
                drop(pipes.shaped_emit());
            }
            if pipes.step(parts, stop).is_some() {
                let _ = phys_trace::TracePipe::new(&ctx, &pipes, &words, parts, stop);
            }
        })
    };
    let one = |make: fn(&GpuContext)| -> Kernel {
        let ctx = ctx.clone_handle();
        Box::new(move |_| make(&ctx))
    };
    let mut kernels = vec![one(|ctx| {
        drop(lumit_gpu::fx::denoise::DenoiseKernels::new(ctx))
    })];
    while !engine.is_empty() {
        let few: Ahead = engine.drain(..engine.len().min(8)).collect();
        kernels.push(Box::new(move |_| {
            use rayon::prelude::*;
            few.into_par_iter().for_each(|make| make());
        }));
    }
    kernels.extend(lumit_flow::FlowEngine::kernels_ahead().map(one));
    kernels.extend(lumit_gpu::fx::FxEngine::kernels_of_their_own().map(one));
    kernels.extend(lumit_gpu::fx::lens_kernels().map(one));
    kernels.extend([
        parts(0),
        one(|ctx| drop(phys_draw::DrawPipelines::new(ctx))),
        one(|ctx| drop(phys_map::PhysMap::new(ctx))),
        one(|ctx| drop(phys_points::PhysPoints::new(ctx))),
    ]);
    kernels.extend([1, 2, 4, 8, STEP_BEHAVIOURS].map(parts));
    kernels.extend([
        one(|ctx| drop(phys_floor::FloorGlow::new(ctx))),
        one(|ctx| drop(phys_mirror::Mirror::new(ctx))),
        one(|ctx| drop(phys_grid::AirPipelines::new(ctx))),
        one(|ctx| drop(phys_grid::flow::FlowPipeline::new(ctx))),
        one(|ctx| drop(phys_lit::HazeShadow::new(ctx))),
        one(|ctx| drop(phys_flake::FlakeBatch::new(ctx))),
        one(|ctx| drop(phys_flake::SpriteMips::new(ctx))),
        one(|ctx| drop(phys_ribbon::RibbonDraw::new(ctx))),
    ]);
    kernels.extend(
        (1..STEP_BEHAVIOURS)
            .filter(|p| !p.is_power_of_two())
            .map(parts),
    );
    kernels.extend(lumit_gpu::fx::FxEngine::slowest_kernels().map(one));
    kernels
}

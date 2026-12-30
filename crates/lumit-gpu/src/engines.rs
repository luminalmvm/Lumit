use crate::{
    composite::Compositor, fx::FxEngine, scope::ScopeEngine, ColourEngine, GpuContext, GpuError,
    WORKING_FORMAT,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, OnceLock,
};

pub struct SharedGpu {
    pub ctx: GpuContext,
    pub colour: ColourEngine,
    pub compositor: std::sync::Arc<Compositor>,
    pub fx: Arc<EffectEngines>,
    pub scope: ScopeEngine,
}

#[derive(Default)]
pub struct EffectEngines {
    eight: OnceLock<Arc<FxEngine>>,
    sixteen: OnceLock<Arc<FxEngine>>,
    thirty_two: OnceLock<Arc<FxEngine>>,
    deferred: AtomicBool,
    exact_until_whole: AtomicBool,
    light_in_turns: AtomicBool,
    earlier_bakes: u64,
    earlier_substitutions: u64,
}

impl EffectEngines {
    #[must_use]
    pub fn fresh(&self) -> Self {
        Self {
            deferred: AtomicBool::new(self.deferred.load(Ordering::Acquire)),
            exact_until_whole: AtomicBool::new(true),
            earlier_bakes: self.flare_bake_generation(),
            earlier_substitutions: self.flare_substitutions(),
            ..Self::default()
        }
    }

    pub fn drew_whole(&self) {
        if self.exact_until_whole.swap(false, Ordering::AcqRel) {
            self.set_deferred(self.deferred.load(Ordering::Acquire));
        }
    }

    fn deferring(&self) -> bool {
        self.deferred.load(Ordering::Acquire) && !self.exact_until_whole.load(Ordering::Acquire)
    }

    #[must_use]
    pub fn flare_bake_generation(&self) -> u64 {
        let made = self.initialised().map(FxEngine::flare_bake_generation);
        self.earlier_bakes + made.sum::<u64>()
    }

    #[must_use]
    pub fn flare_substitutions(&self) -> u64 {
        let made = self.initialised().map(FxEngine::flare_substitutions);
        self.earlier_substitutions + made.sum::<u64>()
    }

    pub fn drop_project_textures(&mut self) {
        if let Some(eight) = self.eight.get_mut().and_then(Arc::get_mut) {
            eight.return_headroom();
        }
        for fx in [&mut self.sixteen, &mut self.thirty_two, &mut self.eight] {
            if let Some(engine) = fx.get_mut().and_then(Arc::get_mut) {
                engine.drop_project_textures();
            }
        }
        if let (Some(eight), Some(wide)) = (
            self.eight.get_mut().and_then(Arc::get_mut),
            self.sixteen.get(),
        ) {
            eight.lend_headroom(Arc::clone(wide));
        }
    }

    fn slot(&self, format: wgpu::TextureFormat) -> &OnceLock<Arc<FxEngine>> {
        match format {
            wgpu::TextureFormat::Rgba8Unorm => &self.eight,
            wgpu::TextureFormat::Rgba32Float => &self.thirty_two,
            _ => &self.sixteen,
        }
    }

    pub fn get(&self, format: wgpu::TextureFormat) -> Option<&FxEngine> {
        self.slot(format).get().map(AsRef::as_ref)
    }

    pub fn for_gpu(&self, ctx: &GpuContext) -> &FxEngine {
        let fx = self.slot(ctx.working()).get_or_init(|| {
            let mut fx = FxEngine::new(ctx);
            if ctx.working() == wgpu::TextureFormat::Rgba8Unorm {
                fx.lend_headroom(Arc::clone(self.wide(ctx)));
            }
            Arc::new(fx)
        });
        fx.set_deferred_flare_bakes(self.deferring());
        fx.set_cloud_light_in_turns(self.light_in_turns.load(Ordering::Acquire));
        fx
    }

    fn wide(&self, ctx: &GpuContext) -> &Arc<FxEngine> {
        self.sixteen.get_or_init(|| {
            ctx.working_in(WORKING_FORMAT, || {
                let fx = FxEngine::new(ctx);
                fx.set_deferred_flare_bakes(self.deferring());
                fx.set_cloud_light_in_turns(self.light_in_turns.load(Ordering::Acquire));
                Arc::new(fx)
            })
        })
    }

    pub fn set_deferred(&self, deferred: bool) {
        self.deferred.store(deferred, Ordering::Release);
        for fx in self.initialised() {
            fx.set_deferred_flare_bakes(self.deferring());
        }
    }

    pub fn set_light_in_turns(&self, in_turns: bool) {
        self.light_in_turns.store(in_turns, Ordering::Release);
        for fx in self.initialised() {
            fx.set_cloud_light_in_turns(in_turns);
        }
    }

    pub fn initialised(&self) -> impl Iterator<Item = &FxEngine> {
        [&self.eight, &self.sixteen, &self.thirty_two]
            .into_iter()
            .filter_map(OnceLock::get)
            .map(AsRef::as_ref)
    }
}

impl SharedGpu {
    pub fn build() -> Result<Self, GpuError> {
        let ctx = GpuContext::headless()?;
        Ok(Self {
            colour: ColourEngine::new(&ctx),
            compositor: Arc::new(Compositor::new(&ctx)),
            fx: Arc::new(EffectEngines::default()),
            scope: ScopeEngine::new(&ctx),
            ctx,
        })
    }

    pub fn reset(&self) {
        self.ctx.frame.replace(None);
        self.ctx.to_blank.take();
        self.ctx.frame_depth.set(0);
        self.ctx.release_frame_memory();
        self.ctx.scratch.clear();
        self.compositor.drop_attachment(&self.ctx);
        self.ctx.last_overdrawn.set(0);
        self.ctx
            .ledger()
            .set_budget(lumit_budget::Tier::Vram, lumit_budget::DEFAULT_VRAM_BUDGET);
        self.ctx
            .ledger()
            .set_budget(lumit_budget::Tier::Ram, lumit_budget::DEFAULT_RAM_BUDGET);
        self.ctx.ledger().reset_statistics();
        self.ctx.working.set(WORKING_FORMAT);
        self.fx.set_deferred(false);
        self.fx.drew_whole();
        for fx in self.fx.initialised() {
            fx.reset();
        }
    }
}

impl SharedGpu {
    #[cfg(target_os = "macos")]
    pub fn prepare_builtins(&self) {
        let ctx = self.ctx.clone_handle();
        let compositor = Arc::downgrade(&self.compositor);
        let engines = Arc::downgrade(&self.fx);
        let _ = std::thread::Builder::new()
            .name("lumit-warm-pipelines".into())
            .spawn(move || {
                let (Some(engines), Some(compositor)) = (engines.upgrade(), compositor.upgrade())
                else {
                    return;
                };
                let ready = || !ctx.device_lost();
                let fx = engines.for_gpu(&ctx);
                let _ = compositor.prepare_builtin_pipelines(&ctx, fx, &ready)
                    && fx.prepare_builtins(&ctx, &ready);
            });
    }

    #[cfg(not(target_os = "macos"))]
    pub fn prepare_builtins(&self) {
        #[cfg(all(feature = "desktop-vulkan", any(windows, target_os = "linux")))]
        {
            use crate::pipeline_cache::desktop;
            let Some(session) = desktop::for_device(&self.ctx.device) else {
                return;
            };
            if !session.start_warmup() {
                return;
            }
            let ctx = self.ctx.clone_handle();
            let compositor = Arc::downgrade(&self.compositor);
            let engines = Arc::downgrade(&self.fx);
            let session = Arc::downgrade(&session);
            let _ = std::thread::Builder::new()
                .name("lumit-warm-pipelines".into())
                .spawn(move || {
                    #[cfg(windows)]
                    let compiling = std::cell::RefCell::new(None);
                    let checkpoint = || {
                        #[cfg(windows)]
                        drop(compiling.take());
                        let ready = desktop::wait_for_background(&session, &ctx, || false);
                        #[cfg(windows)]
                        compiling.replace(ready.then(crate::device::opening));
                        ready
                    };
                    for bits in [16, 8, 32] {
                        if !checkpoint() {
                            return;
                        }
                        let (Some(engines), Some(compositor)) =
                            (engines.upgrade(), compositor.upgrade())
                        else {
                            return;
                        };
                        ctx.set_working_bits(bits);
                        if ctx.working() != crate::working_format_for(bits) {
                            continue;
                        }
                        let fx = engines.for_gpu(&ctx);
                        if !compositor.prepare_builtin_pipelines(&ctx, fx, &checkpoint)
                            || !fx.prepare_builtins(&ctx, &checkpoint)
                        {
                            return;
                        }
                        if std::env::var_os("LUMIT_PIPELINE_TRACE").is_some() {
                            note!("lumit-gpu: built-in {bits}-bit pipelines prepared");
                        }
                    }
                });
        }
    }
}

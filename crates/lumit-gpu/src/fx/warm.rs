use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::compiling::Compiling;

pub(super) struct Warm<T> {
    building: Mutex<Option<Compiling<T>>>,
    ready: OnceLock<T>,
    generation: Arc<AtomicU64>,
    substitutions: AtomicU64,
}

impl<T> Default for Warm<T> {
    fn default() -> Self {
        Self {
            building: Mutex::new(None),
            ready: OnceLock::new(),
            generation: Arc::default(),
            substitutions: AtomicU64::new(0),
        }
    }
}

impl<T: Send + Sync + 'static> Warm<T> {
    pub(super) fn get_or_init(&self, build: impl FnOnce() -> T) -> &T {
        self.ready.get_or_init(|| {
            self.building
                .lock()
                .ok()
                .and_then(|mut held| held.take())
                .map_or_else(build, Compiling::wait)
        })
    }

    pub(super) fn get_or_start(
        &self,
        deferred: bool,
        build: impl Fn() -> T + Send + Sync + 'static,
    ) -> Option<&T> {
        if let Some(ready) = self.ready.get() {
            return Some(ready);
        }
        if !deferred {
            return Some(self.get_or_init(build));
        }
        let ready = self.poll();
        if ready.is_none() {
            self.substitutions.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut held) = self.building.lock() {
                if held.is_none() {
                    let generation = Arc::clone(&self.generation);
                    generation.fetch_add(1, Ordering::Relaxed);
                    *held = Some(Compiling::start(move || {
                        let built = build();
                        generation.fetch_add(1, Ordering::Relaxed);
                        built
                    }));
                }
            }
        }
        ready
    }

    fn poll(&self) -> Option<&T> {
        if self.ready.get().is_none() {
            let landed = self.building.lock().ok().and_then(|mut held| {
                let built = held.as_ref()?.try_take()?;
                *held = None;
                Some(built)
            });
            if let Some(built) = landed {
                let _ = self.ready.set(built);
            }
        }
        self.ready.get()
    }
}

pub(super) trait Warming {
    fn pending(&self) -> bool;
    fn generation(&self) -> u64;
    fn substitutions(&self) -> u64;
}

impl<T: Send + Sync + 'static> Warming for Warm<T> {
    fn pending(&self) -> bool {
        self.poll().is_none() && self.building.lock().is_ok_and(|held| held.is_some())
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    fn substitutions(&self) -> u64 {
        self.substitutions.load(Ordering::Relaxed)
    }
}

impl super::FxEngine {
    pub fn kernels_ahead(&self) -> Vec<Box<dyn FnOnce() + Send>> {
        self.kernels
            .iter()
            .map(|kernel| -> Box<dyn FnOnce() + Send> {
                let kernel = Arc::clone(kernel);
                Box::new(move || kernel())
            })
            .collect()
    }

    #[must_use]
    pub fn kernels_of_their_own() -> [fn(&crate::GpuContext); 23] {
        use super::*;
        [
            |ctx| {
                std::sync::LazyLock::force(&lighting::LightingFx::deferred(ctx));
            },
            |ctx| drop(crate::frame_pack::FramePacker::new(ctx)),
            |ctx| drop(crate::yuv_pack::YuvPacker::new(ctx)),
            |ctx| drop(environment::EnvironmentFx::new(&ctx.device)),
            |ctx| drop(sprite_flare::SpriteFlareFx::new(&ctx.device, ctx.working())),
            |ctx| drop(energy_line::EnergyLineFx::new(&ctx.device, ctx.working())),
            |ctx| drop(minimax::MinimaxFx::new(ctx, &engine::shared_layout(ctx))),
            |ctx| drop(grade_fx::GradeFx::new(ctx, &engine::shared_layout(ctx))),
            |ctx| drop(correction::CorrectionFx::new(ctx)),
            |ctx| drop(turbiniu::TurbiniuPipelines::new(ctx)),
            |ctx| drop(depth_points::Pipeline::new(ctx)),
            |ctx| drop(depth_in_scene::Pipeline::new(ctx)),
            |ctx| volumetric::build(ctx),
            |ctx| smoke::pipes::build(ctx),
            |ctx| sampled::build(ctx),
            |ctx| pixel_sort::build(ctx),
            |ctx| median_net::build(ctx),
            |ctx| drop(clone_cover::Kernel::new(ctx)),
            |ctx| drop(clone_deformer::CloneDeformerKernels::new(ctx)),
            |ctx| drop(tv_signal::TvSignalFx::new(ctx)),
            |ctx| drop(shatter_burst::build(ctx, &engine::shared_layout(ctx))),
            |ctx| drop(points_field::PointsFieldPipelines::new(ctx)),
            |ctx| {
                audio_spectrum::LazyAudioSpectrum::default().get(ctx);
            },
        ]
    }

    #[must_use]
    pub fn slowest_kernels() -> [fn(&crate::GpuContext); 2] {
        use super::*;
        [
            |ctx| hologram::HologramFx::new(&ctx.device, ctx.working()).build(),
            |ctx| holographic_foil::HolographicFoilFx::new(&ctx.device, ctx.working()).build(),
        ]
    }

    #[must_use]
    pub fn effects_preparing(&self) -> bool {
        self.warms().iter().any(|w| w.pending())
    }

    pub(super) fn stands_in(&self) -> bool {
        self.lens_blur_bakes.deferred()
    }

    pub(super) fn warms(&self) -> [&dyn Warming; 5] {
        [
            &self.lens_dirt,
            &self.sprite_flare,
            &self.film,
            &self.hologram,
            &self.holographic_foil,
        ]
    }
}

use super::FxEngine;
use crate::GpuContext;
use std::sync::LazyLock;

fn at_once() -> usize {
    let roomy = std::thread::available_parallelism().is_ok_and(|threads| threads.get() > 4);
    if roomy && !cfg!(target_os = "macos") {
        2
    } else {
        1
    }
}

fn few_at_once(
    few: usize,
    count: usize,
    checkpoint: &impl Fn() -> bool,
    build: &(impl Fn(usize) + Sync),
) -> bool {
    (0..count).step_by(few).all(|first| {
        checkpoint() && {
            std::thread::scope(|scope| {
                for at in first + 1..(first + few).min(count) {
                    let beside = std::thread::Builder::new().name("lumit-warm-pipelines".into());
                    if beside.spawn_scoped(scope, move || build(at)).is_err() {
                        build(at);
                    }
                }
                build(first);
            });
            true
        }
    })
}

pub(super) fn side_by_side(
    count: usize,
    checkpoint: &impl Fn() -> bool,
    build: impl Fn(usize) + Sync,
) -> bool {
    few_at_once(at_once(), count, checkpoint, &build)
}

impl FxEngine {
    pub(crate) fn prepare_builtins(
        &self,
        ctx: &GpuContext,
        checkpoint: &impl Fn() -> bool,
    ) -> bool {
        macro_rules! prepare {
            ($($pipeline:expr),+ $(,)?) => {
                $(if !checkpoint() { return false; }
                let _ = $pipeline;)+
            };
        }

        prepare!(
            LazyLock::force(&self.lighting),
            LazyLock::force(&self.glow_bright),
            LazyLock::force(&self.glow_combine),
            LazyLock::force(&self.transform),
            LazyLock::force(&self.matte_mix),
            LazyLock::force(&self.blend_mix),
        );
        if !side_by_side(self.builtins.len(), checkpoint, |at| {
            LazyLock::force(&self.builtins[at]);
        }) {
            return false;
        }
        prepare!(
            self.audio_spectrum.get(ctx),
            self.correction
                .get_or_init(|| super::correction::CorrectionFx::new(ctx)),
            self.depth_points
                .get_or_init(|| super::depth_points::Pipeline::new(ctx)),
            self.energy_line
                .get_or_init(|| super::energy_line::EnergyLineFx::new(&ctx.device, ctx.working())),
            self.environment_fx(ctx),
            self.film
                .get_or_init(|| super::film::FilmFx::new(&ctx.device, ctx.working())),
            self.grade
                .get_or_init(|| super::grade_fx::GradeFx::new(ctx, &self.layout)),
            self.lens_blur.get_or_init(ctx),
            self.lens_dirt
                .get_or_init(|| super::lens_dirt::LensDirtFx::new(&ctx.device, ctx.working())),
            self.lens_flare.get(),
            self.tv_signal
                .get_or_init(|| super::tv_signal::TvSignalFx::new(ctx)),
            super::sampled::build(self.sampled(ctx)),
            super::median_net::build(
                ctx,
                self.median_net
                    .get_or_init(|| super::median_net::MedianNet::new(ctx, &self.layout))
            ),
            super::pixel_sort::build(ctx),
            crate::yuv_pack::YuvPacker::new(ctx),
            super::depth_in_scene::Pipeline::new(ctx),
            super::clone_cover::Kernel::new(ctx),
            super::clone_deformer::CloneDeformerKernels::new(ctx),
            self.minimax
                .get_or_init(|| super::minimax::MinimaxFx::new(ctx, &self.layout)),
            LazyLock::force(&self.particulate),
            self.particulate_scene
                .get_or_init(|| super::particulate_scene::ScenePipelines::new(self, ctx)),
            self.particulate_sim
                .get_or_init(|| super::particulate_sim::SimPipelines::new(self, ctx)),
            LazyLock::force(&self.points_field),
            super::smoke::pipes::build(ctx),
            self.sprite_flare
                .get_or_init(|| super::sprite_flare::SpriteFlareFx::new(
                    &ctx.device,
                    ctx.working()
                )),
            self.turbiniu
                .get_or_init(|| super::turbiniu::TurbiniuPipelines::new(ctx)),
            super::volumetric::build(ctx, &self.haze),
        );
        checkpoint() && self.prepare_hologram(ctx, checkpoint) && self.prepare_foil(ctx, checkpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::few_at_once;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::time::{Duration, Instant};

    #[test]
    fn shaders_build_two_at_a_time_and_none_runs_through_a_checkpoint() {
        for count in [0, 1, 2, 7] {
            let built: Vec<AtomicUsize> = (0..count).map(|_| AtomicUsize::new(0)).collect();
            let running = AtomicUsize::new(0);
            let checks = AtomicUsize::new(0);
            let checkpoint = || {
                assert_eq!(running.load(SeqCst), 0);
                checks.fetch_add(1, SeqCst);
                true
            };
            assert!(few_at_once(2, count, &checkpoint, &|at| {
                running.fetch_add(1, SeqCst);
                let beside = at ^ 1;
                let asked = Instant::now();
                built[at].fetch_add(1, SeqCst);
                while beside < count && built[beside].load(SeqCst) == 0 {
                    assert!(
                        asked.elapsed() < Duration::from_secs(20),
                        "{at} built alone"
                    );
                    std::thread::yield_now();
                }
                running.fetch_sub(1, SeqCst);
            }));
            assert!(built.iter().all(|times| times.load(SeqCst) == 1));
            assert_eq!(checks.load(SeqCst), count.div_ceil(2));
        }
    }

    #[test]
    fn a_refused_checkpoint_stops_the_rest() {
        let (checks, built) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let twice = || checks.fetch_add(1, SeqCst) < 2;
        assert!(!few_at_once(2, 9, &twice, &|_| {
            built.fetch_add(1, SeqCst);
        }));
        assert_eq!(built.load(SeqCst), 4);
    }
}

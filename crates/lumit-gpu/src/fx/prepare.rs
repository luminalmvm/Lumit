use super::FxEngine;
use crate::GpuContext;
use std::sync::LazyLock;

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
        for pipeline in &self.builtins {
            prepare!(LazyLock::force(pipeline));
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
        );
        if !checkpoint()
            || !self.prepare_hologram(ctx, checkpoint)
            || !self.prepare_foil(ctx, checkpoint)
        {
            return false;
        }
        prepare!(
            self.lens_blur.get_or_init(ctx),
            self.lens_dirt
                .get_or_init(|| super::lens_dirt::LensDirtFx::new(&ctx.device, ctx.working())),
            self.prepare_lens_flare(ctx),
            self.light_rays
                .get_or_init(|| super::light_rays::LightRaysFx::new(ctx, &self.layout)),
            self.minimax
                .get_or_init(|| super::minimax::MinimaxFx::new(ctx, &self.layout)),
            LazyLock::force(&self.particulate),
            self.particulate_scene
                .get_or_init(|| super::particulate_scene::ScenePipelines::new(self, ctx)),
            self.particulate_sim
                .get_or_init(|| super::particulate_sim::SimPipelines::new(self, ctx)),
            LazyLock::force(&self.points_field),
            self.smoke_pipes(ctx),
            self.sprite_flare
                .get_or_init(|| super::sprite_flare::SpriteFlareFx::new(
                    &ctx.device,
                    ctx.working()
                )),
            self.turbiniu
                .get_or_init(|| super::turbiniu::TurbiniuPipelines::new(ctx)),
            LazyLock::force(&self.haze),
        );
        true
    }
}

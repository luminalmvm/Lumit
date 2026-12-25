use lumit_core::fx::effects;
use lumit_core::fx::params::Params;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct CinematicBars;

impl GpuEffect for CinematicBars {
    fn match_name(&self) -> &'static str {
        "cinematic_bars"
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        _aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let b = effects::cinematic_bars::CinematicBars::packed_in(p);
        let op = lumit_gpu::fx::utility::CinematicBarsOp {
            ratio: b.ratio,
            amount: b.amount,
            orientation: b.orientation,
            offset: b.offset,
            band: b.band,
            fill: b.fill,
            opacity: b.opacity,
            mix: b.mix,
            frame: b.frame,
        };
        fx.cinematic_bars(ctx, tex, w, h, &op)
    }
}

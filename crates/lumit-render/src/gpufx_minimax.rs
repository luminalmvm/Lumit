use lumit_core::fx::effects::minimax::Minimax;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::minimax::MinimaxOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct MinimaxFx;

impl GpuEffect for MinimaxFx {
    fn match_name(&self) -> &'static str {
        "minimax"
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
        let s = Minimax::read(p).packed();
        if s.reach() == 0 {
            return tex.clone();
        }
        fx.minimax(
            ctx,
            tex,
            w,
            h,
            &MinimaxOp {
                radius: s.radius,
                along: s.along(),
                first_max: s.first_max,
                second_max: s.second_max,
                picked: s.picked,
                round: s.round,
                keep_edges: s.keep_edges,
                mix: s.mix,
            },
        )
    }
}

use lumit_core::fx::effects::kaleidoscope::Kaleidoscope;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::kaleidoscope::KaleidoscopeOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct KaleidoscopeFx;

impl GpuEffect for KaleidoscopeFx {
    fn match_name(&self) -> &'static str {
        "kaleidoscope"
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
        let k = Kaleidoscope::read(p).packed_in(p, w, h);
        let op = KaleidoscopeOp {
            centre: k.centre,
            step: k.step,
            turn: k.turn,
            frame: k.frame,
            slice: k.slice,
            reach: k.reach,
            mix: k.mix,
            edge: k.edge,
        };
        fx.kaleidoscope(ctx, tex, w, h, &op)
    }
}

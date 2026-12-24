use lumit_core::fx::params::Params;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    gpu: &dyn GpuEffect,
    fx: &FxEngine,
    ctx: &GpuContext,
    tex: &wgpu::Texture,
    room: [u32; 2],
    w: u32,
    h: u32,
    p: Params<'_>,
    aux: AuxSlot<'_>,
) -> wgpu::Texture {
    let draw = |fx: &FxEngine| gpu.run_in_room(fx, ctx, tex, room, w, h, p, aux);
    match gpu.match_name() {
        "film" | "timewarp" | "echo" => fx.at_working_depth(ctx, fx.with_headroom(ctx, draw)),
        _ => draw(fx),
    }
}

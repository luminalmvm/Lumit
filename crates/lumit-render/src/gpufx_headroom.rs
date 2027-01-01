use lumit_core::fx::params::Params;
use lumit_gpu::fx::{temporal::Fetching, FxEngine};
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxData, AuxSlot, GpuEffect};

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
    let draw = |fx: &FxEngine, aux: AuxSlot<'_>| gpu.run_in_room(fx, ctx, tex, room, w, h, p, aux);
    if !matches!(
        gpu.match_name(),
        "film" | "timewarp" | "echo" | "style_gradient_overlay" | "style_bevel_emboss"
    ) {
        return draw(fx, aux);
    }
    let outside = ctx.working();
    let drawn = fx.with_headroom(ctx, |fx| {
        let AuxData::Fetch(fetch) = aux.data else {
            return draw(fx, aux);
        };
        let frame = |offset| ctx.working_in(outside, || (fetch.frame)(offset));
        let mut inner: AuxSlot<'_> = aux;
        inner.data = AuxData::Fetch(Fetching {
            frame: &frame,
            at_once: fetch.at_once,
        });
        draw(fx, inner)
    });
    fx.at_working_depth(ctx, drawn)
}

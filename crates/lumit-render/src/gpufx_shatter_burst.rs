use lumit_core::fx::effects::shatter_burst::{ShatterBurst, ShatterBurstParams};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::shatter_burst::ShatterBurstOp;
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct ShatterBurstFx;

pub(crate) fn op(s: &ShatterBurstParams) -> ShatterBurstOp {
    ShatterBurstOp {
        centre: s.centre,
        disperse: s.disperse,
        start_radius: s.start_radius,
        hollow: s.hollow,
        size: s.size,
        density: s.density,
        planes: s.planes,
        speed: s.speed,
        spread: s.spread,
        gap: s.gap,
        stretch: s.stretch,
        jagged: s.jagged,
        turns: s.turns,
        thickness: s.thickness,
        colour: s.colour,
        colour_2: s.colour_2,
        edge: s.edge,
        edge_width: s.edge_width,
        body: s.body,
        shine: s.shine,
        light: s.light,
        refraction: s.refraction,
        highlight: s.highlight,
        highlight_width: s.highlight_width,
        bevel: s.bevel,
        bevel_inset: s.bevel_inset,
        clarity: s.clarity,
        reflection: s.reflection,
        variation: s.variation,
        tilt_range: s.tilt_range,
        spin_turns: s.spin_turns,
        facets: s.facets,
        heat: s.heat,
        fade_from: s.fade_from,
        seed: s.seed,
        composite: s.composite,
        textured: s.textured,
        mix: s.mix,
    }
}

impl GpuEffect for ShatterBurstFx {
    fn match_name(&self) -> &'static str {
        "shatter_burst"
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
        let s = ShatterBurst::read(p).packed(p);
        if s.is_identity() {
            return tex.clone();
        }
        fx.shatter_burst(ctx, tex, w, h, &op(&s))
    }
}

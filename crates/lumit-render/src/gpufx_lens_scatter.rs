use lumit_core::fx::effects::lens_scatter::LensScatter;
use lumit_core::fx::optics::psf;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::lens_scatter::{LensScatterOp, ScatterLevelOp, StreakOp};
use lumit_gpu::fx::lens_scatter_map::{MapImage, MapOp};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

pub(crate) struct LensScatterFx;

impl GpuEffect for LensScatterFx {
    fn match_name(&self) -> &'static str {
        "lens_scatter"
    }

    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &wgpu::Texture,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> wgpu::Texture {
        let s = LensScatter::read(p).packed_in(p, w, h);
        if s.mix <= 0.0 {
            return tex.clone();
        }
        let op = LensScatterOp {
            stops: s.light.stops,
            threshold: s.light.threshold,
            knee: s.light.knee,
            response: s.light.response,
            weakest: s.light.weakest,
            glow: s.glow,
            filter: s.filter,
            filter_tint: s.filter_tint,
            fireflies: s.fireflies,
            scatter_only: s.scatter_only,
            mix: s.mix,
            levels: s
                .levels
                .iter()
                .map(|l| ScatterLevelOp {
                    res: l.res,
                    blur_x: l.blur_x,
                    blur_y: l.blur_y,
                    glow: l.glow,
                    filter: l.filter,
                })
                .collect(),
            streaks: s.streaks.as_ref().map(|st| StreakOp {
                lines: st.lines.clone(),
                mode: st.mode,
                squeeze: st.squeeze,
                passes: st.passes.iter().map(|p| (p.step, p.weights)).collect(),
                across: st.across,
                across_step: st.across_step,
                across_sigma: st.across_sigma,
                rainbow: st.rainbow,
                norm: st.norm,
                tint: st.tint,
            }),
            map: s.map.as_ref().and_then(map_op),
        };
        fx.lens_scatter(ctx, tex, w, h, aux.matte(), aux.layer_input(), &op)
    }
}

fn map_op(m: &psf::Map) -> Option<MapOp> {
    let image = match m.source {
        psf::Source::Builtin(i) => {
            let map = psf::builtin(i)?;
            Some(MapImage {
                key: u64::from(i),
                size: [map.size; 2],
                texels: &map.rgba,
            })
        }
        psf::Source::Layer => None,
    };
    let a = &m.at;
    Some(MapOp {
        amount: m.amount,
        q: a.q,
        iw: a.iw,
        ih: a.ih,
        n: a.n,
        m: a.m,
        kx: a.kx,
        ky: a.ky,
        src: a.src,
        centre: a.centre,
        mat: a.mat,
        core: a.core,
        taps: a.taps,
        image,
    })
}

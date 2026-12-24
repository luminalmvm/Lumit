use lumit_core::fx::effects;
use lumit_core::fx::{params::Params, registry::EffectMetadata};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use crate::gpufx::{AuxSlot, GpuEffect};

type Tex = wgpu::Texture;

pub(crate) struct ChromaticAberration;
impl GpuEffect for ChromaticAberration {
    fn match_name(&self) -> &'static str {
        "chromatic_aberration"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        fx.chromatic_aberration_in(
            ctx,
            tex,
            w,
            h,
            aux.matte(),
            &chromatic_op(&effects::chromatic_aberration::ChromaticAberration::read(p).packed()),
            effects::vignette::frame_in(p, w, h),
        )
    }
}

pub(crate) fn chromatic_op(
    f: &lumit_core::fx::optics::fringe::Fringe,
) -> lumit_gpu::fx::split::ChromaticAberrationOp {
    lumit_gpu::fx::split::ChromaticAberrationOp {
        amount_px: f.amount_px,
        taps: f.taps,
        count: f.count,
        falloff: f.falloff,
        centre: f.centre,
        mix: f.mix,
    }
}

pub(crate) struct Vignette;
impl GpuEffect for Vignette {
    fn match_name(&self) -> &'static str {
        "vignette"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        _aux: AuxSlot<'_>,
    ) -> Tex {
        let v = effects::vignette::Vignette::read(p);
        let (amount, radius, softness, roundness, ramp, mix) = v.packed();
        fx.vignette_in(
            ctx,
            tex,
            w,
            h,
            effects::vignette::frame_in(p, w, h),
            &lumit_gpu::fx::vignette::VignetteOp {
                amount,
                radius,
                softness,
                roundness,
                ramp,
                power: v.curve == 1,
                mix,
                lens: v.lens().map(|l| lumit_gpu::fx::vignette::LensVignetteOp {
                    natural: l.natural,
                    falloff: l.falloff,
                    aspect: l.aspect,
                    clip: l.clip,
                    reach: l.reach,
                    plateau: l.plateau,
                }),
            },
        )
    }
}

pub(crate) struct LensDistort;
impl GpuEffect for LensDistort {
    fn match_name(&self) -> &'static str {
        "lens_distort"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        aux: AuxSlot<'_>,
    ) -> Tex {
        if let Some(c) = effects::lens_distort::LensDistort::warp_in(p, w, h) {
            return fx.lens_warp(
                ctx,
                tex,
                w,
                h,
                aux.matte(),
                &lumit_gpu::fx::lens_warp::LensWarpOp {
                    k1: c.lens.k1,
                    k1_vertical: c.lens.k1_vertical,
                    k2: c.lens.k2,
                    k3: c.lens.k3,
                    p1: c.lens.p1,
                    p2: c.lens.p2,
                    squeeze: c.lens.squeeze,
                    centre: c.centre,
                    norm: c.norm,
                    zoom: c.zoom,
                    breathe: c.breathe,
                    reverse: c.reverse,
                    edge: c.edge,
                    mix: c.mix,
                },
            );
        }
        let l = effects::lens_distort::LensDistort::packed_in(p);
        fx.lens_distort(
            ctx,
            tex,
            w,
            h,
            aux.matte(),
            &lumit_gpu::fx::distort::LensDistortOp {
                active: l.active,
                tan_half_fov: l.tan_half_fov,
                reverse: l.reverse,
                half_kind: l.half_kind,
                centre: l.centre,
                edge: l.edge,
                mix: l.mix,
                frame: l.frame,
            },
        )
    }
}

pub(crate) struct LensAberrations;
impl GpuEffect for LensAberrations {
    fn match_name(&self) -> &'static str {
        "lens_aberrations"
    }
    fn run(
        &self,
        fx: &FxEngine,
        ctx: &GpuContext,
        tex: &Tex,
        w: u32,
        h: u32,
        p: Params<'_>,
        _aux: AuxSlot<'_>,
    ) -> Tex {
        let s = effects::lens_aberrations::LensAberrations::read(p).packed();
        let [_, _, fw, fh] = effects::vignette::frame_in(p, w, h);
        fx.lens_aberrations(
            ctx,
            tex,
            w,
            h,
            &lumit_gpu::fx::lens_aberrations::LensAberrationsOp {
                spherical: s.spherical,
                split: s.split,
                coma: s.coma,
                astig_x: s.astig_x,
                astig_y: s.astig_y,
                field: s.field,
                squeeze: s.squeeze,
                pupil: s.pupil,
                count: s.count,
                taps_lie_apart: s.taps_lie_apart(),
                mix: s.mix,
                half: 0.5 * (fw * fw + fh * fh).sqrt(),
            },
        )
    }
}

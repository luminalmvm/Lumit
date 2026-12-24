use lumit_core::fx::effects::clone_deformer::laid::{bits, lay, Laid};
use lumit_core::fx::effects::clone_deformer::{
    CloneDeformer as D, Reads, DEFORM_ALIGN, DEFORM_ROUND,
};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::clone_deformer::{CloneDeformerKernels, CloneDeformerOp, Deform};
use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
use lumit_gpu::fx::FxEngine;
use lumit_gpu::GpuContext;

use super::{AuxSlot, GpuEffect, Tex};

pub(super) struct CloneDeformer;

impl GpuEffect for CloneDeformer {
    fn match_name(&self) -> &'static str {
        lumit_core::fx::effects::clone_deformer::MATCH_NAME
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
        let inst = D::read(p);
        let k = D::px_scale_of(p);
        let sched = aux.schedule();
        let [x, y, ..] = lumit_core::fx::schema::frame_rect(p).unwrap_or_default();
        let grow = sched.map_or([x, y], |s| [s.grow[0] as f32 + x, s.grow[1] as f32 + y]);
        let shapes = sched.and_then(|s| s.clone_shapes.as_deref());
        let reads = Reads {
            copies: shapes.map(|c| &c.copies[..]),
            other: None,
            boolean: sched.and_then(|s| s.boolean_shape.as_deref()),
            result: shapes.and_then(|c| c.result.as_deref()),
        };
        if !CloneDeformerKernels::fits(ctx, w, h) {
            return on_host(ctx, tex, w, h, aux.layer_input(), |rgba, other| {
                let reads = Reads { other, ..reads };
                inst.apply(rgba, w, h, k, grow, &reads);
            });
        }
        let deform = match inst.deformer {
            DEFORM_ALIGN => None,
            DEFORM_ROUND => Some(Deform::Round {
                radius: inst.radius,
            }),
            _ => Some(Deform::Boolean {
                operation: inst.operation,
            }),
        };
        let other = aux.layer_input();
        let plan = inst.on_card((w, h), k, grow, &reads, other.is_some());
        let uncut = matches!(deform, Some(Deform::Boolean { .. })) && other.is_none();
        if inst.mix <= 0.0 || (uncut && !plan.vector) {
            return tex.clone();
        }
        let mut kernels = fx
            .take_kept::<CloneDeformerKernels>()
            .filter(|kernels| kernels.working() == ctx.working())
            .unwrap_or_else(|| Box::new(CloneDeformerKernels::new(ctx)));
        let mut coverage = |laid: &[Laid<'_>]| {
            kernels.edge(ctx, bits(laid, w, h, k), || {
                let mut c = vec![0.0; w as usize * h as usize];
                lay(&mut c, w, h, laid, k);
                c
            })
        };
        let edge = plan.edge.as_deref().map(&mut coverage);
        let other_edge = plan.other_edge.as_deref().map(&mut coverage);
        let out = kernels.run(
            ctx,
            tex,
            w,
            h,
            &CloneDeformerOp {
                deform: deform.unwrap_or(Deform::Align {
                    sides: [inst.align_horizontal, inst.align_vertical],
                    to: [inst.position_x + grow[0], inst.position_y + grow[1]],
                    shift: plan.shift,
                }),
                vector: plan.vector,
                mix: (inst.mix / 100.0).clamp(0.0, 1.0),
                other,
                edge: edge.as_ref(),
                finished: plan.finished,
                other_edge: other_edge.as_ref(),
            },
        );
        fx.keep(kernels);
        out
    }
}

fn on_host(
    ctx: &GpuContext,
    tex: &Tex,
    w: u32,
    h: u32,
    layer: Option<&Tex>,
    apply: impl FnOnce(&mut Vec<f32>, Option<&[f32]>),
) -> Tex {
    let Ok(mut rgba) = readback_linear_f32(ctx, tex, w, h) else {
        return tex.clone();
    };
    // The Boolean layer's picture, centred on this raster where it came
    // at another size.
    let other = layer.and_then(|t| {
        let (ow, oh) = (t.width(), t.height());
        let read = readback_linear_f32(ctx, t, ow, oh).ok()?;
        if (ow, oh) == (w, h) {
            return Some(read);
        }
        let (dx, dy) = (
            (i64::from(w) - i64::from(ow)) / 2,
            (i64::from(h) - i64::from(oh)) / 2,
        );
        let mut out = vec![0.0; (w * h * 4) as usize];
        for y in 0..i64::from(oh) {
            for x in 0..i64::from(ow) {
                let (tx, ty) = (x + dx, y + dy);
                if tx < 0 || ty < 0 || tx >= i64::from(w) || ty >= i64::from(h) {
                    continue;
                }
                let from = ((y * i64::from(ow) + x) * 4) as usize;
                let to = ((ty * i64::from(w) + tx) * 4) as usize;
                out[to..to + 4].copy_from_slice(&read[from..from + 4]);
            }
        }
        Some(out)
    });
    apply(&mut rgba, other.as_deref());
    upload_linear_f32(ctx, &rgba, w, h)
}

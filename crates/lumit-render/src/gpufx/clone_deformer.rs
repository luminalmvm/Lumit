use lumit_core::fx::effects::clone_deformer::cover::{Edge, Pass, Runs};
use lumit_core::fx::effects::clone_deformer::laid::{bits, lay, Laid};
use lumit_core::fx::effects::clone_deformer::{
    CloneDeformer as D, Reads, DEFORM_ALIGN, DEFORM_ROUND,
};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::clone_cover::{CloneCover, CloneDeformOp, CloneEdge};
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
        let other = aux.layer_input();
        if let Some(pass) = inst.as_pass((w, h), k, grow, other.is_some(), &reads) {
            return drawn(fx, ctx, tex, (w, h), other, &pass);
        }
        if !CloneDeformerKernels::fits(ctx, w, h) {
            return on_host(ctx, tex, w, h, other, |rgba, other| {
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

fn drawn(
    fx: &FxEngine,
    ctx: &GpuContext,
    tex: &Tex,
    (w, h): (u32, u32),
    other: Option<&Tex>,
    pass: &Pass,
) -> Tex {
    let kind = |edge: &Edge| match edge {
        Edge::None => CloneEdge::None,
        Edge::Picture => CloneEdge::Picture,
        Edge::Cover(_) => CloneEdge::Cover,
    };
    fx.clone_deform(
        ctx,
        tex,
        w,
        h,
        &CloneDeformOp {
            shift: pass.shift,
            other: other.filter(|_| pass.operation.is_some()),
            operation: pass.operation.unwrap_or(0),
            edge: kind(&pass.edge),
            copies: &covers(&pass.edge),
            cut: kind(&pass.cut),
            cut_by: covers(&pass.cut).pop(),
            mix: pass.mix / 100.0,
        },
    )
}

fn covers(edge: &Edge) -> Vec<CloneCover<'_>> {
    match edge {
        Edge::Cover(covers) => covers.iter().map(|(o, runs)| laid(*o, runs)).collect(),
        _ => Vec::new(),
    }
}

fn laid(opacity: f32, runs: &Runs) -> CloneCover<'_> {
    CloneCover {
        top: runs.top,
        rows: runs.rows(),
        opacity,
        starts: &runs.starts,
        runs: &runs.runs,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::fx::effects::clone_deformer::{BooleanShape, ShapeCopy};
    use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};

    fn ring(at: [f32; 2], r: f32, sides: usize) -> Vec<[f32; 2]> {
        (0..sides)
            .map(|i| {
                let (s, c) = (i as f32 / sides as f32 * std::f32::consts::TAU).sin_cos();
                [at[0] + r * c, at[1] + r * s]
            })
            .collect()
    }

    fn painted(w: u32, h: u32, seed: u32) -> Vec<f32> {
        (0..w * h)
            .flat_map(|i| {
                let v = |n: u32| f32::from(((i * 37 + n * 91 + seed) % 64) as u8) / 64.0;
                let a = if i % 5 == 0 { 0.0 } else { v(4) };
                [v(1) * a, v(2) * a, v(3) * a, a]
            })
            .collect()
    }

    #[test]
    fn the_card_draws_what_the_processor_does() {
        let Some(gpu) = lumit_gpu::test_support::lease() else {
            lumit_gpu::no_adapter();
            return;
        };
        let ctx: &GpuContext = &gpu;
        let (w, h) = (53u32, 37u32);
        let copies = [
            ShapeCopy {
                contours: vec![ring([14.0, 15.0], 11.0, 24), ring([15.0, 15.0], 4.0, 3)],
                opacity: 1.0,
            },
            ShapeCopy {
                contours: vec![ring([24.5, 18.0], 12.3, 5)],
                opacity: 0.6,
            },
        ];
        let result = [ring([20.0, 17.0], 13.0, 40)];
        let boolean = BooleanShape {
            own: vec![ring([8.0, 8.0], 7.0, 12)],
            size: [16.0, 16.0],
            placed: vec![ring([26.0, 14.0], 9.0, 12)],
        };
        let picture = painted(w, h, 3);
        let small = painted(31, 21, 8);
        let mut centred = vec![0.0f32; (w * h * 4) as usize];
        for y in 0..21usize {
            let (from, to) = (y * 31 * 4, ((y + 8) * w as usize + 11) * 4);
            centred[to..to + 31 * 4].copy_from_slice(&small[from..from + 31 * 4]);
        }
        let (tex, other) = (
            upload_linear_f32(ctx, &picture, w, h),
            upload_linear_f32(ctx, &small, 31, 21),
        );
        let mut drawn_on_card = 0;
        for case in 0..240u32 {
            let inst = D {
                mode: case % 2,
                deformer: case / 2 % 3,
                operation: case / 6 % 5,
                align_horizontal: case % 4,
                align_vertical: case / 4 % 4,
                position_x: 17.3,
                position_y: 9.6,
                boolean_layer_placement: case % 3,
                mix: if case % 7 == 0 { 40.0 } else { 100.0 },
                ..D::read(Params::EMPTY)
            };
            let reads = Reads {
                copies: (case / 30 % 2 == 0).then_some(&copies[..]),
                other: (case % 11 != 0).then_some(&centred[..]),
                boolean: (case % 13 != 0).then_some(&boolean),
                result: (case / 60 % 2 == 0).then_some(&result[..]),
            };
            let (k, grow) = (1.1, [2.0, 1.0]);
            let Some(pass) = inst.as_pass((w, h), k, grow, reads.other.is_some(), &reads) else {
                continue;
            };
            drawn_on_card += 1;
            let mut want = picture.clone();
            inst.apply(&mut want, w, h, k, grow, &reads);
            let other = reads.other.map(|_| &other);
            let out = drawn(gpu.fx(), ctx, &tex, (w, h), other, &pass);
            let got = readback_linear_f32(ctx, &out, w, h).unwrap();
            for (i, (g, e)) in got.iter().zip(&want).enumerate() {
                assert!((g - e).abs() < 2e-3, "case {case}, value {i}: {g} not {e}");
            }
        }
        assert!(drawn_on_card > 100, "{drawn_on_card}");
    }
}

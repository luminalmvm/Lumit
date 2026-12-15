use super::{AuxSlot, EffectMetadata, FxEngine, GpuContext, GpuEffect, Params, Tex};
use lumit_core::fx::effects::clone_deformer as d;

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
        use lumit_core::fx::effects::clone_deformer::{CloneDeformer as D, Reads};
        let inst = D::read(p);
        let k = D::px_scale_of(p);
        let sched = aux.schedule();
        let grow = sched.map_or([0.0; 2], |s| [s.grow[0] as f32, s.grow[1] as f32]);
        let result = sched
            .and_then(|s| s.clone_shapes.as_deref())
            .and_then(|c| c.result.as_deref());
        let other = aux
            .layer_input()
            .filter(|_| inst.deformer == d::DEFORM_BOOLEAN);
        let vector = inst.mode == d::MODE_VECTOR;
        if inst.mix <= 0.0 || (inst.deformer == d::DEFORM_BOOLEAN && !vector && other.is_none()) {
            return tex.clone();
        }
        let boolean = inst.deformer == d::DEFORM_BOOLEAN && other.is_some();
        if (boolean && !vector)
            || (vector && result.is_some() && (boolean || inst.deformer == d::DEFORM_ROUND))
        {
            let spans = if vector {
                result.and_then(|outline| pack(outline, (w, h), k, grow))
            } else {
                None
            };
            if !vector || spans.is_some() {
                return fx.clone_deformer(ctx, tex, other, spans, inst.operation, inst.mix);
            }
        }
        let Ok(mut rgba) = lumit_gpu::fx::common::readback_linear_f32(ctx, tex, w, h) else {
            return tex.clone();
        };
        let other = other.and_then(|t| {
            let (ow, oh) = (t.width(), t.height());
            let read = lumit_gpu::fx::common::readback_linear_f32(ctx, t, ow, oh).ok()?;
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
        let reads = Reads {
            copies: sched
                .and_then(|s| s.clone_shapes.as_deref())
                .map(|c| &c.copies[..]),
            other: other.as_deref(),
            boolean: sched.and_then(|s| s.boolean_shape.as_deref()),
            result,
        };
        inst.apply(&mut rgba, w, h, k, grow, &reads);
        lumit_gpu::fx::common::upload_linear_f32(ctx, &rgba, w, h)
    }
}

fn pack(
    outline: &[Vec<[f32; 2]>],
    (w, h): (u32, u32),
    k: f32,
    grow: [f32; 2],
) -> Option<Vec<[f32; 4]>> {
    let mut data = vec![[0.0; 4]; h as usize];
    let mut full = false;
    d::scan_outline(w, h, outline, k, grow, |y, sub, spans| {
        if spans.is_empty() || full {
            return;
        }
        if data.len() + spans.len() + 1 > 1 << 20 {
            full = true;
            return;
        }
        data[y as usize][sub] = data.len() as f32;
        data.push([spans.len() as f32, 0.0, 0.0, 0.0]);
        data.extend(spans.iter().map(|&[x0, x1]| [x0, x1, 0.0, 0.0]));
    });
    (!full).then_some(data)
}
#[cfg(test)]
mod tests {
    use super::*;
    use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};

    #[test]
    #[allow(clippy::unwrap_used)]
    fn clone_coverage_and_boolean_colours_match_the_cpu() {
        let Some(ctx) = lumit_gpu::test_support::lease() else {
            return;
        };
        let fx = ctx.fx();
        let (w, h) = (47, 31);
        let source = [0.25, 0.125, 0.375, 0.5].repeat((w * h) as usize);
        let second = [0.125, 0.75, 0.25, 0.75].repeat((w * h) as usize);
        let src = upload_linear_f32(&ctx, &source, w, h);
        let other = upload_linear_f32(&ctx, &second, w, h);
        let outline: Vec<_> = (0..8)
            .map(|i| {
                let x = i as f32 * 6.0 - 0.6;
                vec![[x, 0.25], [x + 5.25, 2.1], [x + 3.0, 32.0]]
            })
            .collect();
        for (vector, op) in (0..5)
            .flat_map(|op| [(false, op), (true, op)])
            .chain([(true, 5)])
        {
            let boolean = op != 5;
            let spans = vector.then(|| pack(&outline, (w, h), 1.0, [0.0; 2]).unwrap());
            let effect = d::CloneDeformer {
                mode: u32::from(vector),
                deformer: if boolean {
                    d::DEFORM_BOOLEAN
                } else {
                    d::DEFORM_ROUND
                },
                operation: op,
                mix: 63.0,
                align_horizontal: 0,
                align_vertical: 0,
                position_x: 0.0,
                position_y: 0.0,
                boolean_layer: boolean,
                boolean_layer_placement: 0,
                radius: 1.0,
            };
            let mut expected = source.clone();
            effect.apply(
                &mut expected,
                w,
                h,
                1.0,
                [0.0; 2],
                &d::Reads {
                    other: boolean.then_some(second.as_slice()),
                    copies: None,
                    boolean: None,
                    result: vector.then_some(&outline),
                },
            );
            let out =
                fx.clone_deformer(&ctx, &src, boolean.then_some(&other), spans, op, effect.mix);
            let actual = readback_linear_f32(&ctx, &out, w, h).unwrap();
            for (i, (a, b)) in actual.iter().zip(&expected).enumerate() {
                assert!(
                    (a - b).abs() <= 0.001,
                    "vector={vector} op={op} channel={i} actual={a} expected={b}"
                );
            }
        }
    }
}

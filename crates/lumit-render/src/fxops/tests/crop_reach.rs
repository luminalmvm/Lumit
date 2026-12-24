use crate::fxops::*;
use lumit_core::anim::Property;
use lumit_core::fx::params::Unit;
use lumit_core::fx::schema::ParamKind;
use lumit_core::model::EffectValue;

const SIDE: u32 = 1024;
const FROM: u32 = 256;
const CUT: u32 = 512;

fn art() -> Vec<f32> {
    let mut px = Vec::with_capacity((SIDE * SIDE * 4) as usize);
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (dx, dy) = (x as f32 - 500.0, y as f32 - 530.0);
            let r = dx.hypot(dy);
            let ring = ((r / 23.0).sin() * 4.0 + 0.5).clamp(0.0, 1.0);
            let bar = f32::from(u8::from((x / 37 + y / 53) % 3 != 0));
            let a = (ring * bar).max(f32::from(u8::from(r < 90.0)) * 0.5);
            let (u, v) = (x as f32 / SIDE as f32, y as f32 / SIDE as f32);
            px.extend([a * u, a * v, a * (1.0 - u) * 0.7, a]);
        }
    }
    px
}

fn cut(px: &[f32]) -> Vec<f32> {
    (FROM..FROM + CUT)
        .flat_map(|y| {
            let at = ((y * SIDE + FROM) * 4) as usize;
            px[at..at + (CUT * 4) as usize].iter().copied()
        })
        .collect()
}

fn dressed(name: &str, seed: u32) -> Option<lumit_core::model::EffectInstance> {
    let mut inst = lumit_core::fx::builtins::instantiate(name)?;
    let schema = lumit_core::fx::builtins::schema(name)?;
    let mut state = seed.wrapping_mul(2_654_435_761) ^ 0x9e37;
    let mut next = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(state >> 8) / f64::from(1u32 << 24)
    };
    if seed == 0 {
        return Some(inst);
    }
    for p in &mut inst.params {
        let Some(row) = schema.params.iter().find(|s| s.id == p.id) else {
            continue;
        };
        let (lo, hi) = match row.kind {
            ParamKind::Float { slider, .. } => slider,
            ParamKind::Slider { range, .. } => range,
            ParamKind::Angle { .. } => (-180.0, 180.0),
            _ => (0.0, 1.0),
        };
        let hi = if row.unit == Unit::Px {
            hi.min(25.0)
        } else {
            hi
        };
        let lo = if row.unit == Unit::Px {
            lo.max(-25.0)
        } else {
            lo
        };
        match &mut p.value {
            EffectValue::Float(v) if row.id != "mix" => {
                *v = Property::fixed(lo + (hi - lo) * next());
            }
            EffectValue::Bool(b) => *b = next() > 0.5,
            EffectValue::Curve(points) => {
                *points = vec![[0.0, 0.0], [0.4, 0.1 + 0.8 * next() as f32], [1.0, 1.0]];
            }
            EffectValue::Shape(points) => {
                *points = (0..19).map(|_| [next() as f32 * 0.6 - 0.3; 2]).collect();
            }
            EffectValue::Choice(c) if row.id != "blend" => {
                if let ParamKind::Choice { options, .. } = row.kind {
                    *c = (next() * options.len() as f64) as u32;
                }
            }
            EffectValue::Colour(c) => {
                for v in c.iter_mut().take(3) {
                    *v = Property::fixed(next());
                }
            }
            _ => {}
        }
    }
    Some(inst)
}

fn resolved(inst: lumit_core::model::EffectInstance) -> lumit_core::fx::params::ResolvedStack {
    lumit_core::fx::resolved::resolve_stack(
        &[inst],
        0.5,
        2000.0,
        1.0,
        &lumit_core::fx::markers::MarkerContext::NONE,
        std::sync::Arc::new(lumit_core::expression::ExpressionContext::detached()),
    )
}

fn drawn(
    fx: &FxEngine,
    ctx: &GpuContext,
    px: &[f32],
    side: u32,
    ops: &lumit_core::fx::params::ResolvedStack,
) -> (Vec<f32>, u32, u32) {
    let tex = lumit_gpu::fx::common::upload_linear_f32(ctx, px, side, side);
    let out = run_ops(
        fx,
        ctx,
        tex,
        side,
        side,
        ops,
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &[],
        &Side::NONE,
        &[],
        None,
        None,
    );
    let (w, h) = (out.width(), out.height());
    let px = lumit_gpu::fx::common::readback_linear_f32(ctx, &out, w, h).expect("readback");
    (px, w, h)
}

#[test]
fn an_effect_draws_a_cropped_picture_as_it_draws_the_whole_one() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let whole = art();
    let part = cut(&whole);
    let middle = |x: u32, y: u32| (((y + FROM) * SIDE + x + FROM) * 4) as usize;
    let mut far = Vec::new();
    for name in lumit_core::fx::crop_reach::LOCAL {
        let (mut worst, mut changed) = ((0.0f32, 0u32, 0u32, [0u32; 3]), false);
        for seed in 0..6 {
            let Some(inst) = dressed(name, seed) else {
                continue;
            };
            let ops = resolved(inst);
            let Some([rx, ry]) = lumit_core::fx::crop_reach::crop_reach(&ops) else {
                continue;
            };
            let m = rx.max(ry).ceil() as u32 + 1;
            if ops.is_empty() || m * 2 + 16 > CUT {
                continue;
            }
            let (a, aw, ah) = drawn(fx, &ctx, &whole, SIDE, &ops);
            let mut from_part = ops.clone();
            from_part.set_corner([FROM; 2]);
            let (b, bw, bh) = drawn(fx, &ctx, &part, CUT, &from_part);
            let (ax, ay) = ((aw - SIDE) / 2 + FROM, (ah - SIDE) / 2 + FROM);
            let (bx, by) = ((bw - CUT) / 2, (bh - CUT) / 2);
            for y in m..CUT - m {
                for x in m..CUT - m {
                    let i = (((y + ay) * aw + x + ax) * 4) as usize;
                    let j = (((y + by) * bw + x + bx) * 4) as usize;
                    for c in 0..4 {
                        changed |= (a[i + c] - whole[middle(x, y) + c]).abs() > 0.01;
                        let d = (a[i + c] - b[j + c]).abs();
                        if d > worst.0 {
                            worst = (d, seed, m, [x, y, c as u32]);
                        }
                    }
                }
            }
        }
        if worst.0 > 1.0 / 512.0 || !changed {
            far.push(format!("{name} changed {changed} {worst:?}"));
        }
    }
    assert!(far.is_empty(), "{far:#?}");
}

#[test]
fn an_effect_leaves_an_empty_picture_empty() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let blank = vec![0.0; 64 * 64 * 4];
    let blended = |name: &str, seed: u32| {
        let mut inst = dressed(name, seed)?;
        for p in inst.params.iter_mut().filter(|p| p.id == "blend") {
            p.value = EffectValue::Choice(seed);
        }
        for p in inst.params.iter_mut().filter(|_| seed % 2 == 1) {
            if let EffectValue::Curve(points) = &mut p.value {
                points[0][1] = 0.3;
            }
        }
        Some(inst)
    };
    let fills = |name: &&str| {
        (0..24).filter_map(|seed| blended(name, seed)).any(|inst| {
            let ops = resolved(inst);
            let (px, ..) = drawn(ctx.fx(), &ctx, &blank, 64, &ops);
            let filled = px.iter().any(|v| *v != 0.0);
            let told = ops
                .iter()
                .any(|op| lumit_core::fx::crop_reach::fills_empty(&op));
            assert!(told || !filled, "{name} filled an empty picture");
            filled
        })
    };
    let filled: Vec<&str> = lumit_core::fx::crop_reach::LOCAL
        .into_iter()
        .filter(fills)
        .collect();
    assert_eq!(filled, ["curves", "matte_key"]);
}

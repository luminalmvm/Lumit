#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use lumit_core::anim::Property;
use lumit_core::expression::ExpressionContext;
use lumit_core::fx::{builtins, markers::MarkerContext, resolved::resolve_stack};
use lumit_core::model::EffectValue;
use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
use lumit_gpu::test_support::Lease;
use lumit_render::fxops::{run_ops, Side};

const W: u32 = 65;
const H: u32 = 49;
const MIDDLE: usize = ((H / 2 * W + W / 2) * 4) as usize;

fn picture() -> Vec<f32> {
    (0..W * H)
        .flat_map(|i| {
            let (x, y) = ((i % W) as f32 / W as f32, (i / W) as f32 / H as f32);
            [0.2 + 0.6 * x, 0.2 + 0.6 * y, 0.5, 1.0]
        })
        .collect()
}

fn draw(ctx: &Lease, name: &str, rows: &[(&str, f64)]) -> (Vec<f32>, Vec<f32>) {
    let mut inst =
        builtins::instantiate_for_raster(name, f64::from(W), f64::from(H)).expect("a built-in");
    for (id, to) in rows {
        for row in inst.params.iter_mut().filter(|p| p.id == *id) {
            match &mut row.value {
                EffectValue::Float(v) => *v = Property::fixed(*to),
                EffectValue::Choice(c) => *c = *to as u32,
                _ => {}
            }
        }
    }
    let ops = resolve_stack(
        std::slice::from_ref(&inst),
        0.5,
        (W as f32).hypot(H as f32),
        1.0,
        &MarkerContext::NONE,
        std::sync::Arc::new(ExpressionContext::detached()),
    );
    let drawn = run_ops(
        ctx.fx(),
        ctx,
        upload_linear_f32(ctx, &picture(), W, H),
        W,
        H,
        &ops,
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
    let mut reference = picture();
    for op in ops.iter() {
        op.def.apply_cpu(&mut reference, W, H, op.params);
    }
    let drawn = readback_linear_f32(ctx, &drawn, W, H).expect("read back");
    (drawn, reference)
}

#[test]
fn an_effect_centred_on_a_pixel_draws_that_pixel() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let cases: [(&str, &[(&str, f64)]); 5] = [
        ("polar_coordinates", &[]),
        ("radial_wipe", &[("completion", 30.0), ("feather", 4.0)]),
        ("iris_wipe", &[]),
        (
            "gradient",
            &[
                ("shape", 2.0),
                ("start_x", 32.5),
                ("start_y", 24.5),
                ("end_x", 60.0),
                ("end_y", 40.0),
            ],
        ),
        ("radio_waves", &[("centre_x", 32.5), ("centre_y", 24.5)]),
    ];
    let mut wrong = Vec::new();
    for (name, rows) in cases {
        let (drawn, reference) = draw(&ctx, name, rows);
        let (got, want) = (&drawn[MIDDLE..MIDDLE + 4], &reference[MIDDLE..MIDDLE + 4]);
        let near = got.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.02);
        if !near || drawn.iter().any(|v| !v.is_finite()) {
            wrong.push(format!("{name}: {got:?}, not {want:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_flare_keeps_its_parts_when_its_light_is_in_the_exact_middle() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    for name in ["sprite_flare", "lens_flare"] {
        let lit = |x: f64| {
            let rows = [
                ("centre_x", 32.5),
                ("centre_y", 24.5),
                ("light_x", x),
                ("light_y", 24.5),
            ];
            let (drawn, _) = draw(&ctx, name, &rows);
            let whole: f64 = drawn.iter().map(|v| f64::from(*v)).sum();
            (whole, f64::from(drawn[MIDDLE]))
        };
        let (at, beside) = (lit(32.5), lit(32.51));
        let near = |a: f64, b: f64, by: f64| (a - b).abs() < b.abs() * by;
        assert!(
            near(at.0, beside.0, 0.02) && near(at.1, beside.1, 0.05),
            "{name}: {at:?} in the middle, {beside:?} beside it"
        );
    }
}

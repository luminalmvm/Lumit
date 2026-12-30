use super::*;
use lumit_core::fx::effects::scanlines::lit;

#[test]
fn scanlines_draws_the_same_rows_on_every_card() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (1u32, 4320u32);
    let white = vec![1.0f32; (w * h * 4) as usize];
    let tex = upload_linear_f32(&ctx, &white, w, h);
    for period in 1..=19u32 {
        for interlace in [false, true] {
            let want = |y: u32| {
                let (line, into) = ((2 * y + 1) / (2 * period), (2 * y + 1) % (2 * period));
                (into < period) != (interlace && line % 2 != 0)
            };
            let op = ScanlinesOp {
                intensity: 1.0,
                period_px: period as f32,
                roll_px: 0.0,
                interlace,
                mix: 1.0,
                rows: [1.0, 0.0],
            };
            let out = ctx.fx().scanlines(&ctx, &tex, w, h, None, &op);
            let drawn = readback_linear_f32(&ctx, &out, w, h).unwrap();
            let card = |y: u32| drawn[(y * w * 4) as usize] > 0.5;
            let cpu = |y: u32| lit(y, 0.0, period as f32, interlace, [1.0, 0.0]) > 0.5;
            let off: Vec<u32> = (0..h)
                .filter(|y| card(*y) != want(*y) || cpu(*y) != want(*y))
                .collect();
            assert!(off.is_empty(), "every {period} rows, {interlace}: {off:?}");
        }
    }
}

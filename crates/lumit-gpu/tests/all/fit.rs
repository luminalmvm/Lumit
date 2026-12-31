#![allow(clippy::expect_used)]

use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
use lumit_gpu::fx::fit_centred;

#[test]
fn a_picture_of_another_depth_keeps_it_when_its_frame_grows() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    const SHARE: f32 = 0.001;
    let mut bad = Vec::new();
    for (made, project) in [(16, 8), (16, 32), (32, 16), (32, 8)] {
        ctx.set_working_bits(made);
        let src = upload_linear_f32(&ctx, &[SHARE; 4 * 4 * 4], 4, 4);
        ctx.set_working_bits(project);
        let grown = fit_centred(&ctx, src, 8, 6);
        let seen = readback_linear_f32(&ctx, &grown, 8, 6).expect("readback");
        for (i, v) in seen.iter().enumerate() {
            let (x, y) = (i / 4 % 8, i / 4 / 8);
            let inside = (2..6).contains(&x) && (1..5).contains(&y);
            if (v - if inside { SHARE } else { 0.0 }).abs() > 1e-5 {
                bad.push((made, project, x, y, *v));
            }
        }
    }
    ctx.set_working_bits(16);
    assert!(bad.is_empty(), "{bad:?}");
}

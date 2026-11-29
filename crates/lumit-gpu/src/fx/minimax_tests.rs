use super::common::*;
use super::tests::{corpus, worst_diff};

#[test]
fn wgsl_minimax_matches_the_cpu_oracle() {
    use lumit_core::fx::effects::minimax::{minimax, Minimax};
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (96u32, 64u32);
    let img = corpus(w, h);
    let cases = [
        (0, 1.0, 0, 0, true, 100.0, 0.0, 90.0),
        (0, 7.0, 2, 0, true, 100.0, 0.0, 90.0),
        (1, 13.0, 2, 0, false, 100.0, 0.0, 90.0),
        (2, 6.0, 1, 0, false, 100.0, 0.0, 90.0),
        (3, 3.0, 3, 1, true, 70.0, 0.0, 90.0),
        (1, 29.0, 4, 1, false, 100.0, 0.0, 90.0),
        (0, 60.0, 5, 0, false, 100.0, 0.0, 90.0),
        (0, 20.0, 0, 0, true, 100.0, 100.0, 90.0),
        (1, 90.0, 2, 1, false, 100.0, 100.0, 33.0),
        (2, 24.0, 0, 0, true, 100.0, 40.0, -125.0),
    ];
    for (n, &(operation, radius, channels, shape, keep_edges, mix, directional, angle)) in
        cases.iter().enumerate()
    {
        let p = Minimax {
            operation,
            radius,
            angle,
            directional,
            channels,
            shape,
            keep_edges,
            mix,
        }
        .packed();
        let mut cpu = img.clone();
        minimax(&mut cpu, w, h, &p);
        let op = super::minimax::MinimaxOp {
            radius: p.radius,
            along: p.along(),
            first_max: p.first_max,
            second_max: p.second_max,
            picked: p.picked,
            round: p.round,
            keep_edges: p.keep_edges,
            mix: p.mix,
        };
        let tex = upload_linear_f32(&ctx, &img, w, h);
        let out = fx.minimax(&ctx, &tex, w, h, &op);
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        assert!(worst < 4e-3, "case {n}: worst difference {worst}");
        assert_ne!(gpu, img, "case {n}: minimax must change something");
    }
}

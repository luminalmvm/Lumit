use super::clone_deformer::{CloneDeformerKernels, CloneDeformerOp, Deform};
use super::common::*;
use super::tests::worst_diff;

#[test]
fn wgsl_round_corners_match_the_cpu_oracle() {
    use lumit_core::fx::effects::clone_deformer::round::rounded;
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (210u32, 150u32);
    let alpha: Vec<f32> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as f32, (i / w) as f32);
            let bar = (12.0..198.0).contains(&x) && (50.0..81.0).contains(&y);
            let post = (100.0..131.0).contains(&x) && (4.0..140.0).contains(&y);
            let gem = (x - 40.0).abs() + (y - 116.0).abs() < 27.0;
            f32::from(u8::from(bar || post || gem))
        })
        .collect();
    let img: Vec<f32> = alpha
        .iter()
        .flat_map(|&a| [0.5 * a, 0.25 * a, a, a])
        .collect();
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let mut kernels = CloneDeformerKernels::new(&ctx);
    for radius in [3.0, 12.5, 40.0, 300.0] {
        let cpu: Vec<f32> = rounded(&alpha, w, h, radius)
            .iter()
            .flat_map(|&a| [0.5 * a, 0.25 * a, a, a])
            .collect();
        let op = CloneDeformerOp {
            deform: Deform::Round { radius },
            vector: false,
            mix: 1.0,
            other: None,
            edge: None,
            finished: false,
            other_edge: None,
        };
        let out = kernels.run(&ctx, &tex, w, h, &op);
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        assert!(worst < 4e-3, "radius {radius}: worst difference {worst}");
        assert_ne!(gpu, img, "radius {radius}: the corners must round");
    }
}

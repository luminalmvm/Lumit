use super::*;

#[test]
fn a_runaway_blur_stops_at_the_widest() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (32u32, 32u32);
    let tex = upload_linear_f32(&ctx, &smooth_corpus(w, h), w, h);
    let read = |out: &wgpu::Texture| readback_linear_f32(&ctx, out, w, h).unwrap();
    let streak = |length_px: f32| {
        let op = DirBlurOp {
            dx: 1.0,
            dy: 0.0,
            length_px,
            edge: 0,
            mix: 1.0,
        };
        read(&fx.dir_blur(&ctx, &tex, w, h, None, &op))
    };
    assert_eq!(streak(1e6), streak(1e5));
    let blur = |radius_px: f32, matte: Option<&wgpu::Texture>| {
        let op = BlurOp {
            radius_px,
            edge: 0,
            mix: 1.0,
        };
        read(&fx.blur(&ctx, &tex, w, h, matte, &op))
    };
    assert_eq!(blur(1e6, None), blur(1e5, None));
    assert_eq!(blur(1e6, Some(&tex)), blur(1e5, Some(&tex)));
}

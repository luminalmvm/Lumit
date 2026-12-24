use super::*;

#[test]
fn skipping_the_smoothing_where_no_edge_needs_it_keeps_the_picture() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let samples = ctx.sample_count(8);
    if samples == 1 {
        return;
    }
    let (w, h) = (96u32, 64u32);
    let painted = |seed: u32| {
        let px: Vec<u8> = (0..w * h * 4)
            .map(|i| ((i.wrapping_mul(2_654_435_761) ^ seed) >> 13) as u8)
            .collect();
        let src = ctx.colour().upload_srgb8(&ctx, &px, w, h);
        ctx.colour().linearise(&ctx, &src)
    };
    let pictures = [3, 77, 1234, 98_765].map(painted);
    let size = (w as f32, h as f32);
    let layers = || {
        let mut placed = pictures.each_ref().map(|t| bare(t, size));
        placed[1].position = (12.0, -9.0);
        placed[1].opacity = 60.0;
        placed[2].scale = (131.0, 157.0);
        placed[2].position = (-7.3, -4.9);
        placed[2].blend = Blend::Overlay;
        placed[2].opacity = 45.0;
        placed[3].anchor = (48.0, 32.0);
        placed[3].position = (48.0, 32.0);
        placed[3].scale = (300.0, 300.0);
        placed[3].rotation_deg = 31.0;
        placed[3].blend = Blend::Add;
        placed[3].opacity = 30.0;
        placed.to_vec()
    };
    let draw = |layers: &[CompositeLayer<'_>]| {
        let tex = ctx.compositor().composite_seeded(
            &ctx,
            w,
            h,
            [0.1, 0.0, 0.2, 0.5],
            layers,
            None,
            None,
            1.0,
            samples,
            None,
        );
        crate::fx::common::readback_linear_f32(&ctx, &tex, w, h).unwrap()
    };
    let without = draw(&layers());
    let mut unseen = layers();
    let mut hidden = rotated_quad(&pictures[0], 40.0, 12.0);
    hidden.opacity = 0.0;
    unseen.push(hidden);
    let smoothed = draw(&unseen);
    let apart = without
        .iter()
        .zip(&smoothed)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(apart <= 1.0 / 1024.0, "{apart}");
}

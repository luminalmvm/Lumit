use super::{readback_linear_f32, upload_linear_f32};
use lumit_core::fx::effects::turbiniu::Turbiniu;
use lumit_core::fx::params::{CurvePoints, Params};
use lumit_core::fx::registry::EffectMetadata;
use lumit_core::mask::MaskPolyline;

#[test]
fn turbiniu_draws_over_the_layer() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (16u32, 16u32);
    let img: Vec<f32> = (0..w * h).flat_map(|_| [0.25f32, 0.5, 0.75, 1.0]).collect();
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let white = |x: f32, y: f32| [x, y, 1.0, 1.0, 1.0, 1.0, 0.0, -1.0, 1.0, -1e6, -1e6];
    let plain = crate::fx::turbiniu::TurbiniuStyle::default();
    let square = [
        white(0.0, 0.0),
        white(8.0, 0.0),
        white(0.0, 16.0),
        white(8.0, 0.0),
        white(8.0, 16.0),
        white(0.0, 16.0),
    ];
    let px = |out: &[f32], x: u32| {
        let i = ((8 * w + x) * 4) as usize;
        [out[i], out[i + 1], out[i + 2], out[i + 3]]
    };
    let close = |a: [f32; 4], b: [f32; 4]| a.iter().zip(&b).all(|(p, q)| (p - q).abs() < 2e-3);

    let none = fx.turbiniu(&ctx, &tex, &[], false, 1.0, &plain);
    let none = readback_linear_f32(&ctx, &none, w, h).unwrap();
    assert_eq!(none, img, "no strokes leave the layer as it was");

    let full = fx.turbiniu(&ctx, &tex, &square, false, 1.0, &plain);
    let full = readback_linear_f32(&ctx, &full, w, h).unwrap();
    assert!(
        close(px(&full, 4), [1.0, 1.0, 1.0, 1.0]),
        "{:?}",
        px(&full, 4)
    );
    assert!(
        close(px(&full, 12), [0.25, 0.5, 0.75, 1.0]),
        "{:?}",
        px(&full, 12)
    );

    let half = fx.turbiniu(&ctx, &tex, &square, false, 0.5, &plain);
    let half = readback_linear_f32(&ctx, &half, w, h).unwrap();
    assert!(
        close(px(&half, 4), [0.625, 0.75, 0.875, 1.0]),
        "{:?}",
        px(&half, 4)
    );
    assert!(
        close(px(&half, 12), [0.25, 0.5, 0.75, 1.0]),
        "{:?}",
        px(&half, 12)
    );

    let added = fx.turbiniu(&ctx, &tex, &square, true, 1.0, &plain);
    let added = readback_linear_f32(&ctx, &added, w, h).unwrap();
    assert!(
        close(px(&added, 4), [1.25, 1.5, 1.75, 1.0]),
        "{:?}",
        px(&added, 4)
    );

    let twice: Vec<_> = square.iter().chain(&square).copied().collect();
    let capped = crate::fx::turbiniu::TurbiniuStyle {
        add_up_to: 1.3,
        ..plain
    };
    let capped = fx.turbiniu(&ctx, &tex, &twice, true, 1.0, &capped);
    let capped = readback_linear_f32(&ctx, &capped, w, h).unwrap();
    assert!(
        close(px(&capped, 4), [1.55, 1.8, 2.05, 1.0]),
        "{:?}",
        px(&capped, 4)
    );

    let guide = MaskPolyline {
        points: vec![[0.0, 8.5], [16.0, 8.5]],
        arc: vec![0.0, 16.0],
        ..Default::default()
    };
    let constant = CurvePoints::sanitised(&[[0.0, 1.0], [1.0, 1.0]]);
    let stroke = Turbiniu {
        iterations: 1,
        curve_segments: 1,
        edge: 1,
        mask_1_thickness: 8.0,
        mask_1_thickness_ramp: constant,
        mask_1_opacity_ramp: constant,
        mask_1_feather: 1.0,
        clone_mask_1: true,
        ..Turbiniu::read(Params::EMPTY)
    };
    let line = stroke.geometry(&guide, &guide, 1.0, [w, h]);
    let style = crate::fx::turbiniu::TurbiniuStyle {
        soft: true,
        core_width: 0.5,
        core_strength: 0.5,
        core_colour: [0.0, 0.0, 0.0],
        ..plain
    };
    let soft = fx.turbiniu(&ctx, &tex, &line, false, 1.0, &style);
    let soft = readback_linear_f32(&ctx, &soft, w, h).unwrap();
    let [r, g, b] = lumit_core::oklab::mix([1.0; 3], style.core_colour, 0.5, style.core_mixing);
    assert!(close(px(&soft, 8), [r, g, b, 1.0]), "{:?}", px(&soft, 8));
}

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::{camera_matrix, MbSample};
use crate::fx::cloud::{CloudLayer, CloudLight, GasView};
use crate::fx::volumetric::lens::HazeLens;

const SIZE: u32 = 512;
const EYE: [f32; 3] = [256.0, 256.0, -2000.0];

fn cloud() -> CloudLayer {
    CloudLayer {
        from_box: [
            [3000.0, 0.0, 0.0],
            [0.0, 1200.0, 0.0],
            [0.0, 0.0, 600.0],
            [-900.0, -200.0, -600.0],
        ],
        coverage: 1.0,
        cloud_size: 200.0,
        towering: 1.0,
        rounding: 0.6,
        billows: 0.5,
        hardness: 0.5,
        detail: 0.5,
        detail_size: 50.0,
        density: 40.0,
        opacity: 1.0,
        seed: 3,
        wind_speed: 0.0,
        wind_direction: 0.0,
        evolution: 0.0,
        time: 0.0,
        sun: None,
        sun_elevation: 40.0,
        sun_direction: 20.0,
        sky_colour: [0.4, 0.6, 1.0],
        sky_light: 100.0,
        silver_lining: 0.0,
        softness: 0.0,
        quality: 0,
        endless: false,
        fade_distance: 0.0,
        variety: 0.0,
        anvil: 0.0,
        soft_base: 0.0,
        wisps: 0.0,
        streaks: 0.0,
        streak_direction: 0.0,
        ripples: 0.0,
        patchiness: 0.0,
        fine_detail: 0.0,
        contrast: 0.0,
        sun_colour: [1.0, 1.0, 1.0],
        blur: true,
        casts: false,
        accepts: false,
        hidden: false,
    }
}

#[test]
fn a_small_blurred_layer_has_the_same_cloud_before_it_as_one_across_the_frame() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let eye = (EYE[0], EYE[1], EYE[2]);
    let camera = camera_matrix(512.0, 512.0, 512.0, eye, (0.0, 0.0, 0.0));
    let paper = [40u8, 40, 40, 255].repeat(16);
    let paper = ctx.colour().upload_srgb8(&ctx, &paper, 4, 4);
    for lens in [
        None,
        Some(HazeLens {
            reach: 20.0,
            focus: 5.0,
        }),
    ] {
        let view = GasView {
            eye: EYE,
            right: [1.0, 0.0, 0.0],
            down: [0.0, 1.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            zoom: 512.0,
            comp: (512.0, 512.0),
            pixel: [1.0, 1.0, 0.0, 0.0],
            whole: [1.0, 1.0, 0.0, 0.0],
            lens,
        };
        let gas = ctx
            .fx()
            .cloud_gas(
                &ctx,
                (&view, &[]),
                (&[cloud()], &[None]),
                None,
                &CloudLight::Draft,
            )
            .unwrap();
        assert_eq!(gas.ahead(), lens.is_some());
        let smear = |scale: f32| {
            let samples = [760.0, 770.0].map(|x| MbSample {
                position: (x, 560.0),
                anchor: (100.0, 100.0),
                scale: (scale, scale),
                rotation_deg: 0.0,
                z: 500.0,
                rotation_x_deg: 0.0,
                rotation_y_deg: 0.0,
                pre: None,
            });
            let (texture, at) = ctx.compositor().motion_blur_average(
                &ctx,
                SIZE,
                SIZE,
                &paper,
                true,
                (200.0, 200.0),
                &samples,
                true,
                None,
                Some(camera),
                1.0,
                1,
                Some(&gas),
                None,
            );
            let px = ctx.colour().readback_linear_f32(&ctx, &texture).unwrap();
            (px, at)
        };
        let (small, at) = smear(100.0);
        let (across, full) = smear(4000.0);
        assert_eq!((at.x, at.y, at.w, at.h), (256.0, 256.0, 128.0, 128.0));
        assert_eq!((full.x, full.y, full.w, full.h), (0.0, 0.0, 512.0, 512.0));
        let (mut most, mut low, mut high) = (0.0f32, f32::MAX, f32::MIN);
        for y in 304..336usize {
            for x in 346..374usize {
                let a = &small[((y - 256) * 128 + x - 256) * 4..][..4];
                let b = &across[(y * 512 + x) * 4..][..4];
                for (a, b) in a.iter().zip(b) {
                    most = most.max((a - b).abs());
                }
                (low, high) = (low.min(a[1]), high.max(a[1]));
            }
        }
        assert!(high - low > 0.02, "the cloud is flat: {low} to {high}");
        assert!(most < 0.002, "{most} apart with the lens {lens:?}");
        if gas.ahead() {
            crate::stop::cut_short(false);
            let before = crate::stop::stop_when(Some(|| true));
            smear(4000.0);
            crate::stop::stop_when(before);
            assert!(crate::stop::cut_short(false), "a stopped cloud isn't short");
        }
    }
}

#[test]
fn a_blurred_cloud_drawn_a_sample_at_a_time_is_the_same_picture() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let view = |x: f32| GasView {
        eye: [EYE[0] + x, EYE[1], EYE[2]],
        right: [1.0, 0.0, 0.0],
        down: [0.0, 1.0, 0.0],
        forward: [0.0, 0.0, 1.0],
        zoom: 512.0,
        comp: (1100.0, 512.0),
        pixel: [1.0, 1.0, 0.0, 0.0],
        whole: [1.0, 1.0, 0.0, 0.0],
        lens: None,
    };
    let samples: Vec<_> = (0..5).map(|k| (view(k as f32 * 20.0), 0.0)).collect();
    let (now, clouds) = (view(0.0), [cloud()]);
    let gas = ctx
        .fx()
        .cloud_gas(
            &ctx,
            (&now, &samples),
            (&clouds, &[None]),
            None,
            &CloudLight::Draft,
        )
        .unwrap();
    assert_eq!(gas.samples, 5);
    let ground: Vec<f32> = [0.2, 0.1, 0.05, 1.0].repeat(1100 * 512);
    let below = crate::fx::common::upload_linear_f32(&ctx, &ground, 1100, 512);
    let draw = |cut: f64| {
        crate::test_support::cut_draws_at(Some(cut));
        let out = ctx
            .compositor()
            .gas_base(&ctx, &below, (1100, 512), None, &gas);
        crate::test_support::cut_draws_at(None);
        ctx.colour().readback_linear_f32(&ctx, &out).unwrap()
    };
    let whole = draw(1e12);
    assert!(whole != ground, "the cloud isn't drawn");
    for cut in [1.0, 1_200_000.0] {
        assert!(draw(cut) == whole, "in turns of {cut}");
    }
}

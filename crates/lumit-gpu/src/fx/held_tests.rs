use super::common::*;
use super::tests::{corpus, worst_diff, worst_f16_ulp};
use lumit_core::fx::cpu;

const W: u32 = 64;
const H: u32 = 48;

fn mattes() -> [(f32, Vec<f32>); 3] {
    [0.0, 0.5, 1.0].map(|k| (k, [k, k, k, 1.0].repeat((W * H) as usize)))
}

fn check(k: f32, img: &[f32], out: &[f32]) {
    if k == 0.0 {
        assert!(
            worst_diff(img, out) < 1e-3,
            "a black matte leaves the picture alone"
        );
    } else {
        assert!(worst_diff(img, out) > 1e-2, "matte {k} moves the picture");
    }
    if k == 1.0 {
        assert_eq!(&out[..4], &[0.0; 4], "a white matte clears the corner");
    }
}

#[test]
fn a_black_matte_keeps_the_picture_outside_a_bezier_warps_outline() {
    let img = corpus(W, H);
    let (l, t, r, b) = (16.0, 12.0, 48.0, 36.0);
    let along =
        |a: [f32; 2], b: [f32; 2], u: f32| [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
    let corners = [[l, t], [r, t], [r, b], [l, b]];
    let pts = std::array::from_fn(|i| {
        along(
            corners[i / 3],
            corners[(i / 3 + 1) % 4],
            (i % 3) as f32 / 3.0,
        )
    });
    let p = cpu::BezierWarpParams {
        pts,
        steps: 8,
        mix: 1.0,
        frame: [0.0; 4],
    };
    let ctx = crate::test_support::lease();
    for (k, matte) in mattes() {
        let mut out = img.clone();
        cpu::bezier_warp_matted(&mut out, W, H, &p, &matte);
        check(k, &img, &out);
        if let Some(ctx) = &ctx {
            let src = upload_linear_f32(ctx, &img, W, H);
            let held = upload_linear_f32(ctx, &matte, W, H);
            let op = super::patch_warp::BezierWarpOp {
                pts: p.pts,
                steps: p.steps,
                mix: p.mix,
                frame: p.frame,
            };
            let drawn = ctx.fx().bezier_warp(ctx, &src, W, H, Some(&held), &op);
            let gpu = readback_linear_f32(ctx, &drawn, W, H).unwrap();
            let worst = worst_diff(&out, &gpu);
            assert!(worst < 4e-3, "matte {k}: worst difference {worst}");
        }
    }
}

#[test]
fn a_black_matte_keeps_the_picture_past_a_corner_pins_horizon() {
    let img = corpus(W, H);
    let p = cpu::CornerPinParams {
        inv: [[0.02, 0.0, 0.0], [0.0, 0.02, 0.0], [0.05, 0.0, -1.0]],
        active: true,
        edge: 0,
        mix: 1.0,
    };
    let ctx = crate::test_support::lease();
    for (k, matte) in mattes() {
        let mut out = img.clone();
        cpu::corner_pin_matted(&mut out, W, H, &p, &matte);
        check(k, &img, &out);
        if let Some(ctx) = &ctx {
            let src = upload_linear_f32(ctx, &img, W, H);
            let held = upload_linear_f32(ctx, &matte, W, H);
            let op = super::distort::CornerPinOp {
                inv: p.inv,
                active: p.active,
                edge: p.edge,
                mix: p.mix,
            };
            let drawn = ctx.fx().corner_pin(ctx, &src, W, H, Some(&held), &op);
            let gpu = readback_linear_f32(ctx, &drawn, W, H).unwrap();
            let worst = worst_diff(&out, &gpu);
            assert!(worst < 4e-3, "matte {k}: worst difference {worst}");
        }
    }
}

#[test]
fn a_black_matte_keeps_the_picture_while_scanlines_roll_either_way() {
    let img = corpus(W, H);
    let matte = [0.0, 0.0, 0.0, 1.0].repeat((W * H) as usize);
    let ctx = crate::test_support::lease();
    for roll in [-90.0, 0.0, 90.0, 40_000.0] {
        let mut out = img.clone();
        cpu::scanlines_matted(
            &mut out,
            W,
            H,
            1.0,
            6.0,
            roll,
            false,
            1.0,
            &matte,
            [1.0, 0.0],
        );
        assert_eq!(out, img, "roll {roll}");
        if let Some(ctx) = &ctx {
            let src = upload_linear_f32(ctx, &img, W, H);
            let held = upload_linear_f32(ctx, &matte, W, H);
            let op = super::stylise::ScanlinesOp {
                intensity: 1.0,
                period_px: 6.0,
                roll_px: roll,
                interlace: false,
                mix: 1.0,
                rows: [1.0, 0.0],
            };
            let drawn = ctx.fx().scanlines(ctx, &src, W, H, Some(&held), &op);
            let gpu = readback_linear_f32(ctx, &drawn, W, H).unwrap();
            let worst = worst_diff(&out, &gpu);
            assert!(worst < 1e-3, "roll {roll}: worst difference {worst}");
        }
    }
}

#[test]
fn a_black_matte_keeps_the_frame_whichever_end_of_the_shutter_it_is_at() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let flat = |v: f32| {
        let px = [v, v, v, 1.0].repeat((W * H) as usize);
        upload_linear_f32(&ctx, &px, W, H)
    };
    let frames = [0.25, 0.5, 0.75].map(flat);
    for (anchor, want) in [(0.0, 0.25), (0.5, 0.5), (1.0, 0.75)] {
        let out = ctx
            .fx()
            .accumulate_with_shutter(&ctx, &frames, &flat(0.0), W, H, anchor);
        let px = readback_linear_f32(&ctx, &out, W, H).unwrap();
        assert!((px[0] - want).abs() < 2e-3, "anchor {anchor}: {}", px[0]);
        assert!(
            (px[3] - 1.0).abs() < 2e-3,
            "anchor {anchor}: alpha {}",
            px[3]
        );
    }
}

#[test]
fn scanlines_on_a_small_preview_match_the_cpu_oracle() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let img = corpus(W, H);
    let src = upload_linear_f32(&ctx, &img, W, H);
    for (period, roll, rows) in [
        (1.5, 0.0, [2.0, 0.0]),
        (0.75, -5.25, [4.0, 5.0]),
        (1.1, 2.0, [2.7, 1.5]),
    ] {
        let mut out = img.clone();
        cpu::scanlines_matted(&mut out, W, H, 0.8, period, roll, true, 1.0, &[], rows);
        let op = super::stylise::ScanlinesOp {
            intensity: 0.8,
            period_px: period,
            roll_px: roll,
            interlace: true,
            mix: 1.0,
            rows,
        };
        let drawn = ctx.fx().scanlines(&ctx, &src, W, H, None, &op);
        let gpu = readback_linear_f32(&ctx, &drawn, W, H).unwrap();
        let worst = worst_f16_ulp(&out, &gpu);
        assert!(worst <= 2, "{rows:?}: worst {worst} fp16 ULP");
        assert!(worst_diff(&out, &img) > 0.1, "{rows:?}: lines are drawn");
    }
}

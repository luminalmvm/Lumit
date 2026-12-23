use super::common::*;
use super::tests::{corpus, worst_diff};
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
        cpu::scanlines_matted(&mut out, W, H, 1.0, 6.0, roll, false, 1.0, &matte);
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
            };
            let drawn = ctx.fx().scanlines(ctx, &src, W, H, Some(&held), &op);
            let gpu = readback_linear_f32(ctx, &drawn, W, H).unwrap();
            let worst = worst_diff(&out, &gpu);
            assert!(worst < 1e-3, "roll {roll}: worst difference {worst}");
        }
    }
}

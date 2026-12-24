#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_gpu::fx::common::readback_linear_f32;
use lumit_gpu::fx::phys_draw::{
    exposure_gain, DrawCamera, DrawLight, DrawPipelines, LightBatch, Pose, EXPOSURE_FSTOP,
    EXPOSURE_ISO,
};

const W: u32 = 320;
const H: u32 = 200;
const F_PX: f32 = 240.0;
const WINDOW: f32 = 1.0 / 48.0;

fn camera() -> DrawCamera {
    let pose = Pose {
        pos: [0.0; 3],
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fwd: [0.0, 0.0, -1.0],
    };
    DrawCamera {
        open: pose,
        close: pose,
        shutter: [0.0, WINDOW],
        f_px: F_PX,
        centre: None,
        focus: 2.0,
        coc_k: 0.0,
        psf: 0.7,
        iris: lumit_gpu::fx::phys_draw::Iris::ROUND,
        depth: [0.0; 4],
        out: [0.0; 4],
    }
}

fn light(soft: bool) -> DrawLight {
    DrawLight {
        gain: exposure_gain(0.0, 0.0, EXPOSURE_ISO, EXPOSURE_FSTOP, 180.0, WINDOW),
        lod: 1.0,
        soft,
        feather: 0.0,
        blur_quality: 2,
        mix: 1.0,
        blend: 0,
        glow: lumit_gpu::fx::phys_draw::glow::Glow::NONE,
    }
}

fn frame(
    ctx: &lumit_gpu::GpuContext,
    pipes: &DrawPipelines,
    jobs: &[LightBatch],
    soft: bool,
) -> Vec<f32> {
    let sum = pipes.light_sum(ctx, W, H, false).unwrap();
    let buffer = pipes.jobs(ctx, jobs);
    let out = pipes
        .draw(
            ctx,
            &sum,
            &camera(),
            &light(soft),
            &buffer,
            jobs.len() as u32,
        )
        .unwrap();
    readback_linear_f32(ctx, &out, W, H).unwrap()
}

#[test]
fn a_still_particle_lays_down_its_area_times_exposure_and_frames_repeat() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let pipes = DrawPipelines::new(&ctx);
    let z = 2.0;
    let colour = [1.0, 0.5, 0.25];
    let gain = light(false).gain;
    for (radius_px, soft, tolerance, travel) in [
        (0.4, false, 0.002, 0.0),
        (1.2, false, 0.002, 0.0),
        (2.2, false, 0.002, 0.0),
        (9.0, false, 0.002, 0.0),
        (3.0, true, 0.006, 0.0),
        (40.0, true, 0.01, 0.0),
        (1.2, false, 0.002, 0.25),
        (6.0, false, 0.002, 0.3),
    ] {
        let d = 2.0 * radius_px * z / F_PX;
        let p0 = [0.1 - travel * 0.5, -0.05 + travel * 0.2, -z];
        let p1 = [0.1 + travel * 0.5, -0.05 - travel * 0.2, -z];
        let job = LightBatch::moving(p0, p1, colour, d, WINDOW);
        let picture = frame(&ctx, &pipes, &[job], soft);
        let s = F_PX / z;
        let area = std::f32::consts::FRAC_PI_4 * d * d * s * s;
        for c in 0..3 {
            let summed: f64 = picture.chunks_exact(4).map(|p| f64::from(p[c])).sum();
            let want = f64::from(colour[c] * area * gain * WINDOW);
            let err = (summed / want - 1.0).abs();
            assert!(
                err < tolerance,
                "radius {radius_px} px, soft {soft}, travel {travel}, channel {c}: {summed} for {want}"
            );
        }
        let peak = picture.chunks_exact(4).map(|p| p[0]).fold(0.0f32, f32::max);
        let alpha = picture.chunks_exact(4).map(|p| p[3]).fold(0.0f32, f32::max);
        assert!(
            (alpha - peak.min(1.0)).abs() < 1e-3,
            "alpha is the largest channel"
        );
    }

    let mut seed = 0x9e37_79b9u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 16_777_216.0
    };
    let jobs: Vec<LightBatch> = (0..20_000)
        .map(|_| {
            let p = [next() * 0.6 - 0.3, next() * 0.4 - 0.2, -1.5 - next()];
            let colour = [next() * 40.0, next() * 4.0, next() * 0.01];
            let travel = if next() < 0.5 { 0.0 } else { 0.2 * next() };
            let q = [
                p[0] + travel * (next() - 0.5),
                p[1] + travel * (next() - 0.5),
                p[2],
            ];
            LightBatch::moving(p, q, colour, 0.002 + next() * 0.06, WINDOW)
        })
        .collect();
    let first = frame(&ctx, &pipes, &jobs, false);
    assert!(first.iter().any(|v| *v > 1.0), "an HDR frame");
    assert!(
        first == frame(&ctx, &pipes, &jobs, false),
        "the same jobs give the same bytes"
    );
}

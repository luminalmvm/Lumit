#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lumit_core::fx::effects::cinematic_bars::{cinematic_bars, CinematicBars};
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
use lumit_gpu::fx::utility::CinematicBarsOp;

fn picture(w: u32, h: u32) -> Vec<f32> {
    let mut img = vec![0.0f32; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            let g = (x + y) as f32 / (w + h) as f32;
            img[i] = g * 0.8;
            img[i + 1] = (1.0 - g) * 0.8;
            img[i + 2] = 0.2;
            img[i + 3] = 0.8;
        }
    }
    img
}

#[test]
fn wgsl_cinematic_bars_matches_the_cpu_oracle() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (41u32, 31u32);
    let img = picture(w, h);
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let base = CinematicBars::read(Params::EMPTY);
    let mut closed = base;
    closed.amount = 0.0;
    closed.feather = 20.0;
    let mut letterbox = base;
    letterbox.colour = [0.9, 0.3, 0.1, 1.0];
    let mut pillar = base;
    pillar.aspect = 5;
    pillar.feather = 4.0;
    pillar.offset = 40.0;
    pillar.amount = 70.0;
    let mut forced = base;
    forced.aspect = 7;
    forced.custom_ratio = 0.8;
    forced.orientation = 2;
    let mut cut = base;
    cut.transparent = true;
    cut.feather = 3.0;
    let mut faint = base;
    faint.opacity = 50.0;
    faint.mix = 50.0;
    let whole = [0.0; 4];
    let inset = [4.0, 3.0, 33.0, 25.0];
    for (name, a, frame) in [
        ("closed", closed, whole),
        ("letterbox", letterbox, whole),
        ("pillarbox", pillar, whole),
        ("forced vertical", forced, whole),
        ("transparent", cut, whole),
        ("faint", faint, whole),
        ("letterbox on a grown picture", letterbox, inset),
        ("pillarbox on a grown picture", pillar, inset),
    ] {
        let mut p = a.packed();
        p.frame = frame;
        let mut cpu = img.clone();
        cinematic_bars(&mut cpu, w, h, &p);
        if name == "closed" {
            assert_eq!(
                cpu, img,
                "{name}: Amount 0 must leave the picture as it was"
            );
        } else {
            assert!(cpu != img, "{name}: must draw bars");
        }
        let op = CinematicBarsOp {
            ratio: p.ratio,
            amount: p.amount,
            orientation: p.orientation,
            offset: p.offset,
            band: p.band,
            fill: p.fill,
            opacity: p.opacity,
            mix: p.mix,
            frame: p.frame,
        };
        let out = fx.cinematic_bars(&ctx, &tex, w, h, &op);
        let gpu = readback_linear_f32(&ctx, &out, w, h).expect("readback");
        let worst = cpu
            .iter()
            .zip(&gpu)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 2e-3, "{name}: worst difference {worst}");
    }
}

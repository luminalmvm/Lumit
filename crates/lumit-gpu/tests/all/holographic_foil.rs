#![allow(clippy::expect_used)]

use lumit_core::fx::effects::hologram::Hologram;
use lumit_core::fx::effects::holographic_foil::HolographicFoil;
use lumit_core::fx::params::Params;
use lumit_core::fx::registry::EffectMetadata;
use lumit_gpu::fx::common::{readback_linear_f32, upload_linear_f32};
use lumit_gpu::fx::hologram::HologramOp;
use lumit_gpu::fx::holographic_foil::HolographicFoilOp;

const W: u32 = 96;
const H: u32 = 64;

const SHATTER: u32 = 1;
const SPARKLE: u32 = 3;

const NO_SCRATCHES: f32 = 0.0;
const UNSEEN_SCRATCHES: f32 = 1e-6;
const SCRATCHES: f32 = 2.0;

const SAME: f32 = 0.002;

#[test]
fn sharing_work_between_pixels_keeps_the_picture() {
    let Some(ctx) = lumit_gpu::test_support::lease() else {
        lumit_gpu::no_adapter();
        return;
    };
    let grey = vec![[0.4f32, 0.5, 0.6, 1.0]; (W * H) as usize].concat();
    let src = upload_linear_f32(&ctx, &grey, W, H);
    let foil = |material: u32, relief: f32| {
        let mut f = HolographicFoil::read(Params::EMPTY);
        (f.material, f.relief_source, f.relief) = (material, 0, relief);
        f.relief_scale = 0.1;
        let op = HolographicFoilOp {
            material: f.material,
            rows: f.packed(Params::EMPTY, W, H).blocks,
            matte: None,
            height_map: None,
            foil_mask: None,
            direction_map: None,
            pitch_map: None,
            environment: None,
        };
        ctx.fx().holographic_foil(&ctx, &src, W, H, &op)
    };
    let hologram = |relief: f32| {
        let mut f = Hologram::read(Params::EMPTY);
        (f.relief_source, f.relief) = (0, relief);
        let op = HologramOp {
            rows: f.packed(Params::EMPTY, W, H).blocks,
            matte: None,
            height_map: None,
            environment: None,
            depth_map: None,
            backdrop: None,
        };
        ctx.fx().hologram(&ctx, &src, W, H, &op)
    };
    let apart = |a: &wgpu::Texture, b: &wgpu::Texture| {
        let read = |t| readback_linear_f32(&ctx, t, W, H).expect("a picture");
        let (a, b) = (read(a), read(b));
        a.iter()
            .zip(&b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    };
    for (what, alone, shared) in [
        (
            "Sparkle",
            foil(SPARKLE, NO_SCRATCHES),
            foil(SPARKLE, UNSEEN_SCRATCHES),
        ),
        (
            "Hologram",
            hologram(NO_SCRATCHES),
            hologram(UNSEEN_SCRATCHES),
        ),
    ] {
        assert!(apart(&src, &alone) > 0.1, "{what} drew nothing");
        let far = apart(&alone, &shared);
        assert!(far < SAME, "{what}: {far} apart");
    }
    let scratches = apart(&foil(SHATTER, NO_SCRATCHES), &foil(SHATTER, SCRATCHES));
    assert!(scratches > SAME, "Shatter lost its scratches: {scratches}");
}

use super::common::*;
use super::tests::{corpus, worst_f16_ulp};
use super::vignette::{LensVignetteOp, VignetteOp};
use lumit_core::fx::optics::vignette::{self as lens_vignette, Lens};

#[test]
fn wgsl_vignette_matches_the_cpu_oracle() {
    let near = |got: f32, want: f64| {
        assert!(
            (f64::from(got) - want).abs() <= 1e-4 * want.abs().max(1e-3),
            "{got} against {want}"
        )
    };
    let lens = |natural: f32, falloff: f32| Lens {
        natural,
        falloff,
        aspect: 1.0,
        clip: 0.0,
        reach: 0.9,
        plateau: 0.7,
    };
    let clipped = |clip: f32| Lens {
        clip,
        ..lens(1.0, 0.5)
    };
    for (l, nx, ny, want) in [
        (lens(0.5, 1.0), 1.0, 0.0, 0.625),
        (lens(1.0, 1.0), 0.2, 0.0, 0.924_556_213_017_751_4),
        (lens(0.5, 1.0), 0.3, 0.0, 0.920_839_996_633_28),
        (lens(1.0, 0.180_046_3), 0.9, 0.0, 0.949_483_253_765_388),
        (lens(2.0, 2.0), 0.1, 0.0, 0.849_112_426_035_502_7),
        (clipped(0.7), 0.4, 0.0, 0.852_002_428_521_928_3),
        (
            Lens {
                natural: 0.0,
                ..clipped(1.0)
            },
            0.4,
            0.0,
            0.887_894_038_127_596_9,
        ),
        (
            Lens {
                reach: 1.2,
                plateau: 0.3,
                ..clipped(0.5)
            },
            0.2,
            0.0,
            0.922_404_615_684_795_4,
        ),
        (clipped(0.7), 0.375, 0.210_937_5, 0.814_844_135_750_679_4),
        (
            Lens {
                aspect: 0.625,
                ..lens(1.0, 0.5)
            },
            0.0,
            539.0 / 960.0,
            0.941_161_301_864_526_1,
        ),
    ] {
        near(l.factor(nx, ny), want);
    }
    near(lens_vignette::pupil(0.5, 0.9, 0.7), 0.742_145_061_754_175_5);
    near(lens_vignette::pupil(0.2, 0.9, 0.0), 0.772_060_556_182_308_2);
    near(
        lens_vignette::pupil(0.5, 1.2, 0.3),
        0.370_726_034_330_360_17,
    );
    near(lens_vignette::pupil(0.7 / 2.43 - 1e-4, 0.9, 0.7), 1.0);
    near(lens_vignette::pupil(2.7 / 2.43 + 1e-4, 0.9, 0.7), 0.0);
    near(lens_vignette::clip_at_fstop(0.4, 1.4), 0.8);
    near(lens_vignette::clip_at_fstop(0.4, 0.5), 1.0);

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (32u32, 24u32);
    let img = corpus(w, h);
    let neutral = VignetteOp {
        amount: 0.0,
        radius: 0.75,
        softness: 0.5,
        roundness: 1.0,
        ramp: 1.0,
        power: false,
        mix: 1.0,
        lens: None,
    };
    for (name, op) in [
        ("neutral", neutral),
        (
            "tight-circular",
            VignetteOp {
                amount: 1.0,
                radius: 0.3,
                softness: 0.1,
                roundness: 1.0,
                ramp: 1.0,
                power: false,
                mix: 1.0,
                lens: None,
            },
        ),
        (
            "soft-elliptical",
            VignetteOp {
                amount: 0.6,
                radius: 0.5,
                softness: 0.4,
                roundness: 0.0,
                ramp: 1.0,
                power: false,
                mix: 1.0,
                lens: None,
            },
        ),
        (
            // Softness > 1 is a legal, wider feather — the kernel does not
            // clamp it to 1, so CPU/GPU parity must hold for it too.
            "wide-feather",
            VignetteOp {
                amount: 0.9,
                radius: 0.3,
                softness: 1.6,
                roundness: 1.0,
                ramp: 1.0,
                power: false,
                mix: 1.0,
                lens: None,
            },
        ),
        (
            "mixed",
            VignetteOp {
                amount: 0.8,
                radius: 0.6,
                softness: 0.3,
                roundness: 0.5,
                ramp: 2.0,
                power: false,
                mix: 0.5,
                lens: None,
            },
        ),
        (
            "mix-zero",
            VignetteOp {
                amount: 0.9,
                radius: 0.2,
                softness: 0.05,
                roundness: 1.0,
                ramp: 1.0,
                power: false,
                mix: 0.0,
                lens: None,
            },
        ),
        (
            "power",
            VignetteOp {
                amount: 0.37,
                radius: 0.0,
                softness: 1.414,
                roundness: 0.0,
                ramp: 2.92,
                power: true,
                ..neutral
            },
        ),
        (
            "lens-natural",
            VignetteOp {
                lens: Some(LensVignetteOp {
                    natural: 1.0,
                    falloff: 1.5,
                    aspect: 1.0,
                    clip: 0.0,
                    reach: 0.9,
                    plateau: 0.7,
                }),
                ..neutral
            },
        ),
        (
            "lens-clip",
            VignetteOp {
                mix: 0.7,
                lens: Some(LensVignetteOp {
                    natural: 0.6,
                    falloff: 0.5,
                    aspect: 1.4,
                    clip: lens_vignette::clip_at_fstop(0.8, 1.4),
                    reach: 0.9,
                    plateau: 0.4,
                }),
                ..neutral
            },
        ),
    ] {
        let mut cpu = img.clone();
        match op.lens {
            Some(l) => lens_vignette::apply_cpu(
                &mut cpu,
                w,
                h,
                &Lens {
                    natural: l.natural,
                    falloff: l.falloff,
                    aspect: l.aspect,
                    clip: l.clip,
                    reach: l.reach,
                    plateau: l.plateau,
                },
                op.mix,
            ),
            None => lumit_core::fx::cpu::vignette(
                &mut cpu,
                w,
                h,
                op.amount,
                op.radius,
                op.softness,
                op.roundness,
                op.ramp,
                op.power,
                op.mix,
            ),
        }

        let tex = upload_linear_f32(&ctx, &img, w, h);
        let out = fx.vignette(&ctx, &tex, w, h, &op);
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();

        let worst = worst_f16_ulp(&cpu, &gpu);
        note!("vignette {name}: worst {worst} ulp");
        assert!(worst <= 2, "{name}: worst {worst} fp16 ULP");
        if name == "neutral" || name == "mix-zero" {
            assert_eq!(gpu, img, "{name}: must be the bit-exact identity");
        }

        let out2 = fx.vignette(&ctx, &tex, w, h, &op);
        let gpu2 = readback_linear_f32(&ctx, &out2, w, h).unwrap();
        assert_eq!(gpu, gpu2, "GPU vignette must be bit-stable");
    }
}

use super::common::*;
use super::lens_aberrations::LensAberrationsOp;
use super::tests::{corpus, worst_diff};
use lumit_core::fx::optics::seidel::{self, Seidel};

fn op(s: &Seidel, w: u32, h: u32) -> LensAberrationsOp {
    LensAberrationsOp {
        spherical: s.spherical,
        split: s.split,
        coma: s.coma,
        astig_x: s.astig_x,
        astig_y: s.astig_y,
        field: s.field,
        squeeze: s.squeeze,
        pupil: s.pupil,
        count: s.count,
        taps_lie_apart: s.taps_lie_apart(),
        mix: s.mix,
        half: 0.5 * (w as f32).hypot(h as f32),
    }
}

#[test]
fn wgsl_lens_aberrations_matches_the_cpu_oracle() {
    assert_eq!(seidel::fstop_scales(1.4), [8.0, 4.0, 2.0]);
    assert_eq!(seidel::fstop_scales(2.8), [1.0, 1.0, 1.0]);
    assert_eq!(super::lens_aberrations::HALVINGS, seidel::HALVINGS);

    let (pupil, count) = seidel::pupil(24);
    let none = Seidel {
        spherical: 0.0,
        split: 0.0,
        coma: 0.0,
        astig_x: 0.0,
        astig_y: 0.0,
        field: 0.0,
        squeeze: 1.0,
        pupil,
        count,
        mix: 1.0,
    };

    let (w, h) = (65u32, 65u32);
    let mut spot = vec![0.0f32; (w * h * 4) as usize];
    let mid = ((32 * w + 32) * 4) as usize;
    spot[mid..mid + 4].copy_from_slice(&[1.0; 4]);
    let mut out = spot.clone();
    seidel::apply_cpu(
        &mut out,
        w,
        h,
        &Seidel {
            spherical: 6.0,
            ..none
        },
    );
    let (mut sum, mut xx, mut yy) = (0.0f64, 0.0f64, 0.0f64);
    for (i, px) in out.chunks_exact(4).enumerate() {
        let (x, y) = ((i as u32 % w) as f64 - 32.0, (i as u32 / w) as f64 - 32.0);
        let v = f64::from(px[1]);
        sum += v;
        xx += v * x * x;
        yy += v * y * y;
    }
    assert!((sum - 1.0).abs() < 1e-4, "spherical keeps energy: {sum}");
    assert!(
        (xx / yy - 1.0).abs() < 0.05,
        "spherical is round: {xx} {yy}"
    );

    let mut spot = vec![0.0f32; (w * h * 4) as usize];
    spot[mid..mid + 4].copy_from_slice(&[1.0; 4]);
    seidel::apply_cpu(
        &mut spot,
        w,
        h,
        &Seidel {
            spherical: 12.0,
            ..none
        },
    );
    let at = |x: u32, y: u32| spot[((y * w + x) * 4) as usize];
    let peak = |x: u32, y: u32| {
        (0..9).all(|k| k == 4 || at(x, y) > at(x + k % 3 - 1, y + k / 3 - 1) + 1e-3)
    };
    let peaks = (1..h - 1)
        .flat_map(|y| (1..w - 1).map(move |x| (x, y)))
        .filter(|&(x, y)| peak(x, y))
        .count();
    assert_eq!(peaks, 1, "a point spreads into one spot, not one per tap");

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (45u32, 27u32);
    let img = corpus(w, h);
    for (name, s) in [
        ("identity", none),
        (
            "spherical, coma, astigmatism",
            Seidel {
                spherical: 1.5,
                coma: -1.2,
                astig_y: 3.0,
                ..none
            },
        ),
        (
            "split, tangential, field, squeeze",
            Seidel {
                spherical: 2.0,
                split: 0.6,
                coma: 0.8,
                astig_x: 2.5,
                field: 1.5,
                squeeze: 1.5,
                mix: 0.7,
                ..none
            },
        ),
        (
            "taps far apart",
            Seidel {
                spherical: 9.0,
                split: -0.4,
                coma: -6.0,
                astig_y: 14.0,
                field: 5.0,
                squeeze: 1.3,
                ..none
            },
        ),
    ] {
        let mut cpu = img.clone();
        seidel::apply_cpu(&mut cpu, w, h, &s);
        let tex = upload_linear_f32(&ctx, &img, w, h);
        let out = fx.lens_aberrations(&ctx, &tex, w, h, &op(&s, w, h));
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        note!("lens aberrations {name}: worst {worst}");
        assert!(worst <= 6.0 / 512.0, "{name}: worst {worst}");
        if s.is_identity() {
            assert_eq!(gpu, img, "{name}: must be the bit-exact identity");
        }
    }
}

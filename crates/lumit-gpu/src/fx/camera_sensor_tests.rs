use super::camera_sensor::CameraSensorOp;
use super::common::*;
use super::tests::{corpus, worst_diff};
use lumit_core::fx::optics::sensor::{self, Sensor, AP1_TO_REC709, GREY, REC709_TO_AP1};

fn op(s: &Sensor) -> CameraSensorOp {
    CameraSensorOp {
        to_ap1: REC709_TO_AP1,
        from_ap1: AP1_TO_REC709,
        gains: s.gains,
        clip: s.clip,
        hue_path: s.hue_path,
        purity: s.purity,
        shot: s.shot,
        read: s.read,
        chroma: s.chroma,
        inv_size: s.inv_size,
        inv_chroma_size: s.inv_chroma_size,
        seed: s.seed,
        tick: s.tick,
        low_pass: s.low_pass,
        dust: s.dust,
        dust_depth: s.dust_depth,
        origin: s.origin,
        debayer: s.debayer,
        kernel: sensor::kernel(s.model),
        mix: s.mix,
    }
}

fn flat(w: u32, h: u32, v: f32) -> Vec<f32> {
    [v, v, v, 1.0].repeat((w * h) as usize)
}

#[test]
fn wgsl_camera_sensor_matches_the_cpu_oracle() {
    let clean = Sensor {
        gains: [1.0; 3],
        clip: GREY * 3f32.exp2(),
        hue_path: 0.0,
        purity: 0.0,
        shot: 0.0,
        read: 0.0,
        chroma: 0.0,
        inv_size: 1.0,
        inv_chroma_size: 0.5,
        seed: 7,
        tick: 3,
        low_pass: 0.0,
        dust: [[0.0; 4]; sensor::DUST],
        dust_depth: [0.0; sensor::DUST],
        origin: [5, 3],
        debayer: 0.0,
        model: 0,
        mix: 1.0,
    };

    for e in -10..=12 {
        let v = GREY * (e as f32).exp2();
        let mut px = flat(1, 1, v);
        sensor::apply_cpu(&mut px, 1, 1, &clean);
        let want = v.min(clean.clip);
        assert!(
            (px[1] - want).abs() <= want * 1e-4,
            "wedge {e}: {} against {want}",
            px[1]
        );
    }

    for model in 0..3 {
        let (w, h) = (9u32, 7u32);
        let mut img = flat(w, h, 0.3);
        sensor::apply_cpu(
            &mut img,
            w,
            h,
            &Sensor {
                low_pass: 0.5,
                debayer: 1.0,
                model,
                ..clean
            },
        );
        let worst = worst_diff(&img, &flat(w, h, 0.3));
        assert!(worst < 1e-5, "model {model} keeps a flat grey: {worst}");
    }

    let noisy = Sensor {
        shot: 4e-4,
        read: 1e-4,
        clip: f32::MAX,
        ..clean
    };
    for v in [0.05f32, 0.5] {
        let (w, h) = (128u32, 128u32);
        let mut img = flat(w, h, v);
        sensor::apply_cpu(&mut img, w, h, &noisy);
        let n = f64::from(w * h);
        let mean = img.chunks_exact(4).map(|p| f64::from(p[0])).sum::<f64>() / n;
        let var = img
            .chunks_exact(4)
            .map(|p| (f64::from(p[0]) - mean).powi(2))
            .sum::<f64>()
            / n;
        let want = f64::from(noisy.shot * v + noisy.read);
        assert!(
            (var / want - 1.0).abs() < 0.05,
            "grey {v}: variance {var} against {want}"
        );
    }

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (32u32, 24u32);
    let img = corpus(w, h);
    for (name, s) in [
        ("mix 0", Sensor { mix: 0.0, ..clean }),
        ("clip", clean),
        (
            "gains, hue path, purity",
            Sensor {
                gains: [1.4, 1.0, 0.7],
                clip: GREY * 2.5f32.exp2(),
                hue_path: 0.6,
                purity: 0.5,
                ..clean
            },
        ),
        (
            "noise, chroma, mix",
            Sensor {
                shot: 2e-3,
                read: 1e-4,
                chroma: 0.5,
                mix: 0.8,
                ..noisy
            },
        ),
        (
            "low-pass, dust, gradient corrected",
            Sensor {
                low_pass: 0.6,
                dust: [[16.0, 12.0, 6.0, 0.25]; sensor::DUST],
                dust_depth: [0.05; sensor::DUST],
                debayer: 1.0,
                ..clean
            },
        ),
        (
            "bilinear, noise, mix",
            Sensor {
                debayer: 0.7,
                model: 1,
                mix: 0.6,
                ..noisy
            },
        ),
        (
            "nearest",
            Sensor {
                debayer: 1.0,
                model: 2,
                ..clean
            },
        ),
    ] {
        let mut cpu = img.clone();
        sensor::apply_cpu(&mut cpu, w, h, &s);
        let tex = upload_linear_f32(&ctx, &img, w, h);
        let out = fx.camera_sensor(&ctx, &tex, w, h, &op(&s));
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        note!("camera sensor {name}: worst {worst}");
        assert!(worst <= 6.0 / 512.0, "{name}: worst {worst}");
    }
}

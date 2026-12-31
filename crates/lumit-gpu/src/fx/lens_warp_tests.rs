use super::common::*;
use super::lens_warp::LensWarpOp;
use super::tests::{smooth_corpus, worst_diff};

#[test]
fn wgsl_lens_warp_matches_the_cpu_oracle_and_the_reference_maths() {
    use lumit_core::fx::effects::lens_distort::LensDistort;
    use lumit_core::fx::optics::warp::{self, Coefficients, WarpParams};
    use lumit_core::fx::{params::Params, registry::EffectMetadata};

    let near = |got: f32, want: f64| {
        assert!(
            (f64::from(got) - want).abs() <= 1e-4 * want.abs().max(1.0),
            "{got} against {want}"
        )
    };
    let lens = |k1: f32, k2: f32| Coefficients {
        k1,
        k1_vertical: k1,
        k2,
        k3: 0.0,
        p1: 0.0,
        p2: 0.0,
        squeeze: 1.0,
    };
    let anamorphic = Coefficients {
        k1_vertical: -0.02,
        k3: 0.02,
        squeeze: 2.0,
        ..lens(-0.05, 0.01)
    };
    for (c, n, want) in [
        (lens(-0.05, 0.01), [1.0, 0.0], [0.96, 0.0]),
        (lens(-0.05, 0.01), [0.8, 0.6], [0.768, 0.576]),
        (anamorphic, [0.8, 0.6], [0.783612928, 0.597069696]),
        (
            Coefficients {
                k3: 0.0,
                ..anamorphic
            },
            [1.0, 0.5],
            [0.9775, 0.49625],
        ),
        (
            Coefficients {
                p1: 0.001,
                p2: -0.002,
                ..lens(-0.03, 0.005)
            },
            [0.8, 0.6],
            [0.7764, 0.5848],
        ),
    ] {
        let got = c.forward(n);
        near(got[0], want[0]);
        near(got[1], want[1]);
        let back = c.inverse(got);
        near(back[0], f64::from(n[0]));
        near(back[1], f64::from(n[1]));
    }
    let got = lens(-0.075, 0.012).inverse([0.9, 0.5]);
    near(got[0], 0.9723715735837402);
    near(got[1], 0.5402064297687444);

    let pixel = |c: Coefficients, centre: [f32; 2], zoom: f32, reverse: bool| WarpParams {
        lens: c,
        centre,
        norm: 960.0,
        zoom,
        breathe: [1.0, 1.0],
        reverse,
        edge: 0,
        mix: 1.0,
    };
    let tangential = Coefficients {
        p1: 0.001,
        p2: -0.002,
        ..lens(0.018, -0.0035)
    };
    for (p, at, want) in [
        (
            pixel(lens(-0.05, 0.01), [960.0, 540.0], 1.0, false),
            [0.0, 0.0],
            [-52.410934974990255, -29.481150923432097],
        ),
        (
            pixel(lens(-0.05, 0.01), [960.0, 540.0], 1.0, true),
            [1919.0, 1079.0],
            [1872.5710248140292, 1052.90488255971],
        ),
        (
            pixel(lens(-0.05, 0.01), [960.0, 540.0], 1.1, false),
            [1440.0, 810.0],
            [1498.2133181362024, 842.7449914516138],
        ),
        (
            pixel(tangential, [980.0, 530.0], 1.0, false),
            [100.0, 900.0],
            [117.59219907750662, 892.4608586250499],
        ),
    ] {
        let got = p.sample(at[0], at[1]);
        near(got[0], want[0]);
        near(got[1], want[1]);
    }

    for (focus, reference, focal, amount, aspect, stabilise, want) in [
        (2.0, 1.0, 50.0, 1.0, 1.0, false, [0.9743589743589743; 2]),
        (2.0, 1.0, 50.0, 1.0, 1.0, true, [1.0263157894736843; 2]),
        (0.3, 1.0, 50.0, 1.0, 1.0, false, [1.14; 2]),
        (
            10.0,
            1.0,
            50.0,
            0.35,
            1.5,
            false,
            [0.9841708542713568, 0.9762562814070352],
        ),
        (0.6, 3.0, 135.0, 1.0, 1.0, false, [1.2322580645161292; 2]),
        (1.0, 1.0, 50.0, 1.0, 1.0, false, [1.0; 2]),
        (0.06, 100.0, 50.0, -5.0, 1.0, true, [1000.0; 2]),
    ] {
        let got = warp::breathing(focus, reference, focal, amount, aspect, stabilise);
        near(got[0], want[0]);
        near(got[1], want[1]);
    }

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (32u32, 24u32);
    let img = smooth_corpus(w, h);
    let tex = upload_linear_f32(&ctx, &img, w, h);

    let base = {
        let mut l = LensDistort::read(Params::EMPTY);
        l.model = 1;
        l.centre_x = 16.0;
        l.centre_y = 12.0;
        l.edge = 1;
        l.k1 = -0.2;
        l.k2 = 0.05;
        l
    };
    let mut reversed = base;
    reversed.reverse = true;
    let mut squeezed = base;
    squeezed.squeeze = 2.0;
    squeezed.independent_vertical = true;
    squeezed.k1_vertical = -0.08;
    squeezed.k3 = 0.03;
    let mut decentred = base;
    decentred.p1 = 0.01;
    decentred.p2 = -0.015;
    decentred.centre_x = 12.0;
    decentred.centre_y = 10.0;
    let mut diagonal = base;
    diagonal.normalise = 1;
    let mut filled = base;
    filled.edge = 0;
    filled.fill_frame = true;
    let mut breathing = base;
    breathing.breathing = 1.0;
    breathing.focus_m = 0.4;
    breathing.reference_m = 2.0;
    breathing.squeeze = 1.5;
    let mut stabilised = breathing;
    stabilised.stabilise = true;
    let mut faded = base;
    faded.mix = 50.0;

    for (name, l) in [
        ("barrel", base),
        ("undistort", reversed),
        ("anamorphic", squeezed),
        ("decentred", decentred),
        ("half-diagonal", diagonal),
        ("fill-frame", filled),
        ("breathing", breathing),
        ("stabilised", stabilised),
        ("mixed", faded),
    ] {
        let c = l.warp(w as f32, h as f32);
        let mut cpu = img.clone();
        warp::apply_cpu(&mut cpu, w, h, &c, &[]);
        let out = fx.lens_warp(
            &ctx,
            &tex,
            w,
            h,
            None,
            &LensWarpOp {
                k1: c.lens.k1,
                k1_vertical: c.lens.k1_vertical,
                k2: c.lens.k2,
                k3: c.lens.k3,
                p1: c.lens.p1,
                p2: c.lens.p2,
                squeeze: c.lens.squeeze,
                centre: c.centre,
                norm: c.norm,
                zoom: c.zoom,
                breathe: c.breathe,
                reverse: c.reverse,
                edge: c.edge,
                mix: c.mix,
            },
        );
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = worst_diff(&cpu, &gpu);
        note!("lens_warp {name}: worst {worst}");
        assert!(worst < 2e-3, "{name}: worst diff {worst}");
        assert!(gpu != img, "{name}: the warp must change something");
    }

    let filled = filled.warp(w as f32, h as f32);
    assert!(filled.zoom < 1.0, "a barrel needs a zoom to fill");
    let mut cpu = img.clone();
    warp::apply_cpu(&mut cpu, w, h, &filled, &[]);
    for (x, y) in [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1), (w / 2, 0)] {
        let i = ((y * w + x) * 4 + 3) as usize;
        assert!(cpu[i] > 0.3, "fill frame left an empty edge at ({x}, {y})");
    }

    let mut there = img.clone();
    warp::apply_cpu(&mut there, w, h, &base.warp(w as f32, h as f32), &[]);
    warp::apply_cpu(&mut there, w, h, &reversed.warp(w as f32, h as f32), &[]);
    let mut worst = 0.0f32;
    for y in 6..h - 6 {
        for x in 8..w - 8 {
            let i = ((y * w + x) * 4) as usize;
            for c in 0..4 {
                worst = worst.max((there[i + c] - img[i + c]).abs());
            }
        }
    }
    assert!(worst < 0.05, "distort then undistort drifted by {worst}");
}

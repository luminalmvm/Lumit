use super::common::*;
use super::lens_scatter::{LensScatterOp, ScatterLevelOp, StreakOp};
use super::lens_scatter_map::{MapImage, MapOp};
use super::tests::corpus;

fn op_of(s: &lumit_core::fx::optics::scatter::Scatter) -> LensScatterOp {
    LensScatterOp {
        stops: s.light.stops,
        threshold: s.light.threshold,
        knee: s.light.knee,
        response: s.light.response,
        weakest: s.light.weakest,
        glow: s.glow,
        filter: s.filter,
        filter_tint: s.filter_tint,
        fireflies: s.fireflies,
        scatter_only: s.scatter_only,
        mix: s.mix,
        levels: s
            .levels
            .iter()
            .map(|l| ScatterLevelOp {
                res: l.res,
                blur_x: l.blur_x,
                blur_y: l.blur_y,
                glow: l.glow,
                filter: l.filter,
            })
            .collect(),
        streaks: s.streaks.as_ref().map(|st| StreakOp {
            lines: st.lines.clone(),
            mode: st.mode,
            squeeze: st.squeeze,
            passes: st.passes.iter().map(|p| (p.step, p.weights)).collect(),
            across: st.across,
            across_step: st.across_step,
            across_sigma: st.across_sigma,
            rainbow: st.rainbow,
            norm: st.norm,
            tint: st.tint,
        }),
        map: s.map.as_ref().and_then(|m| {
            let lumit_core::fx::optics::psf::Source::Builtin(i) = m.source else {
                return None;
            };
            let map = lumit_core::fx::optics::psf::builtin(i)?;
            let a = &m.at;
            Some(MapOp {
                amount: m.amount,
                q: a.q,
                iw: a.iw,
                ih: a.ih,
                n: a.n,
                m: a.m,
                kx: a.kx,
                ky: a.ky,
                src: a.src,
                centre: a.centre,
                mat: a.mat,
                core: a.core,
                taps: a.taps,
                image: Some(MapImage {
                    key: u64::from(i),
                    size: [map.size; 2],
                    texels: &map.rgba,
                }),
            })
        }),
    }
}

#[test]
fn wgsl_lens_scatter_matches_the_cpu_oracle_and_the_reference_weights() {
    use lumit_core::fx::effects::lens_scatter::LensScatter;
    use lumit_core::fx::optics::scatter;
    use lumit_core::fx::params::Params;
    use lumit_core::fx::registry::EffectMetadata;

    let close = |got: f64, want: f64| (got - want).abs() <= 1e-9 * want.abs().max(1e-12);
    let plan = scatter::blur_plan(8, 1.0);
    for (l, want) in [
        (0, [1.25, 1.2500000000000002, 0.0]),
        (
            1,
            [0.7288689868556625, 1.2500000000000002, 0.8437500000000001],
        ),
        (
            7,
            [0.7288689868556625, 1.2500000000000002, 0.7812652587890626],
        ),
    ] {
        for (got, want) in plan[l].iter().zip(want) {
            assert!(
                close(*got, want),
                "blur plan level {l}: {got} against {want}"
            );
        }
    }
    let open = scatter::weights(4.0, 2.0, 1e9, 8);
    let reach = scatter::weights(4.0, 2.0, 64.0, 8);
    for (list, i, want) in [
        (&open, 0, 0.0007047318460140185),
        (&open, 1, 0.006770099952619459),
        (&open, 7, 0.07798117971022903),
        (&open, 15, 0.08121336977671449),
        (&reach, 11, 0.10898381632070746),
        (&reach, 12, 0.08247666318461278),
        (&reach, 13, 0.009154218686135291),
        (&reach, 14, 0.0),
    ] {
        assert!(
            close(list[i], want),
            "weight {i}: {} against {want}",
            list[i]
        );
    }

    let convolve = |img: &[(usize, usize, f32)], size: u32, kernel: &[&[f32]]| {
        use lumit_core::fx::optics::psf;
        let k = kernel.len() as u32;
        let rgba: Vec<f32> = kernel
            .iter()
            .flat_map(|row| row.iter())
            .flat_map(|&v| [v, v, v, 0.0])
            .collect();
        let half = (k / 2) as f32;
        let at = psf::placement(size, size, 2, [k, k], [half, half], 1.0, 0.0, 1.0, 0.0);
        let mut light = vec![[0.0f32; 4]; (size * size) as usize];
        for &(y, x, v) in img {
            light[y * size as usize + x] = [v; 4];
        }
        psf::spread(&light, size, size, &at, &rgba)
    };
    let unit: [&[f32]; 5] = [
        &[0.0, 1.0, 2.0, 1.0, 0.0],
        &[1.0, 3.0, 5.0, 3.0, 1.0],
        &[2.0, 5.0, 9.0, 5.0, 2.0],
        &[1.0, 3.0, 5.0, 3.0, 1.0],
        &[0.0, 1.0, 2.0, 1.0, 0.0],
    ];
    let out = convolve(&[(4, 4, 1.0)], 9, &unit);
    let total: f32 = out.iter().map(|c| c[1]).sum();
    assert!((total - 1.0).abs() < 1e-5, "a unit pixel sums to {total}");
    for (x, want) in [
        (1, 0.0),
        (2, 0.03508771929824561),
        (3, 0.08771929824561403),
        (4, 0.15789473684210525),
    ] {
        let got = out[4 * 9 + x][0];
        assert!((got - want as f32).abs() < 1e-6, "unit pixel {x}: {got}");
    }
    let asym: [&[f32]; 3] = [&[0.0, 1.0, 0.0], &[0.0, 2.0, 3.0], &[0.0, 0.0, 0.0]];
    let out = convolve(&[(2, 3, 10.0), (5, 6, 4.0), (7, 0, 2.0)], 8, &asym);
    for (y, x, want) in [
        (1, 3, 1.6666666666666665),
        (2, 3, 3.333333333333333),
        (2, 4, 5.0),
        (5, 7, 2.0),
        (6, 0, 0.3333333333333333),
        (7, 1, 1.0),
        (3, 3, 0.0),
    ] {
        let got = out[y * 8 + x][2];
        assert!(
            (got - want as f32).abs() < 1e-5,
            "({y}, {x}): {got} against {want}"
        );
    }
    let total: f32 = out.iter().map(|c| c[0]).sum();
    assert!(
        (total - 16.0).abs() < 1e-4,
        "sum {total} against 15.999999999999996"
    );

    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let fx = ctx.fx();
    let (w, h) = (96u32, 64u32);
    let mut img = corpus(w, h);
    let hot = ((40 * w + 70) * 4) as usize;
    img[hot..hot + 4].copy_from_slice(&[64.0, 48.0, 32.0, 1.0]);
    let matte: Vec<f32> = (0..w * h)
        .flat_map(|i| {
            let v = if i % w < w / 3 { 0.0 } else { 1.0 };
            [v, v, v, 1.0]
        })
        .collect();
    let defaults = <LensScatter as EffectMetadata>::read(Params::EMPTY);
    let cases = [
        ("defaults", defaults, false),
        (
            "glow and filter",
            LensScatter {
                light_stops: 2.0,
                threshold: 0.6,
                threshold_on: 1,
                filter: 0.4,
                glow_spread: 0.5,
                glow_core: [1.0, 0.8, 0.6, 1.0],
                glow_wing: [0.4, 0.6, 1.0, 1.0],
                filter_tint: [1.0, 0.9, 0.8, 1.0],
                squeeze: 1.5,
                glow_reach: 60.0,
                glow_size: 12.0,
                ..defaults
            },
            false,
        ),
        (
            "fireflies, scatter only, matte",
            LensScatter {
                fireflies: true,
                display: 1,
                response: 0.5,
                knee: 0.0,
                filter: 0.2,
                glow_falloff: 4.0,
                glow_size: 1.0,
                ..defaults
            },
            true,
        ),
        (
            "one level",
            LensScatter {
                glow_reach: 0.5,
                filter: 0.3,
                ..defaults
            },
            false,
        ),
        (
            "two levels",
            LensScatter {
                glow_reach: 2.5,
                glow_size: 1.0,
                ..defaults
            },
            false,
        ),
        (
            "three levels",
            LensScatter {
                glow_reach: 4.2,
                filter: 0.5,
                ..defaults
            },
            false,
        ),
        (
            "streaks, fixed, thick, rainbow",
            LensScatter {
                glow: 0.0,
                streak: 0.6,
                streak_length: 60.0,
                streak_thickness: 3.0,
                streak_count: 3,
                streak_angle: 20.0,
                streak_rainbow: 0.8,
                streak_tint: [0.7, 0.8, 1.0, 1.0],
                squeeze: 1.4,
                ..defaults
            },
            false,
        ),
        (
            "streaks, radial, matte",
            LensScatter {
                streak: 0.4,
                streak_direction: 1,
                streak_count: 1,
                streak_length: 140.0,
                streak_falloff: 2.0,
                fireflies: true,
                ..defaults
            },
            true,
        ),
        (
            "streaks, tangential, short",
            LensScatter {
                glow: 0.0,
                streak: 0.5,
                streak_direction: 2,
                streak_length: 1.0,
                ..defaults
            },
            false,
        ),
        (
            "map, six blades, quarter",
            LensScatter {
                glow: 0.0,
                map: 2,
                map_amount: 0.8,
                ..defaults
            },
            false,
        ),
        (
            "map, haze, half, turned and squeezed, matte",
            LensScatter {
                map: 6,
                map_quality: 1,
                map_rotation: 30.0,
                map_squeeze: 1.5,
                map_core: 0.0,
                map_scale: 2.0,
                ..defaults
            },
            true,
        ),
        (
            "map, cross screen, full, with streaks",
            LensScatter {
                map: 8,
                map_quality: 2,
                map_scale: 0.5,
                map_core: 6.0,
                streak: 0.3,
                ..defaults
            },
            false,
        ),
        (
            "filter only",
            LensScatter {
                glow: 0.0,
                filter: 0.7,
                filter_falloff: 1.5,
                mix: 60.0,
                ..defaults
            },
            false,
        ),
    ];
    let tex = upload_linear_f32(&ctx, &img, w, h);
    let matte_tex = upload_linear_f32(&ctx, &matte, w, h);
    for (name, e, matted) in cases {
        let s = e.packed(w, h);
        let mut cpu = img.clone();
        scatter::apply(&mut cpu, w, h, &s, if matted { &matte } else { &[] });
        let out = fx.lens_scatter(
            &ctx,
            &tex,
            w,
            h,
            matted.then_some(&matte_tex),
            None,
            &op_of(&s),
        );
        let gpu = readback_linear_f32(&ctx, &out, w, h).unwrap();
        let worst = cpu
            .iter()
            .zip(&gpu)
            .map(|(a, b)| (a - b).abs() / a.abs().max(1.0))
            .fold(0.0f32, f32::max);
        note!(
            "lens scatter {name}: {} levels, worst {worst:.2e}",
            s.levels.len()
        );
        assert!(worst < 1e-2, "{name}: worst difference {worst}");
        assert_ne!(gpu, img, "{name}: lens scatter must change something");
    }
}

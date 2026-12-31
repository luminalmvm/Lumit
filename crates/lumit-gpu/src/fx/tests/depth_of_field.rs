use super::*;
use crate::fx::{lens_blur::*, lens_blur_rays::RayLensData};

#[allow(clippy::too_many_arguments)]
fn dof_pro(
    ctx: &crate::test_support::Lease,
    img: &[f32],
    w: u32,
    h: u32,
    metres: f32,
    fstop: f32,
    fringing: f32,
    rays: u32,
    threshold: f32,
    boost: f32,
) -> Vec<f32> {
    use lumit_core::fx::lens_blur;
    let optics = lens_blur::BokehLens {
        lens: 17,
        fstop,
        blades: 9,
        roundness: 1.0,
        fringing,
        glass_dirt: 0.0,
        sensor_w_mm: 36.0,
        aspect: h as f32 / w as f32,
        focal_mm: 0.0,
        aperture: lumit_core::fx::optics::aperture::Aperture::IRIS,
    };
    let bake: crate::fx::lens_blur::LensBlurBake = std::sync::Arc::new(move || {
        let b = lens_blur::bake(&optics, None)?;
        Some(LensBlurBakeData {
            kernels: b.kernels,
            span_mm: b.span_mm,
            dz_max_mm: b.dz_max_mm,
            field_max_mm: b.field_max_mm,
            focal_mm: b.focal_mm,
            field_bins: lens_blur::FIELD_BINS as u32,
            defocus_bins: lens_blur::DEFOCUS_BINS as u32,
            azimuth_bins: lens_blur::AZIMUTH_BINS as u32,
            kernel_res: lens_blur::KERNEL_RES as u32,
        })
    });
    let ray_lens = || {
        let r = lens_blur::ray_lens(&optics, None)?;
        Some(RayLensData {
            surfaces: r.surfaces,
            stop_r: r.stop_r,
            sensor_z: r.sensor_z,
            focal: r.focal,
            ep_r: r.ep_r,
            ep_z: r.ep_z,
            roundness: r.roundness,
            inf_cross_z: r.inf_cross_z,
            focus_h: r.focus_h,
            fringing: r.fringing,
            glass: r.glass,
        })
    };
    let op = LensBlurOp {
        bake_key: lens_blur::bake_key(&optics, None),
        depth_bound: true,
        depth_metres: true,
        display_depth: false,
        depth_channel: 0,
        depth_invert: false,
        focus_m: 3.0,
        use_focus_point: false,
        focus_point: [0.0, 0.0],
        near_m: 0.5,
        far_m: 30.0,
        sensor_w_mm: 36.0,
        frame: [w as f32, h as f32],
        size: 1.0,
        blades: 9,
        rotation_deg: 0.0,
        threshold,
        boost,
        mix: 1.0,
        max_span_px: lens_blur::MAX_SPAN_PX,
        zebra: false,
        rays,
        quality: 0,
        prep: Default::default(),
    };
    let src = upload_linear_f32(ctx, img, w, h);
    let depth = upload_linear_f32(ctx, &vec![metres; (w * h * 4) as usize], w, h);
    let out = ctx.fx().lens_blur(
        ctx,
        &src,
        w,
        h,
        Some(&depth),
        &op,
        &bake,
        &ray_lens,
        None,
        None,
    );
    readback_linear_f32(ctx, &out, w, h).expect("readback")
}

#[test]
fn ray_traced_depth_of_field_matches_the_thin_lens() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (640u32, 360u32);
    let render = |img: &[f32], metres: f32, fstop: f32| {
        dof_pro(&ctx, img, w, h, metres, fstop, 1.0, 300, 1e9, 1.0)
    };

    let mut checker = vec![0f32; (w * h * 4) as usize];
    for (i, px) in checker.chunks_mut(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        let v = if ((x / 8) + (y / 8)) % 2 == 0 {
            0.8
        } else {
            0.1
        };
        px.copy_from_slice(&[v, v, v, 1.0]);
    }
    let sharp = render(&checker, 3.0, 8.0);
    for y in h / 2 - 40..h / 2 + 40 {
        for x in w / 2 - 40..w / 2 + 40 {
            let i = ((y * w + x) * 4 + 1) as usize;
            assert!(
                (sharp[i] - checker[i]).abs() < 0.02,
                "({x}, {y}) at the focus distance came back {} for {}",
                sharp[i],
                checker[i]
            );
        }
    }

    let mut dot = vec![0f32; (w * h * 4) as usize];
    for px in dot.chunks_mut(4) {
        px[3] = 1.0;
    }
    let mid = ((h / 2 * w + w / 2) * 4) as usize;
    dot[mid..mid + 3].copy_from_slice(&[1000.0, 1000.0, 1000.0]);
    let out = render(&dot, 100.0, 1.4);
    let light: f32 = out.chunks(4).map(|p| p[1]).sum();
    assert!(
        (light - 1000.0).abs() < 30.0,
        "the point came out with {light} of its 1000"
    );
    let lit = out.chunks(4).filter(|p| p[1] > 2.0).count() as f32;
    let across = 2.0 * (lit / std::f32::consts::PI).sqrt();
    let (f, s, d) = (50.0f32, 3000.0f32, 100_000.0f32);
    let want = f / 1.4 * f * (1.0 / s - 1.0 / d) / (1.0 - f / s) * w as f32 / 36.0;
    assert!(
        (across / want - 1.0).abs() < 0.1,
        "the point spread {across:.1} px across, a thin lens gives {want:.1}"
    );
}

#[test]
fn depth_of_field_pro_blurs_up_to_the_frame_edge() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (320u32, 96u32);
    let stripes: Vec<f32> = (0..w * h)
        .flat_map(|i| {
            let v = if (i % w / 2) % 2 == 0 { 0.8 } else { 0.1 };
            [v, v, v, 1.0]
        })
        .collect();
    for rays in [0, 300] {
        let px = dof_pro(&ctx, &stripes, w, h, 0.4, 1.4, 0.0, rays, 0.5, 1.0);
        assert!(
            px.chunks(4).all(|p| p[3] == 1.0),
            "{rays} rays: an opaque picture came back see-through"
        );
        let mean = |x0: u32, n: u32| {
            (x0..x0 + n)
                .map(|x| px[((h / 2 * w + x) * 4 + 1) as usize])
                .sum::<f32>()
                / n as f32
        };
        let middle = mean(w / 2 - 8, 16);
        for x in (0..4).chain(w - 4..w) {
            let edge = mean(x, 1);
            assert!(
                (edge - middle).abs() < 0.2,
                "{rays} rays: x {x} came out {edge}, the middle {middle}"
            );
        }
    }
}

#[test]
fn an_off_axis_light_stays_in_place_when_defocused() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (320u32, 160u32);
    let mut image = vec![0.0; (w * h * 4) as usize];
    for pixel in image.chunks_exact_mut(4) {
        pixel[3] = 1.0;
    }
    let x = w / 4;
    let i = ((h / 2 * w + x) * 4) as usize;
    image[i..i + 3].fill(100.0);
    let pixels = dof_pro(&ctx, &image, w, h, 0.25, 1.4, 0.0, 0, 0.0, 1.0);
    let mut light = 0.0;
    let mut moment = 0.0;
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        light += p[1];
        moment += p[1] * (i as u32 % w) as f32;
    }
    let centre = moment / light;
    assert!(
        (centre - x as f32).abs() < 1.0,
        "light moved from {x} to {centre}"
    );
}

#[test]
fn a_small_white_highlight_stays_neutral_when_stopped_down() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (320u32, 160u32);
    let mut image = vec![0.0; (w * h * 4) as usize];
    for pixel in image.chunks_exact_mut(4) {
        pixel[3] = 1.0;
    }
    let centre = ((h / 2 * w + w / 2) * 4) as usize;
    image[centre..centre + 3].fill(8.0);
    let pixels = dof_pro(&ctx, &image, w, h, 0.8, 8.0, 1.0, 0, 0.5, 1.0);
    assert!(pixels[centre] > 0.01);
    for rgba in pixels.chunks_exact(4) {
        assert!(
            (rgba[0] - rgba[1]).abs() < 0.01 && (rgba[1] - rgba[2]).abs() < 0.01,
            "{rgba:?}"
        );
    }
}

#[test]
fn depth_of_field_pro_never_takes_light_from_a_highlight() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (320u32, 180u32);
    let mut img = vec![0.1f32; (w * h * 4) as usize];
    for (i, px) in img.chunks_mut(4).enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        if (150..170).contains(&x) && (80..100).contains(&y) {
            px.fill(4.0);
        }
        px[3] = 1.0;
    }
    for rays in [0, 96] {
        for metres in [3.0, 3.4, 4.0, 30.0] {
            let at = |boost| dof_pro(&ctx, &img, w, h, metres, 1.4, 0.0, rays, 0.9, boost);
            assert!(
                at(0.0) == at(1.0),
                "{rays} rays: at {metres} m a boost of 0 darkened the highlight"
            );
        }
    }
}

#[test]
fn highlights_together_add_up_to_each_alone() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let (w, h) = (330u32, 180u32);
    let places = [(12, 9), (201, 20), (40, 100), (230, 100), (318, 171)];
    let render = |lights: &[(u32, u32)], metres: f32| {
        let mut img = vec![0f32; (w * h * 4) as usize];
        img.chunks_mut(4).for_each(|px| px[3] = 1.0);
        for (x, y) in lights {
            let i = ((y * w + x) * 4) as usize;
            img[i..i + 3].fill(400.0);
        }
        dof_pro(&ctx, &img, w, h, metres, 1.4, 0.0, 0, 0.5, 1.0)
    };
    for metres in [2.0, 0.5, 0.15] {
        let mut sum = vec![0f32; (w * h * 4) as usize];
        for one in &places {
            let alone = render(std::slice::from_ref(one), metres);
            let light: f32 = alone.chunks(4).map(|p| p[1]).sum();
            assert!(light > 20.0, "{one:?} at {metres} m gave {light}");
            sum.iter_mut().zip(&alone).for_each(|(s, a)| *s += a);
        }
        let all = render(&places, metres);
        for (i, (a, s)) in all.chunks(4).zip(sum.chunks(4)).enumerate() {
            assert!(
                (a[1] - s[1]).abs() <= 0.01 * s[1].max(1.0),
                "pixel {i} at {metres} m: {} for {}",
                a[1],
                s[1]
            );
        }
    }
}

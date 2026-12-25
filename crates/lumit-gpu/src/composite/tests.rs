use super::*;

mod edges;
mod perceptual;
mod place_matrix;

fn bare(texture: &wgpu::Texture, size: (f32, f32)) -> CompositeLayer<'_> {
    CompositeLayer {
        texture,
        size,
        position: (0.0, 0.0),
        anchor: (0.0, 0.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        opacity: 100.0,
        matte: None,
        blend: Blend::Normal,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        three_d: false,
        layer_mask: None,
        pre: None,
        premultiplied: false,
    }
}

fn solid_linear(
    ctx: &GpuContext,
    colour: &ColourEngine,
    rgba8: [u8; 4],
    w: u32,
    h: u32,
) -> wgpu::Texture {
    let px: Vec<u8> = std::iter::repeat_n(rgba8, (w * h) as usize)
        .flatten()
        .collect();
    let src = colour.upload_srgb8(ctx, &px, w, h);
    colour.linearise(ctx, &src)
}

fn srgb_encode(linear: f64) -> f64 {
    if linear <= 0.003_130_8 {
        12.92 * linear
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    }
}
fn srgb_decode(encoded: f64) -> f64 {
    if encoded <= 0.040_45 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

#[test]
fn blending_happens_in_linear_light() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();

    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 4, 4);
    let layer = CompositeLayer {
        opacity: 50.0,
        ..bare(&red, (4.0, 4.0))
    };
    let g_lin = srgb_decode(1.0);
    let shown = render_for_display(
        &ctx,
        colour,
        compositor,
        4,
        4,
        [0.0, g_lin, 0.0, 1.0],
        &[layer],
    );
    let back = colour.readback8(&ctx, &shown).unwrap();

    let expect_r = (srgb_encode(0.5 * srgb_decode(1.0)) * 255.0).round() as i16;
    let expect_g = (srgb_encode(0.5 * srgb_decode(1.0)) * 255.0).round() as i16;
    let (r, g, b) = (i16::from(back[0]), i16::from(back[1]), i16::from(back[2]));
    assert!((r - expect_r).abs() <= 2, "r {r} vs {expect_r}");
    assert!((g - expect_g).abs() <= 2, "g {g} vs {expect_g}");
    assert!(b <= 2, "b {b}");
    assert!((r - 128).abs() > 10, "blend looks gamma-naive: r {r}");
}

#[test]
fn matte_gates_a_layer_per_pixel() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();

    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 4, 8);
    let matte_tex = compositor.composite(
        &ctx,
        8,
        8,
        [0.0, 0.0, 0.0, 0.0],
        &[bare(&white, (4.0, 8.0))],
    );

    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 8, 8);
    let consumer = |inverted: bool| CompositeLayer {
        matte: Some(MatteInput {
            texture: &matte_tex,
            luma: false,
            inverted,
        }),
        ..bare(&red, (8.0, 8.0))
    };

    let shown = render_for_display(
        &ctx,
        colour,
        compositor,
        8,
        8,
        [0.0, 0.0, 0.0, 1.0],
        &[consumer(false)],
    );
    let back = colour.readback8(&ctx, &shown).unwrap();
    let red_at = |x: usize, y: usize| back[(y * 8 + x) * 4];
    assert!(red_at(1, 4) > 250, "left (matted-in) {}", red_at(1, 4));
    assert!(red_at(6, 4) < 5, "right (matted-out) {}", red_at(6, 4));

    let shown_inv = render_for_display(
        &ctx,
        colour,
        compositor,
        8,
        8,
        [0.0, 0.0, 0.0, 1.0],
        &[consumer(true)],
    );
    let back = colour.readback8(&ctx, &shown_inv).unwrap();
    let red_at = |x: usize, y: usize| back[(y * 8 + x) * 4];
    assert!(red_at(1, 4) < 5, "inverted: left now out {}", red_at(1, 4));
    assert!(
        red_at(6, 4) > 250,
        "inverted: right now in {}",
        red_at(6, 4)
    );
}

/// docs/06 §3.5a: a luma matte gates by the Rec.709 luma of the
/// sRGB-ENCODED signal (perceptual luma, matching After Effects), not of
/// linear light. A mid-grey matte at linear ~0.5 therefore gates at its
/// perceptual luma ~0.735, not 0.5 — the two are far enough apart to tell.
#[test]
fn luma_matte_uses_perceptual_encoded_luminance() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let grey = solid_linear(&ctx, colour, [188, 188, 188, 255], 8, 8);
    let matte_tex =
        compositor.composite(&ctx, 8, 8, [0.0, 0.0, 0.0, 0.0], &[bare(&grey, (8.0, 8.0))]);
    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 8, 8);
    let out = compositor.composite(
        &ctx,
        8,
        8,
        [0.0, 0.0, 0.0, 0.0],
        &[CompositeLayer {
            matte: Some(MatteInput {
                texture: &matte_tex,
                luma: true,
                inverted: false,
            }),
            ..bare(&red, (8.0, 8.0))
        }],
    );
    let px = crate::fx::common::readback_linear_f32(&ctx, &out, 8, 8).unwrap();
    let a = px[(4 * 8 + 4) * 4 + 3];
    assert!(
        (a - 0.735).abs() < 0.03,
        "perceptual luma of linear-0.5 grey is ~0.735; got {a}"
    );
    assert!(
        a > 0.65,
        "must gate by encoded (perceptual) luma, not linear ~0.5; got {a}"
    );
}

#[test]
fn a_layer_off_the_depth_range_still_draws() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    let cam = camera_matrix(32.0, 32.0, 100.0, (16.0, 16.0, -100.0), (0.0, 0.0, 0.0));
    let count_white = |z: f32, rotation_x_deg: f32, three_d: bool, camera: Option<Mat4>| {
        let layer = CompositeLayer {
            position: (16.0, 16.0),
            anchor: (4.0, 4.0),
            z,
            rotation_x_deg,
            three_d,
            ..bare(&white, (8.0, 8.0))
        };
        let linear =
            compositor.composite_with_camera(&ctx, 32, 32, [0.0, 0.0, 0.0, 1.0], &[layer], camera);
        let shown = colour.display(&ctx, &linear, crate::DisplayParams::NEUTRAL);
        let back = colour.readback8(&ctx, &shown).unwrap();
        back.chunks_exact(4).filter(|p| p[0] > 200).count() as f64
    };
    for (what, z, rx, three_d, camera, area) in [
        ("pushed back, no camera", 50.0, 0.0, true, None, 64.0),
        ("pulled forward, no camera", -50.0, 0.0, true, None, 64.0),
        ("tilted 60 degrees, no camera", 0.0, 60.0, true, None, 32.0),
        ("2D with a z, camera", -50.0, 0.0, false, Some(cam), 64.0),
        ("2D still tilted from 3D", 0.0, 60.0, false, None, 64.0),
    ] {
        let got = count_white(z, rx, three_d, camera);
        assert!((got - area).abs() <= 8.0, "{what}: area {got} (≈{area})");
    }
}

/// The AE camera model: the default camera sits `zoom` behind the comp
/// centre and the z=0 plane maps 1:1; pushing a 3D layer back in z
/// shrinks it by zoom/(z+zoom).
#[test]
fn camera_perspective_scales_by_depth() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    let cam = camera_matrix(32.0, 32.0, 100.0, (16.0, 16.0, -100.0), (0.0, 0.0, 0.0));
    let layer = |z: f32| CompositeLayer {
        position: (16.0, 16.0),
        anchor: (4.0, 4.0),
        z,
        three_d: true,
        ..bare(&white, (8.0, 8.0))
    };
    let count_white = |z: f32| {
        let linear = compositor.composite_with_camera(
            &ctx,
            32,
            32,
            [0.0, 0.0, 0.0, 1.0],
            &[layer(z)],
            Some(cam),
        );
        let shown = colour.display(&ctx, &linear, crate::DisplayParams::NEUTRAL);
        let back = colour.readback8(&ctx, &shown).unwrap();
        back.chunks_exact(4).filter(|p| p[0] > 200).count() as f64
    };
    let at_zero = count_white(0.0);
    let at_back = count_white(100.0);
    assert!((at_zero - 64.0).abs() <= 8.0, "z=0 area {at_zero} (≈64)");
    let ratio = at_back / at_zero;
    assert!(
        (ratio - 0.25).abs() < 0.08,
        "depth scaling ratio {ratio} (≈0.25)"
    );
}

#[test]
fn crossing_layers_by_depth_show_the_nearer() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 16, 16);
    let blue = solid_linear(&ctx, colour, [0, 0, 255, 255], 16, 16);
    let cam = camera_matrix(32.0, 32.0, 100.0, (16.0, 16.0, -100.0), (0.0, 0.0, 0.0));
    let card = |deg: f32| CompositeLayer {
        position: (16.0, 16.0),
        anchor: (8.0, 8.0),
        rotation_y_deg: deg,
        three_d: true,
        ..bare(if deg > 0.0 { &red } else { &blue }, (16.0, 16.0))
    };
    let depth = compositor.composite_depth(
        &ctx,
        32,
        32,
        &[&[card(30.0), card(-30.0)]],
        cam,
        1.0,
        0.0,
        1.0,
        None,
    );
    let px = crate::fx::common::readback_linear_f32(&ctx, &depth, 32, 32).unwrap();
    let hit = |x: f32, deg: f32| {
        let (s, c) = deg.to_radians().sin_cos();
        100.0 * c / (s * (x - 16.0) + 100.0 * c)
    };
    let cut = Some(Cut::Depth(CUT_NEAR));
    let linear = compositor.composite_cut(
        &ctx,
        32,
        32,
        [0.0, 0.0, 0.0, 1.0],
        &[card(30.0), card(-30.0)],
        Some(cam),
        None,
        1.0,
        1,
        None,
        &[cut, cut],
    );
    let shown = colour.display(&ctx, &linear, crate::DisplayParams::NEUTRAL);
    let rgba = colour.readback8(&ctx, &shown).unwrap();
    for x in [10u32, 21] {
        let at = x as f32 + 0.5;
        let near = hit(at, 30.0).min(hit(at, -30.0));
        let got = px[((16 * 32 + x) * 4) as usize];
        assert!(
            (got - near).abs() < 0.01 * near,
            "pixel {x}: depth {got}, the nearer card is at {near}"
        );
        let red_nearer = hit(at, 30.0) < hit(at, -30.0);
        let p = &rgba[((16 * 32 + x) * 4) as usize..][..3];
        assert_eq!(
            (p[0] > 200, p[2] > 200),
            (red_nearer, !red_nearer),
            "pixel {x} shows {p:?}"
        );
    }
    let red = compositor.composite_depth(&ctx, 32, 32, &[&[card(30.0)]], cam, 1.0, 0.0, 1.0, None);
    for under in [None, Some(&red)] {
        let runs: &[&[CompositeLayer<'_>]] = match under {
            None => &[&[card(30.0)], &[card(-30.0)]],
            Some(_) => &[&[card(-30.0)]],
        };
        let depth = compositor.composite_depth(&ctx, 32, 32, runs, cam, 1.0, 0.0, 1.0, under);
        let px = crate::fx::common::readback_linear_f32(&ctx, &depth, 32, 32).unwrap();
        for x in [10u32, 21] {
            let (got, blue) = (px[((16 * 32 + x) * 4) as usize], hit(x as f32 + 0.5, -30.0));
            assert!(
                (got - blue).abs() < 0.01 * blue,
                "pixel {x}: depth {got}, blue at {blue}"
            );
        }
    }
}

#[test]
fn faint_light_leaves_the_layers_behind_it_in_order() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let compositor = ctx.compositor();
    let fill = |px: [f32; 4]| {
        let all: Vec<f32> = px.repeat(32 * 32);
        crate::fx::common::upload_linear_f32(&ctx, &all, 32, 32)
    };
    let (near, far) = (fill([1.0, 0.0, 0.0, 1.0]), fill([0.0, 0.0, 1.0, 1.0]));
    let lights = [0.25, 1.0].map(|a| (a, fill([0.0, a, 0.0, a])));
    let cam = camera_matrix(32.0, 32.0, 100.0, (16.0, 16.0, -100.0), (0.0, 0.0, 0.0));
    let card = |texture, z: f32| CompositeLayer {
        z,
        scale: (400.0, 400.0),
        three_d: true,
        ..bare(texture, (32.0, 32.0))
    };
    let cut = Some(Cut::Depth(CUT_NEAR));
    for (w, (alpha, light)) in [50.0f32, 150.0]
        .into_iter()
        .flat_map(|w| lights.iter().map(move |l| (w, l)))
    {
        let model = crate::mesh::ModelPicture {
            colour: light.clone(),
            depth: fill([100.0 / w, 0.0, 0.0, 1.0]),
            holdout: false,
            veil: Some(crate::fx::phys_map::OwnLight::All),
        };
        let out = compositor.composite_joined(
            &ctx,
            32,
            32,
            [0.0; 4],
            &[card(&near, 0.0), card(&far, 100.0), card(light, 0.0)],
            Some(cam),
            None,
            1.0,
            1,
            None,
            &[cut; 3],
            &[model],
            false,
        );
        let px = crate::fx::common::readback_linear_f32(&ctx, &out, 32, 32).unwrap();
        let got = &px[(16 * 32 + 16) * 4..][..3];
        let share = if w < 100.0 { *alpha } else { 0.0 };
        assert!(
            (got[0] - (1.0 - share)).abs() < 0.01 && got[2] < 0.01,
            "light of {alpha} at {w} leaves {got:?}"
        );
    }
}

#[test]
fn a_card_standing_on_a_floor_draws_over_it() {
    let place = |size: (f32, f32), anchor: (f32, f32), z: f32, rx: f32| {
        Mat4::from_cols_array_2d(&place_matrix(
            (960.0, 800.0),
            anchor,
            (100.0, 100.0),
            0.0,
            z,
            rx,
            0.0,
        )) * Mat4::from_scale(glam::vec3(size.0, size.1, 1.0))
    };
    let card = place((400.0, 200.0), (200.0, 200.0), 1800.0, 0.0);
    let floor = place((1600.0, 2000.0), (800.0, 1000.0), 1000.0, 90.0);
    let cam = camera_matrix(
        1920.0,
        1080.0,
        1500.0,
        (960.0, 540.0, -1500.0),
        (0.0, 0.0, 0.0),
    );
    let order: Vec<usize> = order::depth_order(
        &[card, floor],
        &[false, false],
        cam,
        [960.0, 540.0, -1500.0],
    )
    .into_iter()
    .map(|(i, _)| i)
    .collect();
    assert_eq!(order, [1, 0], "the floor should draw first, then the card");
}

#[test]
fn layer_mask_texture_gates_alpha() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    let mask_rgba: Vec<u8> = (0..8u32 * 8)
        .flat_map(|i| [255, 255, 255, if i % 8 < 4 { 255 } else { 0 }])
        .collect();
    let mask = colour.upload_srgb8(&ctx, &mask_rgba, 8, 8);
    let linear = compositor.composite(
        &ctx,
        8,
        8,
        [0.0, 0.0, 0.0, 1.0],
        &[CompositeLayer {
            layer_mask: Some(&mask),
            ..bare(&white, (8.0, 8.0))
        }],
    );
    let shown = colour.display(&ctx, &linear, crate::DisplayParams::NEUTRAL);
    let back = colour.readback8(&ctx, &shown).unwrap();
    let px = |x: usize, y: usize| back[(y * 8 + x) * 4];
    assert!(px(1, 4) > 240, "inside mask stays white: {}", px(1, 4));
    assert!(px(6, 4) < 15, "outside mask goes black: {}", px(6, 4));
}

/// Every snapshot blend matches its CPU oracle: Overlay/Soft/Hard light
/// perceptually (encoded W3C formulas), Lighten/Darken per-channel in
/// linear — the domain table of docs/06 §blend, pinned per mode.
#[test]
fn snapshot_blends_match_their_formulas() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    // src byte 200 over dst byte 64: exercises both formula branches.
    let (s8, d8) = (200u8, 64u8);
    let src_tex = solid_linear(&ctx, colour, [s8, s8, s8, 255], 4, 4);
    let d_lin = srgb_decode(f64::from(d8) / 255.0);
    let read = |blend: Blend| {
        let shown = render_for_display(
            &ctx,
            colour,
            compositor,
            4,
            4,
            [d_lin, d_lin, d_lin, 1.0],
            &[CompositeLayer {
                blend,
                ..bare(&src_tex, (4.0, 4.0))
            }],
        );
        colour.readback8(&ctx, &shown).unwrap()[0]
    };
    // CPU oracles in encoded space (display bytes ARE encoded space, so
    // perceptual results compare directly).
    let s = f64::from(s8) / 255.0;
    let d = f64::from(d8) / 255.0;
    let overlay = if d <= 0.5 {
        2.0 * s * d
    } else {
        1.0 - 2.0 * (1.0 - s) * (1.0 - d)
    };
    let soft_d = if d <= 0.25 {
        ((16.0 * d - 12.0) * d + 4.0) * d
    } else {
        d.sqrt()
    };
    let soft = if s <= 0.5 {
        d - (1.0 - 2.0 * s) * d * (1.0 - d)
    } else {
        d + (2.0 * s - 1.0) * (soft_d - d)
    };
    let hard = if s <= 0.5 {
        2.0 * s * d
    } else {
        1.0 - 2.0 * (1.0 - s) * (1.0 - d)
    };
    // Lighten/Darken run in linear; on solid colours per-channel max/min
    // commutes with the transfer function, so the byte answer is plain.
    let cases: [(Blend, f64, &str); 5] = [
        (Blend::Overlay, overlay, "overlay"),
        (Blend::SoftLight, soft, "soft light"),
        (Blend::HardLight, hard, "hard light"),
        (Blend::Lighten, s.max(d), "lighten"),
        (Blend::Darken, s.min(d), "darken"),
    ];
    for (blend, expect, name) in cases {
        let out = read(blend);
        let expect = (expect * 255.0).round() as i16;
        assert!(
            (i16::from(out) - expect).abs() <= 3,
            "{name}: {out} vs {expect}"
        );
    }
}

#[test]
fn add_blend_adds_light_linearly() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let grey = solid_linear(&ctx, colour, [128, 128, 128, 255], 4, 4);
    let layer = |blend: Blend| CompositeLayer {
        blend,
        ..bare(&grey, (4.0, 4.0))
    };
    let g_lin = srgb_decode(128.0 / 255.0);
    let bg = [g_lin, g_lin, g_lin, 1.0];
    let read = |blend: Blend| {
        let shown = render_for_display(&ctx, colour, compositor, 4, 4, bg, &[layer(blend)]);
        colour.readback8(&ctx, &shown).unwrap()[0]
    };
    let normal = read(Blend::Normal);
    let added = read(Blend::Add);
    assert!((i16::from(normal) - 128).abs() <= 1, "normal {normal}");
    let expect = (srgb_encode(2.0 * g_lin).min(1.0) * 255.0).round() as i16;
    assert!(
        (i16::from(added) - expect).abs() <= 2,
        "add {added} vs {expect}"
    );
}

/// Seeding continues the accumulation exactly: compositing A then B in
/// one call equals compositing A alone, then B seeded on the result —
/// the invariant adjustment-layer staging rests on (docs/06 §1.5). B
/// uses a snapshot blend so the seeded path's snapshot branch is
/// exercised too.
#[test]
fn a_seeded_composite_continues_the_accumulation() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 8, 8);
    let grey = solid_linear(&ctx, colour, [128, 128, 128, 255], 8, 8);
    fn layer(tex: &wgpu::Texture, x: f32, blend: Blend) -> CompositeLayer<'_> {
        CompositeLayer {
            position: (x, 4.0),
            opacity: 60.0,
            blend,
            ..bare(tex, (8.0, 8.0))
        }
    }
    let bg = [0.1, 0.2, 0.3, 1.0];
    let both = compositor.composite(
        &ctx,
        16,
        16,
        bg,
        &[
            layer(&red, 2.0, Blend::Normal),
            layer(&grey, 6.0, Blend::Screen),
        ],
    );
    let first = compositor.composite(&ctx, 16, 16, bg, &[layer(&red, 2.0, Blend::Normal)]);
    let seeded = compositor.composite_seeded(
        &ctx,
        16,
        16,
        [0.0; 4], // ignored: the seed replaces the clear
        &[layer(&grey, 6.0, Blend::Screen)],
        None,
        Some(&first),
        1.0,
        1,
        None,
    );
    let a = crate::fx::common::readback_linear_f32(&ctx, &both, 16, 16).unwrap();
    let b = crate::fx::common::readback_linear_f32(&ctx, &seeded, 16, 16).unwrap();
    assert_eq!(a, b, "seeded continuation must be bit-identical");
}

/// The preview-scale split: `render_scale` shrinks the ALLOCATION while
/// the GEOMETRY stays in logical comp pixels. An opaque quad placed over
/// the right half of a 16×16 comp, composited at 0.5, must come back as an
/// 8×8 target whose right half is the quad and whose left half is still
/// the background — proving the placement matrix was not fed the scaled
/// dims (which would shrink the picture into a corner instead).
#[test]
fn a_render_scale_shrinks_the_target_but_not_the_geometry() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let red = solid_linear(&ctx, colour, [255, 0, 0, 255], 8, 8);
    let out = compositor.composite_seeded(
        &ctx,
        16,
        16,
        [0.0, 0.0, 0.0, 1.0],
        &[CompositeLayer {
            position: (8.0, 8.0),
            ..bare(&red, (8.0, 8.0))
        }],
        None,
        None,
        0.5,
        1,
        None,
    );
    assert_eq!((out.width(), out.height()), (8, 8), "target is scaled");
    let px = crate::fx::common::readback_linear_f32(&ctx, &out, 8, 8).unwrap();
    let red_at = |x: usize, y: usize| px[(y * 8 + x) * 4];
    assert!(
        red_at(6, 6) > 0.9,
        "the bottom-right quarter carries the quad"
    );
    assert!(
        red_at(1, 1) < 0.1,
        "the top-left quarter is still background"
    );
}

/// Per-layer motion blur (docs/06 §4): averaging a moving layer's
/// sub-frame placements widens its coverage, while a static layer (every
/// placement equal) averages back to a full-alpha copy of itself — the
/// premultiplied-average property the pure-additive accumulator gives that
/// the Add blend mode (over-alpha) would not.
#[test]
fn motion_blur_average_widens_coverage_and_preserves_static_alpha() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 4, 4);
    let (w, h) = (40u32, 16u32);
    let sample_at = |x: f32| MbSample {
        position: (x, 6.0),
        anchor: (0.0, 0.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        pre: None,
    };
    let readback = |samples: &[MbSample]| {
        let (tex, _) = compositor.motion_blur_average(
            &ctx,
            w,
            h,
            &white,
            false,
            (4.0, 4.0),
            samples,
            false,
            None,
            None,
            1.0,
            1,
            None,
            None,
        );
        crate::fx::common::readback_linear_f32(&ctx, &tex, w, h).unwrap()
    };
    let alpha = |px: &[f32], x: usize, y: usize| px[(y * w as usize + x) * 4 + 3];
    let covered_cols = |px: &[f32]| {
        (0..w as usize)
            .filter(|&x| (0..h as usize).any(|y| alpha(px, x, y) > 0.01))
            .count()
    };

    // Static: four identical placements — coverage is just the 4px quad,
    // and its interior alpha averages back to 1.0 (4 copies × 1/4), NOT
    // the ~0.68 an over-composited alpha would give.
    let still = [sample_at(18.0); 4];
    let still_px = readback(&still);
    let still_cols = covered_cols(&still_px);
    assert!(
        (3..=5).contains(&still_cols),
        "static coverage {still_cols} ≈ quad width"
    );
    assert!(
        alpha(&still_px, 20, 8) > 0.9,
        "static interior alpha {} must stay opaque (premultiplied average)",
        alpha(&still_px, 20, 8)
    );
    // fp32 payoff (docs/06 §4): four identical placements at 1/N each equal a
    // single full-weight placement BIT-FOR-BIT, anti-aliased edges included —
    // an fp16 accumulator drifts a LSB on the fractional edge coverage.
    let single_px = readback(&[sample_at(18.0)]);
    assert_eq!(
        still_px, single_px,
        "a static layer averaged over N must equal one placement bit-for-bit"
    );

    let moving = [
        sample_at(6.0),
        sample_at(12.0),
        sample_at(18.0),
        sample_at(24.0),
    ];
    let moving_px = readback(&moving);
    let moving_cols = covered_cols(&moving_px);
    assert!(
        moving_cols > still_cols + 5,
        "moving coverage {moving_cols} must widen past static {still_cols}"
    );
}

/// The streaming accumulation and the one that took every texture at once
/// must produce **the same bytes**.
///
/// The streaming form exists to change when memory is held, not what comes
/// out: a motion-blurred frame that shifted by a least significant bit
/// because the samples arrived one at a time would break the promise that
/// export and preview agree, and would break it invisibly. So the previous
/// implementation is kept as an oracle and this asserts against it.
///
/// The weights are deliberately awkward — non-power-of-two, not summing to
/// one — because an equal-weight test over a still scene would pass even if
/// the accumulator had silently dropped to the working format.
#[test]
fn streaming_accumulation_matches_the_one_shot() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();

    // Five genuinely different frames, one more than a pass adds, so an
    // accumulation that lost or reordered one would show.
    let frames: Vec<wgpu::Texture> = [
        [255, 0, 0, 255],
        [0, 255, 0, 200],
        [0, 0, 255, 120],
        [255, 255, 0, 90],
        [10, 200, 90, 255],
    ]
    .into_iter()
    .map(|rgba| solid_linear(&ctx, colour, rgba, 8, 8))
    .collect();

    let weights = [0.37_f32, 0.11, 0.29, 0.13, 0.1];
    let layers: Vec<(&wgpu::Texture, f32)> = frames.iter().zip(weights).collect();

    let one_shot = compositor.accumulate_all_at_once(&ctx, 8, 8, &layers);
    let expected = crate::fx::common::readback_linear_f32(&ctx, &one_shot, 8, 8).unwrap();

    let mut running = compositor.accumulator(&ctx, 8, 8);
    for (frame, weight) in frames.iter().zip(weights) {
        compositor.add_into(&ctx, &mut running, frame, weight);
    }
    let streamed = compositor.resolve(&ctx, running);
    let got = crate::fx::common::readback_linear_f32(&ctx, &streamed, 8, 8).unwrap();

    assert_eq!(
        expected, got,
        "streaming the samples in changed the picture"
    );

    let through_public = compositor.accumulate(&ctx, 8, 8, &layers);
    let public = crate::fx::common::readback_linear_f32(&ctx, &through_public, 8, 8).unwrap();
    assert_eq!(expected, public);
}

#[test]
fn transforms_place_layers_in_comp_pixels() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    let layer = CompositeLayer {
        position: (8.0, 8.0),
        anchor: (4.0, 4.0),
        scale: (50.0, 50.0),
        ..bare(&white, (8.0, 8.0))
    };
    let shown = render_for_display(
        &ctx,
        colour,
        compositor,
        16,
        16,
        [0.0, 0.0, 0.0, 1.0],
        &[layer],
    );
    let back = colour.readback8(&ctx, &shown).unwrap();
    let px = |x: usize, y: usize| back[(y * 16 + x) * 4];
    assert!(px(8, 8) > 250, "centre {}", px(8, 8));
    assert!(px(6, 6) > 250 && px(9, 9) > 250);
    assert!(px(0, 0) < 5 && px(15, 15) < 5);
    assert!(px(4, 8) < 5 && px(11, 8) < 5, "outside the scaled quad");
}

fn rotated_quad<'a>(tex: &'a wgpu::Texture, size: f32, deg: f32) -> CompositeLayer<'a> {
    CompositeLayer {
        position: (size * 0.5, size * 0.5),
        anchor: (size * 0.5, size * 0.5),
        scale: (60.0, 60.0),
        rotation_deg: deg,
        ..bare(tex, (size, size))
    }
}

fn partial_alphas(px: &[f32]) -> usize {
    px.chunks_exact(4)
        .filter(|t| t[3] > 0.01 && t[3] < 0.99)
        .count()
}

/// Test 4: **snapshot blends survive.** A shader-computed blend (Overlay)
/// forces the composite into more than one pass, with the target copied out
/// to a snapshot in between — the trap where a multisample target could not
/// be copied and the resolve had to have happened first (traps 1 and 3 in
/// one scene). The picture must be the anti-aliased one, and it must be a
/// picture at all.
#[test]
fn a_snapshot_blend_composites_across_the_resolve() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    if ctx.sample_count(4) != 4 {
        eprintln!("skipping: this adapter will not multisample the working format at 4");
        return;
    }
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let (w, h) = (64u32, 64u32);
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    let grey = solid_linear(&ctx, colour, [128, 128, 128, 255], 8, 8);
    let render = |samples: u32| {
        let mut over = rotated_quad(&grey, w as f32, 33.0);
        over.blend = Blend::Overlay;
        let tex = compositor.composite_seeded(
            &ctx,
            w,
            h,
            [0.0; 4],
            &[rotated_quad(&white, w as f32, 12.0), over],
            None,
            None,
            1.0,
            samples,
            None,
        );
        crate::fx::common::readback_linear_f32(&ctx, &tex, w, h).unwrap()
    };
    let aliased = render(1);
    let smooth = render(4);
    assert!(
        aliased.chunks_exact(4).any(|t| t[3] > 0.5),
        "the scene must draw something at all"
    );
    assert_eq!(partial_alphas(&aliased), 0, "count 1 leaves hard edges");
    assert!(
        partial_alphas(&smooth) > 20,
        "the snapshot-blend path must anti-alias too"
    );
}

/// Test 6: **an unsupported count degrades calmly.** Asking for a count the
/// adapter will not give must fall back to the highest it will and render —
/// a machine's limit is never a project's error, and never a panic
/// (docs/14-ENGINEERING-RULES.md).
#[test]
fn an_unsupported_sample_count_falls_back_and_still_renders() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let compositor = ctx.compositor();
    let (w, h) = (32u32, 32u32);
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 8, 8);
    for asked in [1u32, 2, 4, 8, 16] {
        let got = ctx.sample_count(asked);
        assert!(
            got == 1 || (got <= asked && crate::SAMPLE_COUNTS.contains(&got)),
            "asked {asked}, got {got}"
        );
    }
    let got = ctx.sample_count(8);
    let tex = compositor.composite_seeded(
        &ctx,
        w,
        h,
        [0.0, 0.0, 0.0, 1.0],
        &[rotated_quad(&white, w as f32, 12.0)],
        None,
        None,
        1.0,
        got,
        None,
    );
    let px = crate::fx::common::readback_linear_f32(&ctx, &tex, w, h).unwrap();
    assert!(
        px.chunks_exact(4).any(|t| t[3] > 0.5),
        "the fallback count must still produce a picture"
    );
}

#[test]
fn a_blurred_layer_keeps_its_mask_and_covers_only_where_it_goes() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let white = solid_linear(&ctx, colour, [255, 255, 255, 255], 4, 4);
    let mask = colour.upload_srgb8(
        &ctx,
        &[[255, 255, 255, 255], [255, 255, 255, 0]].concat(),
        2,
        1,
    );
    let samples = [300.0, 340.0].map(|x| MbSample {
        position: (x, 200.0),
        anchor: (0.0, 0.0),
        scale: (100.0, 100.0),
        rotation_deg: 0.0,
        z: 0.0,
        rotation_x_deg: 0.0,
        rotation_y_deg: 0.0,
        pre: None,
    });
    let (tex, at) = ctx.compositor().motion_blur_average(
        &ctx,
        512,
        512,
        &white,
        false,
        (40.0, 40.0),
        &samples,
        false,
        None,
        None,
        1.0,
        1,
        None,
        Some(&mask),
    );
    assert_eq!((at.x, at.y, at.w, at.h), (256.0, 128.0, 128.0, 128.0));
    let px = crate::fx::common::readback_linear_f32(&ctx, &tex, 128, 128).unwrap();
    let alpha = |x: usize| px[((220 - 128) * 128 + x - 256) * 4 + 3];
    assert_eq!(
        [302, 337, 342, 377, 290].map(alpha),
        [0.5, 0.0, 0.5, 0.0, 0.0]
    );
}

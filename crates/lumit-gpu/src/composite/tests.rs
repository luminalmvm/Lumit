use super::*;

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

mod compositing;
mod perceptual;

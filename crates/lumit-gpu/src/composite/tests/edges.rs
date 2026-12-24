use super::*;

#[test]
fn a_cut_out_keeps_its_colour_at_its_edge() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let half: Vec<u8> = (0..64)
        .flat_map(|i| if i % 8 < 4 { [255, 0, 0, 255] } else { [0; 4] })
        .collect();
    let bytes = colour.upload_srgb8(&ctx, &half, 8, 8);
    let linear = colour.linearise(&ctx, &bytes);
    for (texture, blend) in [
        (&bytes, Blend::Normal),
        (&linear, Blend::Normal),
        (&linear, Blend::Multiply),
    ] {
        let layer = CompositeLayer {
            scale: (400.0, 400.0),
            blend,
            ..bare(texture, (8.0, 8.0))
        };
        let shown = render_for_display(&ctx, colour, ctx.compositor(), 32, 32, [1.0; 4], &[layer]);
        let back = colour.readback8(&ctx, &shown).unwrap();
        let row = &back[16 * 32 * 4..17 * 32 * 4];
        let reds: Vec<u8> = row.chunks_exact(4).map(|p| p[0]).collect();
        let greens: Vec<u8> = row.chunks_exact(4).map(|p| p[1]).collect();
        assert!(reds.iter().all(|r| *r > 252), "{blend:?}: {reds:?}");
        assert!(greens.iter().any(|g| (20..235).contains(g)), "{greens:?}");
    }
}

#[test]
fn a_layer_shows_as_itself_over_nothing_in_every_blend_mode() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let colour = ctx.colour();
    let filled = |px: [u8; 4]| {
        let bytes = colour.upload_srgb8(&ctx, &px.repeat(64), 8, 8);
        colour.linearise(&ctx, &bytes)
    };
    let own = [200u8, 120, 60, 255];
    let (over, under) = (filled(own), filled([90, 180, 220, 255]));
    let draw = |blend: Blend, share: f32, backdrop: [f64; 4]| {
        let below = CompositeLayer {
            opacity: share,
            ..bare(&under, (8.0, 8.0))
        };
        let above = CompositeLayer {
            blend,
            ..bare(&over, (8.0, 8.0))
        };
        let made = ctx
            .compositor()
            .composite(&ctx, 8, 8, backdrop, &[below, above]);
        colour.readback_linear_f32(&ctx, &made).unwrap()[..4].to_vec()
    };
    let clear = [0.0; 4];
    let plain = draw(Blend::Normal, 0.0, clear);
    for blend in [
        Blend::Multiply,
        Blend::Screen,
        Blend::Overlay,
        Blend::SoftLight,
        Blend::HardLight,
        Blend::Lighten,
        Blend::Darken,
        Blend::Subtract,
        Blend::ColourBurn,
        Blend::LinearBurn,
        Blend::DarkerColour,
        Blend::ColourDodge,
        Blend::LighterColour,
        Blend::VividLight,
        Blend::LinearLight,
        Blend::PinLight,
        Blend::HardMix,
        Blend::Difference,
        Blend::Exclusion,
        Blend::Divide,
        Blend::Hue,
        Blend::Saturation,
        Blend::Colour,
        Blend::Luminosity,
    ] {
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.004);
        let alone = draw(blend, 0.0, clear);
        assert!(
            near(&alone, &plain),
            "{blend:?}: {alone:?} is not {plain:?}"
        );
        if matches!(blend, Blend::Screen | Blend::Lighten | Blend::LighterColour) {
            continue;
        }
        let (full, half) = (draw(blend, 100.0, clear), draw(blend, 50.0, clear));
        let want: Vec<f32> = full
            .iter()
            .zip(&plain)
            .map(|(f, p)| (f + p) / 2.0)
            .collect();
        assert!(near(&half, &want), "{blend:?}: {half:?} is not {want:?}");
    }
}

#[test]
fn skipping_the_smoothing_where_no_edge_needs_it_keeps_the_picture() {
    let Some(ctx) = crate::test_support::lease() else {
        crate::no_adapter();
        return;
    };
    let samples = ctx.sample_count(8);
    if samples == 1 {
        return;
    }
    let (w, h) = (96u32, 64u32);
    let painted = |seed: u32| {
        let px: Vec<u8> = (0..w * h * 4)
            .map(|i| ((i.wrapping_mul(2_654_435_761) ^ seed) >> 13) as u8)
            .collect();
        let src = ctx.colour().upload_srgb8(&ctx, &px, w, h);
        ctx.colour().linearise(&ctx, &src)
    };
    let pictures = [3, 77, 1234, 98_765].map(painted);
    let size = (w as f32, h as f32);
    let layers = || {
        let mut placed = pictures.each_ref().map(|t| bare(t, size));
        placed[1].position = (12.0, -9.0);
        placed[1].opacity = 60.0;
        placed[2].scale = (131.0, 157.0);
        placed[2].position = (-7.3, -4.9);
        placed[2].blend = Blend::Overlay;
        placed[2].opacity = 45.0;
        placed[3].anchor = (48.0, 32.0);
        placed[3].position = (48.0, 32.0);
        placed[3].scale = (300.0, 300.0);
        placed[3].rotation_deg = 31.0;
        placed[3].blend = Blend::Add;
        placed[3].opacity = 30.0;
        placed.to_vec()
    };
    let draw = |layers: &[CompositeLayer<'_>]| {
        let tex = ctx.compositor().composite_seeded(
            &ctx,
            w,
            h,
            [0.1, 0.0, 0.2, 0.5],
            layers,
            None,
            None,
            1.0,
            samples,
            None,
        );
        crate::fx::common::readback_linear_f32(&ctx, &tex, w, h).unwrap()
    };
    let without = draw(&layers());
    let mut unseen = layers();
    let mut hidden = rotated_quad(&pictures[0], 40.0, 12.0);
    hidden.opacity = 0.0;
    unseen.push(hidden);
    let smoothed = draw(&unseen);
    let apart = without
        .iter()
        .zip(&smoothed)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(apart <= 1.0 / 1024.0, "{apart}");
}

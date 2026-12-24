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

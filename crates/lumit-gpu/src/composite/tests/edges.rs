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

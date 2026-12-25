use crate::fx::cpu::matte_morph;

/// One resolved Stroke **style** (docs/impl/layer-styles.md §4), reduced
/// to what both paths read. The Position choice is already spent into the two
/// half-widths host-side (`StrokeStyle::packed`), so neither path branches on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StrokeContourParams {
    /// Scene-linear RGB; the band's coverage supplies the rest.
    pub colour: [f32; 3],
    /// Opacity ÷ 100.
    pub opacity: f32,
    /// How far the alpha is grown outward before the band is cut, raster pixels.
    pub grow_px: f32,
    /// How far it is shrunk inward, raster pixels.
    pub shrink_px: f32,
    /// 0..1, blended against the unprocessed input.
    pub mix: f32,
}

/// Stroke (**style**) — the CPU reference and §1.6 oracle.
///
/// **In plain terms.** Take the layer's own shape, make one copy a little
/// fatter and one a little thinner, and the ring between the two *is* the
/// stroke. Which side of the edge the thickness is spent on is entirely which
/// of the two copies moved: Outside fattens, Inside thins, Centre does half of
/// each. Outside the shape the band lies under it; inside, it replaces its colour.
///
/// This is an **alpha-contour** stroke and deliberately not the Stroke *effect*,
/// which paints a mask's own path — a different input and a different machine.
///
/// Because the fat copy is never smaller than the shape and the thin one never
/// larger, Outside cannot put a pixel inside the shape and Inside cannot put one
/// outside it; that is arithmetic, not a clip, and the tests pin it.
///
/// Both copies come from [`matte_morph`], the screen matte's own shrink/grow:
/// same running min/max and fractional easing, so Size drags smoothly and no
/// second morphology needs keeping in step. The thin copy reads clear past the
/// picture's edge, so Inside also strokes a layer that fills its picture.
// ponytail: two full-frame scratch buffers per call, plus the two `matte_morph`
// takes for itself — the CPU path is the §1.6 oracle, not the fast path, and the
// GPU twin allocates nothing beyond its two work textures. Upgrade: a fused
// two-channel pass writing max and min together, as the WGSL kernel already
// does. Trigger: a CPU-fallback export where the styles show in the profile.
pub fn stroke_contour(rgba: &mut [f32], w: u32, h: u32, p: &StrokeContourParams) {
    // `matte_morph` reads channel 0 and writes the same number to all four, so
    // the alpha is copied across the lot on the way in — which is also what
    // makes a zero half-width the bit-exact identity on either copy.
    let alpha: Vec<f32> = rgba.chunks_exact(4).flat_map(|q| [q[3]; 4]).collect();
    let mut grown = alpha.clone();
    matte_morph(&mut grown, w, h, p.grow_px, false);
    let mut shrunk = alpha;
    matte_morph(&mut shrunk, w, h, -p.shrink_px, true);

    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        let o = [px[0], px[1], px[2], px[3]];
        let outer = (grown[i * 4] - o[3]).clamp(0.0, 1.0) * p.opacity;
        let inner = (o[3] - shrunk[i * 4]).clamp(0.0, 1.0) * p.opacity;
        let kept = if o[3] > 0.0 { 1.0 - inner / o[3] } else { 1.0 };
        for c in 0..3 {
            let over = o[c] * kept + p.colour[c] * (inner + outer);
            px[c] = o[c] * (1.0 - p.mix) + over * p.mix;
        }
        let over_a = o[3] + outer;
        px[3] = o[3] * (1.0 - p.mix) + over_a * p.mix;
    }
}

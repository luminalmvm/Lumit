use super::*;
use crate::fx::{cpu, registry::EffectMetadata, schema::ParamKind};
use crate::model::EffectInstance;

fn style(name: &str) -> EffectInstance {
    crate::fx::builtins::instantiate(name).unwrap_or_else(|| panic!("{name} is a declared style"))
}

#[test]
fn normalising_dedupes_and_restores_the_pinned_order() {
    let mut list = vec![
        style("style_stroke"),
        style("style_colour_overlay"),
        style("style_drop_shadow"),
        // A second Colour overlay: the invariant is at most one per style, and
        // the *first* is the one kept, so an id can be followed across the call.
        style("style_colour_overlay"),
        style("style_outer_glow"),
    ];
    let kept = list[1].id;
    normalise_styles(&mut list);
    assert_eq!(
        list.iter()
            .map(|s| s.effect.match_name.as_str())
            .collect::<Vec<_>>(),
        vec![
            "style_drop_shadow",
            "style_outer_glow",
            "style_colour_overlay",
            "style_stroke"
        ]
    );
    assert_eq!(
        list[2].id, kept,
        "the duplicate that goes is the later one, not the one already there"
    );
    assert_eq!(
        outer_prefix(&list),
        2,
        "sorted, the outer styles are exactly the leading run"
    );
}

#[test]
fn an_unknown_style_survives_and_sorts_last() {
    let mut future = style("style_stroke");
    future.effect.match_name = "style_from_the_future".into();
    let mut list = vec![future, style("style_drop_shadow")];
    normalise_styles(&mut list);
    assert_eq!(list.len(), 2, "nothing is discarded");
    assert_eq!(list[0].effect.match_name, "style_drop_shadow");
    assert_eq!(list[1].effect.match_name, "style_from_the_future");
    assert!(!style_is_outer("style_from_the_future"));
}

/// **The rule that keeps the render's parallel lists 1:1 without a slot per
/// style** (§3). `build.rs` fills its matte, layer-input, mask-path and points
/// lists by walking `layer.effects` only, and `run_ops` advances each counter on
/// the *op's own schema*. A style that declared any of those rows would advance
/// a counter nothing had filled and hand the next effect somebody else's picture
/// — so no style declares one, and this is where that is enforced.
#[test]
fn no_style_declares_a_row_the_render_would_have_to_fill() {
    for def in all() {
        let s = def.schema();
        let name = s.match_name;
        assert!(
            s.matte.param().is_none(),
            "{name} declares a Matte; the injected row is suppressed on \
             styles (matte = false) because a style dresses the layer's own alpha"
        );
        assert!(
            s.layer_input().is_none(),
            "{name} declares a layer input, which the style seam fills no slot for"
        );
        assert_eq!(
            s.mask_path_count(),
            0,
            "{name} declares a mask-path row, which the style seam fills no slot for"
        );
        assert!(
            !crate::fx::points::wants_carriage(def.signature()),
            "{name} declares a points port, which the style seam fills no slot for"
        );
        assert!(
            !s.params
                .iter()
                .any(|p| matches!(p.kind, ParamKind::File { .. })),
            "{name} declares a file row, which the style seam loads nothing for"
        );
    }
}

/// A premultiplied mid-grey square in the middle of an otherwise empty image.
///
/// Grey rather than white so an overlay's default white is visibly a change:
/// a white square under a white overlay is the one picture where "did anything
/// happen" cannot be answered.
fn square(w: u32, h: u32, alpha: f32) -> Vec<f32> {
    let mut px = vec![0.0f32; (w * h * 4) as usize];
    for y in (h / 4)..(3 * h / 4) {
        for x in (w / 4)..(3 * w / 4) {
            let d = ((y * w + x) * 4) as usize;
            for c in 0..3 {
                px[d + c] = 0.25 * alpha;
            }
            px[d + 3] = alpha;
        }
    }
    px
}

#[test]
fn spread_at_full_hardens_the_shadow() {
    let (w, h) = (32u32, 32u32);
    let opacity = 0.5f32;
    let params = |spread: f32| cpu::DropShadowParams {
        colour: [0.0, 0.0, 0.0],
        opacity,
        // Straight down-right, far enough clear of the square that the band the
        // shadow lands on is shadow and nothing else.
        offset: [6.0, 6.0],
        softness_px: 6.0,
        shadow_only: true,
        mix: 1.0,
        spread_scale: cpu::spread_scale(spread),
        knockout: false,
        invert: false,
        inner: false,
        twin: false,
    };
    let ramps = |spread: f32| {
        let mut px = square(w, h, 1.0);
        cpu::drop_shadow(&mut px, w, h, &params(spread));
        px.chunks_exact(4)
            .filter(|p| p[3] > 0.05 * opacity && p[3] < 0.95 * opacity)
            .count()
    };
    let soft = ramps(0.0);
    let hard = ramps(100.0);
    assert!(soft > 100, "a Spread 0 shadow is mostly ramp, got {soft}");
    assert!(
        hard * 8 < soft,
        "Spread 100 must be a hard edge: {hard} ramp pixels against {soft}"
    );
}

#[test]
fn a_colour_overlay_adds_no_pixels_outside_the_alpha() {
    let (w, h) = (16u32, 16u32);
    let before = square(w, h, 1.0);
    let mut after = before.clone();
    let inst = style("style_colour_overlay");
    let ops = crate::fx::resolved::resolve_stack(
        std::slice::from_ref(&inst),
        0.0,
        1000.0,
        1.0,
        &crate::fx::markers::MarkerContext::NONE,
        std::sync::Arc::new(crate::expression::ExpressionContext::detached()),
    );
    assert_eq!(ops.len(), 1, "a style resolves through the ordinary walk");
    cpu::apply_stack(&mut after, w, h, &ops);
    for (i, (a, b)) in before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .enumerate()
    {
        assert_eq!(a[3], b[3], "pixel {i}: the alpha is never touched");
        if a[3] == 0.0 {
            assert_eq!(
                [b[0], b[1], b[2]],
                [0.0, 0.0, 0.0],
                "pixel {i} is outside the shape and must stay empty"
            );
        }
    }
    assert!(
        before != after,
        "the default white overlay must actually change the grey square"
    );
}

#[test]
fn a_styled_layer_survives_a_save() {
    let mut layer = crate::edits::base_layer(
        "plate".into(),
        crate::model::LayerKind::Null,
        crate::time::Rational::ONE,
        Default::default(),
    );
    layer.styles = vec![style("style_colour_overlay")];
    let dressed = serde_json::to_string(&layer).unwrap();
    let back: crate::model::Layer = serde_json::from_str(&dressed).unwrap();
    assert_eq!(back, layer, "and a styled layer round-trips whole");
}

// ---------------------------------------------------------------------------
// The five kernels of §10's second package (docs/impl/layer-styles.md §9).
//
// These read the typed structs straight, rather than through `resolve_stack`,
// because what is under test is the arithmetic each style packs — the walk that
// carries it is already pinned above, and going through it twice would only make
// a kernel failure read as a resolution failure.
// ---------------------------------------------------------------------------

use crate::fx::params::Params;
use crate::fx::styles::defs::{BevelEmboss, GradientOverlay, InnerShadow, StrokeStyle};

#[test]
fn an_inner_shadow_leaves_no_pixel_outside_the_shape() {
    let (w, h) = (32u32, 32u32);
    let before = square(w, h, 1.0);
    let mut after = before.clone();
    let mut inner = InnerShadow::read(Params::EMPTY);
    inner.opacity = 100.0;
    inner.distance = 5.0;
    inner.softness = 4.0;
    cpu::drop_shadow(&mut after, w, h, &inner.packed());

    for (i, (a, b)) in before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .enumerate()
    {
        assert_eq!(a[3], b[3], "pixel {i}: an interior style never moves alpha");
        if a[3] == 0.0 {
            assert_eq!(
                [b[0], b[1], b[2]],
                [0.0, 0.0, 0.0],
                "pixel {i} is outside the shape and must stay empty"
            );
        }
    }
    assert_ne!(before, after, "and it darkened something");
    let at = |x: u32, y: u32| after[((y * w + x) * 4) as usize];
    let (near, far) = (at(w / 4 + 1, h / 4 + 1), at(3 * w / 4 - 2, 3 * h / 4 - 2));
    assert!(
        near < far,
        "the inner shadow must darken the light-ward edge more than the far one: \
         {near} against {far}"
    );
}

#[test]
fn stroke_outside_adds_nothing_inside_and_inside_nothing_outside() {
    let (w, h) = (32u32, 32u32);
    let before = square(w, h, 1.0);
    let run = |position: u32| {
        let mut s = StrokeStyle::read(Params::EMPTY);
        s.position = position;
        s.size = 3.0;
        s.opacity = 100.0;
        s.stroke_colour = [1.0, 0.0, 0.0, 1.0];
        let mut px = before.clone();
        stroke::stroke_contour(&mut px, w, h, &s.packed());
        px
    };
    let changed = |after: &[f32], want_inside: bool| {
        let mut hits = 0usize;
        for (i, (a, b)) in before
            .chunks_exact(4)
            .zip(after.chunks_exact(4))
            .enumerate()
        {
            if a == b {
                continue;
            }
            hits += 1;
            assert_eq!(
                a[3] > 0.0,
                want_inside,
                "pixel {i} changed on the wrong side of the edge"
            );
        }
        hits
    };
    assert!(changed(&run(0), false) > 0, "Outside must draw a band");
    assert!(changed(&run(1), true) > 0, "Inside must draw one too");

    let centre = run(2);
    let (mut out_hits, mut in_hits) = (0usize, 0usize);
    for (a, b) in before.chunks_exact(4).zip(centre.chunks_exact(4)) {
        if a != b {
            if a[3] > 0.0 {
                in_hits += 1;
            } else {
                out_hits += 1;
            }
        }
    }
    assert!(
        out_hits > 0 && in_hits > 0,
        "Centre must straddle the edge: {out_hits} outside, {in_hits} inside"
    );
}

#[test]
fn a_gradient_overlay_is_clipped_to_the_alpha_and_reverses_in_place() {
    let (w, h) = (32u32, 32u32);
    let before = square(w, h, 1.0);
    let run = |reverse: bool| {
        let mut g = GradientOverlay::read(Params::EMPTY);
        g.reverse = reverse;
        let p = g.packed(w, h);
        assert!(p.clip_to_alpha, "an overlay is not a generator");
        let mut px = before.clone();
        cpu::gradient::gradient(&mut px, w, h, &p);
        px
    };
    let plain = run(false);
    let reversed = run(true);

    for (i, (a, b)) in before
        .chunks_exact(4)
        .zip(plain.chunks_exact(4))
        .enumerate()
    {
        assert_eq!(a[3], b[3], "pixel {i}: the overlay never touches alpha");
        if a[3] == 0.0 {
            assert_eq!(
                [b[0], b[1], b[2]],
                [0.0, 0.0, 0.0],
                "pixel {i} is outside the shape and must stay empty"
            );
        }
    }
    let at = |px: &[f32], y: u32| px[((y * w + w / 2) * 4) as usize];
    let (top, bottom) = (h / 4 + 1, 3 * h / 4 - 2);
    assert!(
        at(&plain, top) > at(&plain, bottom),
        "the ramp runs light to dark down the layer"
    );
    assert!(
        at(&reversed, top) < at(&reversed, bottom),
        "and Reverse turns it round"
    );
}

#[test]
fn a_huge_stroke_asks_for_no_more_room_than_it_is_drawn_in() {
    use crate::fx::params::{ParamId, Value};
    use crate::fx::registry::EffectDef;
    let room = |size: f32| {
        let row = [(ParamId::new("size"), Value::Float(size))];
        crate::fx::styles::defs::StrokeStyleDef.spread_px(Params::new(&row))
    };
    assert_eq!(room(40.0), [40.0, 40.0]);
    assert_eq!(room(1.0e9), [cpu::MATTE_MORPH_MAX_PX; 2]);
}

#[test]
fn a_bevel_is_lit_from_above_left_and_stays_on_its_side_of_the_edge() {
    let (w, h) = (32u32, 32u32);
    let before: Vec<f32> = square(w, h, 1.0)
        .chunks_exact(4)
        .flat_map(|q| [q[0] * 0.5, q[1] * 0.5, q[2] * 0.5, q[3]])
        .collect();
    for technique in [0, 1, 2] {
        for bevel_style in [0, 1] {
            let mut bevel = BevelEmboss::read(Params::EMPTY);
            bevel.technique = technique;
            bevel.bevel_style = bevel_style;
            bevel.size = 4.0;
            let mut after = before.clone();
            super::bevel::bevel_emboss(&mut after, w, h, &bevel.packed());
            for (a, b) in before.chunks_exact(4).zip(after.chunks_exact(4)) {
                let own_side = (a[3] > 0.0) == (bevel_style == 1);
                assert!(own_side || a == b, "technique {technique} {bevel_style}");
            }
            let at = |x: u32, y: u32| after[((y * w + x) * 4) as usize];
            let (near, far) = if bevel_style == 1 {
                (w / 4 + 1, 3 * w / 4 - 2)
            } else {
                (w / 4 - 2, 3 * w / 4 + 1)
            };
            assert!(
                at(near, h / 2) > at(far, h / 2) + 0.1,
                "technique {technique} {bevel_style}: {} against {}",
                at(near, h / 2),
                at(far, h / 2)
            );
        }
    }
}

#[test]
fn a_gradient_overlay_runs_from_edge_to_edge_of_a_small_picture() {
    use crate::fx::registry::EffectDef as _;
    let (w, h) = (64u32, 64u32);
    let mut px = vec![0.0f32; (w * h * 4) as usize];
    for y in 40..56 {
        for x in 8..24 {
            let d = ((y * w + x) * 4) as usize;
            px[d..d + 4].copy_from_slice(&[0.2, 0.2, 0.2, 1.0]);
        }
    }
    crate::fx::styles::defs::GradientOverlayDef.apply_cpu(&mut px, w, h, Params::EMPTY);
    let at = |y: u32| px[((y * w + 16) * 4) as usize];
    assert!(at(40) > 0.8 && at(55) < 0.05, "{} to {}", at(40), at(55));
}

#[test]
fn satin_on_multiply_shades_the_layer_once() {
    use crate::fx::{params::Value, registry::EffectDef as _, schema::BLEND_ID};
    let multiply = [(BLEND_ID, Value::Choice(2))];
    let seam = |schema| cpu::blend_seam(schema, Params::new(&multiply));
    assert!(seam(defs::SatinDef.schema()).is_none());
    assert!(seam(defs::InnerGlowDef.schema()).is_some());
}

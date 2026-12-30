use lumit_core::text::{Caps, ParagraphStyle, TextStyle};

use super::*;

const WHITE: LinearColour = LinearColour([1.0, 1.0, 1.0, 1.0]);

/// Kerned Inter, which is enough to take the styled path.
fn kerned() -> TextStyle {
    TextStyle {
        kerning: Kerning::Metrics,
        ..TextStyle::default()
    }
}

fn block<'a>(text: &'a str, style: &'a TextStyle, paragraph: &'a ParagraphStyle) -> TextBlock<'a> {
    TextBlock {
        text,
        size: 72.0,
        fill: WHITE,
        style,
        paragraph,
        boxed: false,
    }
}

fn line_width(text: &str, style: &TextStyle) -> f32 {
    let paragraph = ParagraphStyle::default();
    let l = layout(&block(text, style, &paragraph), false);
    let carets = &l.lines[0].carets;
    carets[carets.len() - 1] - carets[0]
}

fn ink(r: &RasterText) -> u64 {
    r.rgba.chunks_exact(4).map(|p| u64::from(p[3])).sum()
}

#[test]
fn the_layout_box_is_the_rasters_own_size() {
    let paragraph = ParagraphStyle::default();
    let stroked = TextStyle {
        stroke_on: true,
        stroke_width: 9.0,
        baseline_shift: 14.0,
        ..kerned()
    };
    for style in [kerned(), stroked] {
        for text in ["Hello", "two\nlines", "gjpq", ""] {
            let b = block(text, &style, &paragraph);
            let r = rasterise(&b, &[]);
            let l = layout(&b, false);
            assert_eq!((l.width, l.height), (r.width, r.height), "{text:?}");
            let a = rasterise(&b, &[GlyphXform::default()]);
            let la = layout(&b, true);
            assert_eq!(
                (la.width, la.height),
                (a.width, a.height),
                "{text:?} animated"
            );
        }
    }
}

#[test]
fn empty_styled_text_is_one_transparent_pixel_with_a_caret() {
    let (style, paragraph) = (kerned(), ParagraphStyle::default());
    let b = block("", &style, &paragraph);
    let r = rasterise(&b, &[]);
    assert_eq!((r.width, r.height, r.rgba[3]), (1, 1, 0));
    let l = layout(&b, false);
    assert_eq!(l.lines.len(), 1);
    assert_eq!(l.lines[0].carets.len(), 1);
    assert!(l.lines[0].baseline > 0.0);
}

#[test]
fn kerning_pulls_a_pair_together() {
    let off = TextStyle {
        ligatures: false,
        ..TextStyle::default()
    };
    let on = TextStyle {
        ligatures: false,
        ..kerned()
    };
    assert!(line_width("AV", &on) < line_width("AV", &off) - 1.0);
}

#[test]
fn tracking_adds_room_between_letters_only() {
    let tracked = TextStyle {
        tracking: 100.0,
        ..kerned()
    };
    let grown = line_width("HHHH", &tracked) - line_width("HHHH", &kerned());
    assert!((grown - 3.0 * 7.2).abs() < 0.01, "{grown}");
}

#[test]
fn horizontal_scale_squeezes_the_line() {
    let half = TextStyle {
        scale_x: 50.0,
        ..kerned()
    };
    let (full, squeezed) = (line_width("Lumit", &kerned()), line_width("Lumit", &half));
    assert!((squeezed - full * 0.5).abs() < 0.01, "{squeezed} vs {full}");
}

#[test]
fn all_caps_sets_the_capitals() {
    let caps = TextStyle {
        caps: Caps::All,
        ..kerned()
    };
    assert!((line_width("lumit", &caps) - line_width("LUMIT", &kerned())).abs() < 0.01);
    let small = TextStyle {
        caps: Caps::Small,
        ..kerned()
    };
    assert!(line_width("lumit", &small) < line_width("LUMIT", &kerned()) * 0.8);
}

#[test]
fn a_break_starts_a_new_line_one_leading_down() {
    let paragraph = ParagraphStyle::default();
    let auto = layout(&block("one\ntwo", &kerned(), &paragraph), false);
    assert_eq!(auto.lines.len(), 2);
    assert_eq!((auto.lines[0].start, auto.lines[1].start), (0, 4));
    assert_eq!(auto.lines[0].carets.len(), 4);
    assert!((auto.lines[1].baseline - auto.lines[0].baseline - 72.0 * 1.2).abs() < 0.01);

    let set = TextStyle {
        leading: Some(100.0),
        ..kerned()
    };
    let spaced = ParagraphStyle {
        space_before: 6.0,
        space_after: 4.0,
        ..ParagraphStyle::default()
    };
    let l = layout(&block("one\r\ntwo\rthree", &set, &spaced), false);
    assert_eq!(
        l.lines.iter().map(|l| l.start).collect::<Vec<_>>(),
        [0, 5, 9]
    );
    assert!((l.lines[1].baseline - l.lines[0].baseline - 110.0).abs() < 0.01);
}

#[test]
fn alignment_moves_the_short_line() {
    let start = |align| {
        let paragraph = ParagraphStyle {
            align,
            ..ParagraphStyle::default()
        };
        let l = layout(
            &block("a long first line\nshort", &kerned(), &paragraph),
            false,
        );
        (l.lines[0].carets[0], l.lines[1].carets[0])
    };
    let (left, centre, right) = (
        start(TextAlign::Left),
        start(TextAlign::Centre),
        start(TextAlign::Right),
    );
    assert!((left.0 - centre.0).abs() < 0.01 && (left.0 - right.0).abs() < 0.01);
    assert!((left.1 - left.0).abs() < 0.01);
    assert!(right.1 > centre.1 && centre.1 > left.1);
    assert!(((right.1 - left.1) * 0.5 - (centre.1 - left.1)).abs() < 0.01);

    let indented = ParagraphStyle {
        indent_left: 30.0,
        indent_first: 10.0,
        ..ParagraphStyle::default()
    };
    let l = layout(&block("short", &kerned(), &indented), false);
    assert!((l.lines[0].carets[0] - left.0 - 40.0).abs() < 0.01);
}

#[test]
fn a_box_wraps_and_justifies() {
    let text = "one two three four five six";
    let boxed = |justify| ParagraphStyle {
        box_width: 400.0,
        justify,
        ..ParagraphStyle::default()
    };
    let ragged = layout(&block(text, &kerned(), &boxed(false)), false);
    assert!(ragged.lines.len() > 1);
    assert!((ragged.right - ragged.left - 400.0).abs() < 0.01);
    let first = &ragged.lines[0];
    assert_eq!(ragged.lines[1].start, first.start + first.carets.len());
    assert!(first.carets.last().unwrap() - ragged.left < 400.0);

    let full = layout(&block(text, &kerned(), &boxed(true)), false);
    assert_eq!(full.lines.len(), ragged.lines.len());
    assert!((full.lines[0].carets.last().unwrap() - full.right).abs() < 0.01);
    let last = full.lines.last().unwrap();
    assert!(last.carets.last().unwrap() < &(full.right - 1.0));
}

#[test]
fn shrink_to_fit_keeps_a_long_line_inside_the_box() {
    let text = "one two three four five six";
    let boxed = |shrink| ParagraphStyle {
        box_width: 400.0,
        shrink,
        ..ParagraphStyle::default()
    };
    let wrapped = layout(&block(text, &kerned(), &boxed(false)), false);
    assert!(wrapped.lines.len() > 1);

    let fitted = layout(&block(text, &kerned(), &boxed(true)), false);
    assert_eq!(fitted.lines.len(), 1);
    let carets = &fitted.lines[0].carets;
    let width = carets[carets.len() - 1] - carets[0];
    assert!(width <= 400.0 && width > 399.0, "{width}");
}

#[test]
fn an_outline_adds_ink_and_room_for_it() {
    let paragraph = ParagraphStyle::default();
    let outlined = TextStyle {
        stroke_on: true,
        stroke: LinearColour([1.0, 0.0, 0.0, 1.0]),
        stroke_width: 8.0,
        ..kerned()
    };
    let plain = rasterise(&block("Lumit", &kerned(), &paragraph), &[]);
    let stroked = rasterise(&block("Lumit", &outlined, &paragraph), &[]);
    assert!(ink(&stroked) > ink(&plain));
    assert_eq!(stroked.width, plain.width + 8);
    assert!(stroked
        .rgba
        .chunks_exact(4)
        .any(|p| p[3] == 255 && p[0] == 255 && p[1] == 0));
    let white = |r: &RasterText| r.rgba.chunks_exact(4).filter(|p| p == &[255; 4]).count();
    let [apart, together] = [false, true].map(|strokes_together| {
        let wide = TextStyle {
            stroke_over: false,
            stroke_width: 30.0,
            strokes_together,
            ..outlined.clone()
        };
        white(&rasterise(&block("Lumit", &wide, &paragraph), &[]))
    });
    assert_eq!(together, white(&plain));
    assert!(apart < together, "{apart} {together}");

    let hollow = TextStyle {
        fill_on: false,
        ..outlined
    };
    let ring = rasterise(&block("Lumit", &hollow, &paragraph), &[]);
    assert!(ring.rgba.chunks_exact(4).all(|p| p[3] == 0 || p[1] < 255));
}

#[test]
fn faux_bold_and_superscript_change_the_ink() {
    let paragraph = ParagraphStyle::default();
    let regular = ink(&rasterise(&block("Lumit", &kerned(), &paragraph), &[]));
    let bold = TextStyle {
        faux_bold: true,
        ..kerned()
    };
    assert!(ink(&rasterise(&block("Lumit", &bold, &paragraph), &[])) > regular);
    let raised = TextStyle {
        script: Script::Superscript,
        ..kerned()
    };
    assert!(ink(&rasterise(&block("Lumit", &raised, &paragraph), &[])) < regular / 2);
}

#[test]
fn a_missing_font_falls_back_to_the_built_in_face() {
    let paragraph = ParagraphStyle::default();
    let missing = TextStyle {
        family: "No Such Family 6f1c".into(),
        face: "Bold".into(),
        ..kerned()
    };
    let a = rasterise(&block("Lumit", &missing, &paragraph), &[]);
    let b = rasterise(&block("Lumit", &kerned(), &paragraph), &[]);
    assert_eq!((a.width, a.height), (b.width, b.height));
    assert_eq!(a.rgba, b.rgba);
}

#[test]
fn an_animator_fades_a_styled_letter() {
    let paragraph = ParagraphStyle::default();
    let style = kerned();
    let b = block("HH", &style, &paragraph);
    let still = rasterise(&b, &[GlyphXform::default(), GlyphXform::default()]);
    let gone = GlyphXform {
        opacity: 0.0,
        ..GlyphXform::default()
    };
    let faded = rasterise(&b, &[GlyphXform::default(), gone]);
    assert_eq!((still.width, still.height), (faded.width, faded.height));
    let (whole, half) = (ink(&still), ink(&faded));
    assert!(half * 2 > whole - whole / 10 && half * 2 < whole + whole / 10);
}

#[test]
fn styled_text_runs_along_a_path_and_converts_to_outlines() {
    let paragraph = ParagraphStyle::default();
    let style = TextStyle {
        stroke_on: true,
        stroke_width: 3.0,
        ..kerned()
    };
    let b = block("Lumit", &style, &paragraph);
    let path = MaskPolyline {
        points: vec![[20.0, 120.0], [400.0, 120.0]],
        arc: vec![0.0, 380.0],
        closed: false,
        feather: 0.0,
        expansion: 0.0,
        corners: Vec::new(),
    };
    let window = crate::window::Window {
        scale: 1.0,
        corner: (0.0, 0.0),
        size: (420, 200),
    };
    let r = RasterText {
        width: 420,
        height: 200,
        rgba: crate::window::rasterise(&b, &[], Some((&path, 0.0)), [0; 4], &window, false),
    };
    assert!(ink(&r) > 10_000);
    let top: u64 = r.rgba[..420 * 40 * 4]
        .chunks_exact(4)
        .map(|p| u64::from(p[3]))
        .sum();
    assert_eq!(top, 0);

    assert_eq!(outlines(&b, None, 0.0, &[]).0.len(), 5);
    let groups = crate::shape_items(&b, None, 0.0);
    assert_eq!(groups.len(), 5, "a group for each letter");
    assert!(lumit_core::shape::modifier::items(&groups)
        .iter()
        .all(|i| i.stroke.is_some() && i.stroke_width.value_at(0.0) == 3.0));
}

#[test]
fn a_plate_draws_behind_the_words_and_the_raster_holds_it() {
    let paragraph = ParagraphStyle::default();
    let style = TextStyle {
        plate_on: true,
        plate: LinearColour([1.0, 0.0, 0.0, 1.0]),
        plate_padding: 40.0,
        ..kerned()
    };
    let b = block("HH", &style, &paragraph);
    let l = layout(&b, false);
    let r = rasterise(&b, &[]);
    assert_eq!((r.width, r.height), (l.width, l.height));
    assert!(l.left >= 40.0, "the padding fell off the raster");
    let at = |x: f32, y: f32| {
        let i = ((y as u32 * r.width + x as u32) * 4) as usize;
        r.rgba[i..i + 4].to_vec()
    };
    let baseline = l.lines[0].baseline;
    assert_eq!(at(l.left - 20.0, baseline - 10.0), [255, 0, 0, 255]);
    assert!(
        r.rgba.chunks_exact(4).any(|p| p == [255, 255, 255, 255]),
        "the plate covered the letters"
    );
}

#[test]
fn a_bottom_aligned_box_keeps_the_last_baseline_still() {
    let style = kerned();
    let paragraph = ParagraphStyle {
        box_height: 300.0,
        vertical: lumit_core::text::orientation::VerticalAlign::Bottom,
        ..ParagraphStyle::default()
    };
    let one = layout(&block("One", &style, &paragraph), false);
    let two = layout(&block("One\nTwo", &style, &paragraph), false);
    assert_eq!(one.height, two.height);
    assert_eq!(two.lines.len(), 2);
    let last = |l: &BlockLayout| l.lines.last().map(|line| line.baseline);
    assert_eq!(last(&one), last(&two));
    assert!(two.lines[0].baseline < one.lines[0].baseline);
}

/// Bahnschrift, the variable font every Windows has, or `None` where it
/// isn't installed and the test has nothing to measure.
fn bahnschrift() -> Option<TextStyle> {
    crate::fonts::is_variable("Bahnschrift").then(|| TextStyle {
        family: "Bahnschrift".into(),
        ..TextStyle::default()
    })
}

fn axis_everywhere(text: &str, tag: [u8; 4], value: f32) -> Vec<GlyphXform> {
    let mut x = vec![GlyphXform::default(); text.chars().count()];
    for g in &mut x {
        g.axes.mix(tag, value, 1.0);
    }
    x
}

fn ink_span(r: &RasterText) -> (u32, u32) {
    let (mut lo, mut hi) = (u32::MAX, 0);
    for y in 0..r.height {
        for x in 0..r.width {
            if r.rgba[((y * r.width + x) * 4 + 3) as usize] > 0 {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
    }
    (lo, hi)
}

#[test]
fn a_variable_font_lists_its_axes() {
    let Some(_) = bahnschrift() else { return };
    let axes = crate::fonts::axes("Bahnschrift", "Bold");
    let weight = axes
        .iter()
        .find(|a| a.tag == "wght")
        .expect("a weight axis");
    assert!(
        weight.min < weight.face && weight.face <= weight.max,
        "{weight:?}"
    );
    assert!(weight.face > 600.0, "Bold sits heavy: {weight:?}");
    assert!(
        crate::fonts::axes("", "").is_empty(),
        "the built-in font doesn't vary"
    );
}

#[test]
fn the_layers_axes_set_the_letters() {
    let Some(light) = bahnschrift() else { return };
    let paragraph = ParagraphStyle::default();
    let heavy = TextStyle {
        axes: vec![lumit_core::text::FontAxisValue {
            tag: "wght".into(),
            value: 700.0,
        }],
        ..light.clone()
    };
    let thin = rasterise(&block("Lumit", &light, &paragraph), &[]);
    let thick = rasterise(&block("Lumit", &heavy, &paragraph), &[]);
    assert!(
        ink(&thick) > ink(&thin) * 11 / 10,
        "{} vs {}",
        ink(&thick),
        ink(&thin)
    );
}

#[test]
fn an_animators_weight_sets_the_letters() {
    let Some(style) = bahnschrift() else { return };
    let paragraph = ParagraphStyle::default();
    let text = "Lumit";
    let light = rasterise(
        &block(text, &style, &paragraph),
        &axis_everywhere(text, *b"wght", 300.0),
    );
    let heavy = rasterise(
        &block(text, &style, &paragraph),
        &axis_everywhere(text, *b"wght", 700.0),
    );
    assert!(ink(&heavy) > ink(&light) * 11 / 10);
}

#[test]
fn the_spacing_decides_the_room_a_narrower_letter_leaves() {
    let Some(style) = bahnschrift() else { return };
    let paragraph = ParagraphStyle::default();
    let text = "WWWW";
    let wide = axis_everywhere(text, *b"wdth", 100.0);
    let narrow = axis_everywhere(text, *b"wdth", 75.0);
    let base = ink_span(&rasterise(&block(text, &style, &paragraph), &wide));
    let per = TextStyle {
        axis_spacing: lumit_core::text::AxisSpacing::PerCharacter,
        ..style.clone()
    };
    let closed = TextStyle {
        axis_spacing: lumit_core::text::AxisSpacing::Default,
        ..style.clone()
    };
    let kept = ink_span(&rasterise(&block(text, &per, &paragraph), &narrow));
    let shut = ink_span(&rasterise(&block(text, &closed, &paragraph), &narrow));
    let middle = |s: (u32, u32)| (s.0 + s.1) / 2;
    assert!(
        middle(kept).abs_diff(middle(base)) <= 3,
        "{kept:?} vs {base:?}"
    );
    assert!(shut.0.abs_diff(base.0) <= 3, "{shut:?} vs {base:?}");
    assert!(
        (kept.1 - kept.0) > (shut.1 - shut.0) + 20,
        "{kept:?} vs {shut:?}"
    );
}

fn ink_middle(r: &RasterText) -> [f64; 2] {
    let (mut sx, mut sy, mut n) = (0.0, 0.0, 0.0);
    for y in 0..r.height {
        for x in 0..r.width {
            let a = f64::from(r.rgba[((y * r.width + x) * 4 + 3) as usize]);
            sx += a * f64::from(x);
            sy += a * f64::from(y);
            n += a;
        }
    }
    [sx / n, sy / n]
}

#[test]
fn text_shown_larger_is_drawn_larger_in_the_same_place() {
    let paragraph = ParagraphStyle::default();
    for style in [TextStyle::default(), kerned()] {
        let b = block("Lumit", &style, &paragraph);
        let own = crate::layout(&b, false);
        let drawn = |k: u32| {
            let size = (own.width * k, own.height * k);
            let window = crate::window::Window {
                scale: f64::from(k),
                corner: (0.0, 0.0),
                size,
            };
            RasterText {
                width: size.0,
                height: size.1,
                rgba: crate::window::rasterise(&b, &[], None, [0; 4], &window, false),
            }
        };
        let (small, large) = (drawn(1), drawn(4));
        let ratio = ink(&large) as f64 / ink(&small) as f64;
        assert!((14.0..18.0).contains(&ratio), "{ratio}");
        let (a, b) = (ink_middle(&small), ink_middle(&large));
        assert!(
            (a[0] - b[0] / 4.0).abs() < 1.0 && (a[1] - b[1] / 4.0).abs() < 1.0,
            "{a:?} {b:?}"
        );
    }
}

/// A styled letter thrown past the block's room reaches past it on that side
/// only, and letters nobody moves reach nowhere.
#[test]
fn a_thrown_styled_letter_reaches_past_its_room() {
    let paragraph = ParagraphStyle::default();
    let style = kerned();
    let b = block("AB", &style, &paragraph);
    let still = vec![GlyphXform::default(); 2];
    assert_eq!(crate::animated::overhang(&b, &still), [0; 4]);
    let mut thrown = still;
    thrown[1].position = [400.0, 0.0];
    let reach = crate::animated::overhang(&b, &thrown);
    assert!(
        reach[2] > 300 && [reach[0], reach[1], reach[3]] == [0; 3],
        "{reach:?}"
    );
}

#[test]
fn a_still_letter_that_draws_past_its_room_is_not_cut_off() {
    let paragraph = ParagraphStyle::default();
    let style = TextStyle {
        tracking: -1000.0,
        ..kerned()
    };
    let b = block("WI", &style, &paragraph);
    let drawn = |grow| ink(&rasterise_zoomed(&b, &[], 1.0, None, grow));
    let reach = crate::animated::overhang(&b, &[]);
    assert!(drawn([0; 4]) < drawn([400; 4]), "it needs the room");
    assert_eq!(drawn(reach), drawn([400; 4]), "{reach:?}");
    let tabbed = layout(&block("a\tb", &style, &paragraph), false);
    assert_eq!(tabbed, layout(&block("a b", &style, &paragraph), false));
}

#[test]
fn spaced_and_blurred_letters_are_not_cut_off() {
    let drawn = |b: &TextBlock<'_>, xforms: &[GlyphXform], grow| match b.plain() {
        true => crate::animated::rasterise_line_grown(b.text, b.size, b.fill, xforms, grow),
        false => rasterise_zoomed(b, xforms, 1.0, None, grow),
    };
    let paragraph = ParagraphStyle::default();
    let (styled, plain) = (kerned(), TextStyle::default());
    for style in [&styled, &plain] {
        for blur in [0.0, 60.0] {
            let b = block("ABABAB", style, &paragraph);
            let x = GlyphXform {
                tracking: if blur > 0.0 { 0.0 } else { 900.0 },
                blur,
                ..GlyphXform::default()
            };
            let xforms = vec![x; 6];
            let reach = crate::animated::overhang(&b, &xforms);
            let wide = reach.map(|r| r + 400);
            let ink = |grow| {
                let r = drawn(&b, &xforms, grow);
                r.rgba
                    .iter()
                    .skip(3)
                    .step_by(4)
                    .map(|a| u64::from(*a))
                    .sum::<u64>()
            };
            let (near, far) = (ink(reach), ink(wide));
            assert!(
                far.abs_diff(near) < far / 10_000,
                "{blur} {reach:?} {}: {near} of {far}",
                b.plain()
            );
        }
    }
}

#[test]
fn right_to_left_words_wrap_and_keep_their_order_among_left_to_right_ones() {
    let style = kerned();
    let boxed = ParagraphStyle {
        box_width: 300.0,
        ..ParagraphStyle::default()
    };
    let text = "שלום עולם שלום עולם שלום עולם";
    let l = layout(&block(text, &style, &boxed), false);
    assert!(l.lines.len() > 1);
    for line in &l.lines {
        let c = &line.carets;
        assert!(c[0] > c[c.len() - 1]);
        assert!(c.iter().all(|x| *x > l.left - 0.01 && *x < l.left + 300.01));
    }

    let mixed = layout(
        &block("abc שלום", &style, &ParagraphStyle::default()),
        false,
    );
    let c = &mixed.lines[0].carets;
    assert!(c[0] < c[1] && c[1] < c[2] && c[2] < c[3] && c[3] < c[4]);
    assert!(c[4] < c[7] && c[7] < c[6] && c[6] < c[5] && c[5] < c[8]);
}

fn ink_size(r: &RasterText) -> (u32, u32) {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for y in 0..r.height {
        for x in 0..r.width {
            if r.rgba[((y * r.width + x) * 4 + 3) as usize] > 0 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    (x1.saturating_sub(x0), y1.saturating_sub(y0))
}

#[test]
fn vertical_type_runs_down_in_columns_from_the_right() {
    let style = kerned();
    let flat = ParagraphStyle::default();
    let vertical = ParagraphStyle {
        orientation: lumit_core::text::orientation::TextOrientation::Vertical,
        ..ParagraphStyle::default()
    };
    let size = |text: &str, paragraph: &ParagraphStyle| {
        ink_size(&rasterise(&block(text, &style, paragraph), &[]))
    };
    let near = |a: (u32, u32), b: (u32, u32)| a.0.abs_diff(b.0) <= 1 && a.1.abs_diff(b.1) <= 1;
    let (w, h) = size("\u{2014}", &flat);
    let turned = size("\u{2014}", &vertical);
    assert!(near(turned, (h, w)), "{turned:?} {w} {h}");
    let (w, h) = size("\u{56FD}", &flat);
    assert!(w.abs_diff(h) > 4, "{w} {h}");
    let upright = size("\u{56FD}", &vertical);
    assert!(near(upright, (w, h)), "{upright:?} {w} {h}");

    for text in ["ab\ncd", "Lumit \u{56FD}", ""] {
        let b = block(text, &style, &vertical);
        let (l, r) = (layout(&b, false), rasterise(&b, &[]));
        assert_eq!((l.width, l.height), (r.width, r.height), "{text:?}");
        let (la, a) = (layout(&b, true), rasterise(&b, &[GlyphXform::default()]));
        assert_eq!((la.width, la.height), (a.width, a.height), "{text:?}");
        assert!(l.lines.iter().all(|line| line.baseline > 0.0), "{text:?}");
    }
    let l = layout(&block("ab\ncd", &style, &vertical), false);
    assert!(l.lines[0].baseline > l.lines[1].baseline);
    assert!(l.lines[0].carets.windows(2).all(|c| c[0] < c[1]));
}

#[test]
fn emoji_ink_and_clusters() {
    let paragraph = ParagraphStyle::default();
    let mut colours = Vec::new();
    let mut families = vec!["", "Fluent Emoji Flat", "Noto Emoji"];
    if crate::fonts::families()
        .iter()
        .any(|f| f == "Apple Color Emoji")
    {
        families.push("Apple Color Emoji");
    }
    for family in families {
        let style = TextStyle {
            emoji_family: family.into(),
            ..TextStyle::default()
        };
        let raster = crate::rasterise(&block("✨", &style, &paragraph), &[]);
        assert!(ink(&raster) > 5000, "{family} empty");
        let colour = raster
            .rgba
            .chunks_exact(4)
            .any(|p| p[3] > 128 && p[0] != p[2]);
        assert_eq!(colour, family != "Noto Emoji", "{family} palette");
        let window = crate::window::Window {
            scale: 1.,
            corner: (0., 0.),
            size: (512, 256),
        };
        for deep in [false, true] {
            let px = crate::window::rasterise(
                &block("A\u{2728}B", &style, &paragraph),
                &[],
                None,
                [0; 4],
                &window,
                deep,
            );
            if family != "Noto Emoji" {
                assert!(
                    px.chunks_exact(if deep { 8 } else { 4 }).any(|p| if deep {
                        p[7] > 128 && p[1] != p[5]
                    } else {
                        p[3] > 128 && p[0] != p[2]
                    }),
                    "{family} missing from window"
                );
            }
        }
        colours.push(raster.rgba);
        let b = block("a👩‍💻b", &style, &paragraph);
        let laid = lay(&b, &face_of(&b));
        assert_eq!(
            laid.glyphs.iter().map(|g| g.ch).collect::<Vec<_>>(),
            [0, 1, 4],
            "{family}"
        );
        assert!(laid.glyphs[1].emoji.is_some());
    }
    assert_ne!(colours[0], colours[1]);
    if let Some(apple) = colours.get(3) {
        assert_ne!(&colours[0], apple);
    }
}

#[test]
fn text_set_in_an_emoji_font_keeps_that_font() {
    let paragraph = ParagraphStyle::default();
    let face = crate::fonts::emoji("Noto Emoji");
    let picked = |family: &str| TextStyle {
        family: "Noto Emoji".into(),
        emoji_family: family.into(),
        ..TextStyle::default()
    };
    for (style, own) in [(picked(""), true), (picked("Noto Color Emoji"), false)] {
        let laid = lay(&block("✨", &style, &paragraph), &face);
        assert_eq!(laid.glyphs[0].emoji.is_none(), own);
    }
    let style = TextStyle::default();
    let laid = lay(&block("✨", &style, &paragraph), &crate::fonts::builtin());
    assert!(laid.glyphs[0].emoji.is_some());
}

#[test]
fn an_emoji_is_decoded_once() {
    let face = crate::fonts::emoji("");
    let first = super::emoji::art(&face, 5).expect("a glyph");
    let again = super::emoji::art(&face, 5).expect("a glyph");
    assert!(std::sync::Arc::ptr_eq(&first, &again));
}

#[test]
fn a_small_emoji_keeps_every_part_of_its_picture() {
    let (style, paragraph) = (TextStyle::default(), ParagraphStyle::default());
    let mean = |scale: f64| {
        let window = crate::window::Window {
            scale,
            corner: (0.0, 0.0),
            size: ((256.0 * scale) as u32, (256.0 * scale) as u32),
        };
        let one = block("\u{1F3C1}", &style, &paragraph);
        let px = crate::window::rasterise(&one, &[], None, [0; 4], &window, false);
        let part = |y: usize, x: usize| {
            let side = window.size.0 as usize / 16;
            let at = |i: usize| f64::from(px[i * 4 + 1]) * f64::from(px[i * 4 + 3]) / 65025.0;
            let rows = (y * side..(y + 1) * side)
                .flat_map(|r| (x * side..(x + 1) * side).map(move |c| r * side * 16 + c));
            rows.map(at).sum::<f64>() / (side * side) as f64
        };
        (0..256).map(|i| part(i / 16, i % 16)).collect::<Vec<_>>()
    };
    let (full, small) = (mean(1.0), mean(0.0625));
    let worst = (full.iter().zip(&small)).fold(0.0, |w: f64, (a, b)| w.max((a - b).abs()));
    assert!(worst < 0.08, "{worst}");
}

#[test]
fn a_letter_on_a_rising_path_leans_with_it() {
    let (style, paragraph) = (kerned(), ParagraphStyle::default());
    let path = MaskPolyline {
        points: vec![[20.0, 180.0], [180.0, 20.0]],
        arc: vec![0.0, 160.0 * std::f32::consts::SQRT_2],
        ..MaskPolyline::default()
    };
    let window = crate::window::Window {
        scale: 1.0,
        corner: (0.0, 0.0),
        size: (200, 200),
    };
    let one = block("l", &style, &paragraph);
    let along = Some((&path, 90.0));
    let rgba = crate::window::rasterise(&one, &[], along, [0; 4], &window, false);
    let inked = |(i, p): (usize, &[u8])| (p[3] > 128).then_some(((i % 200) as i32, i / 200));
    let ink: Vec<(i32, usize)> = rgba.chunks_exact(4).enumerate().filter_map(inked).collect();
    let (top, foot) = (ink.first().expect("ink"), ink.last().expect("ink"));
    assert!(foot.0 - top.0 > 20, "top {top:?}, foot {foot:?}");
}

#[test]
fn letters_on_a_path_near_a_corner_are_drawn_past_it() {
    let style = TextStyle {
        stroke_on: true,
        stroke_width: 4.0,
        ..kerned()
    };
    let paragraph = ParagraphStyle::default();
    let along = |by: f32| MaskPolyline {
        points: vec![[-30.0 + by, 10.0 + by], [370.0 + by, 10.0 + by]],
        arc: vec![0.0, 400.0],
        ..MaskPolyline::default()
    };
    for words in ["Lumit", "\u{1F600}mit"] {
        let b = block(words, &style, &paragraph);
        let draw = |path: &MaskPolyline, grow: [u32; 4]| {
            let window = crate::window::Window {
                scale: 1.0,
                corner: (0.0, 0.0),
                size: (600, 260),
            };
            crate::window::rasterise(&b, &[], Some((path, 0.0)), grow, &window, false)
        };
        let [left, top, right, bottom] = crate::animated::along(&b, &[], &along(0.0), 0.0);
        assert!(left > 20 && top > 40, "{left} {top}");
        assert_eq!([right, bottom], [0, 0]);
        let roomy = crate::animated::along(&b, &[], &along(100.0), 0.0);
        assert_eq!(roomy, [0; 4], "nothing leaves this box");
        let whole = draw(&along(100.0), [0; 4]);
        let grown = draw(&along(0.0), [100, 100, 0, 0]);
        assert!(whole.iter().any(|&v| v == 255));
        assert!(whole.iter().zip(&grown).all(|(a, b)| a.abs_diff(*b) <= 1));
    }
}

#[test]
fn an_accent_stays_over_its_letter_along_a_path() {
    let (style, paragraph) = (kerned(), ParagraphStyle::default());
    let path = MaskPolyline {
        points: vec![[20.0, 150.0], [180.0, 150.0]],
        arc: vec![0.0, 160.0],
        ..MaskPolyline::default()
    };
    let window = crate::window::Window {
        scale: 1.0,
        corner: (0.0, 0.0),
        size: (200, 200),
    };
    let accented = block("x\u{301}", &style, &paragraph);
    let along = Some((&path, 40.0));
    let rgba = crate::window::rasterise(&accented, &[], along, [0; 4], &window, false);
    let inked = |(i, p): (usize, &[u8])| (p[3] > 128).then_some((i % 200, i / 200));
    let ink: Vec<(usize, usize)> = rgba.chunks_exact(4).enumerate().filter_map(inked).collect();
    let (top, foot) = (ink.first().expect("ink").1, ink.last().expect("ink").1);
    let middle = |rows: std::ops::Range<usize>| {
        let on: Vec<usize> = ink
            .iter()
            .filter(|p| rows.contains(&p.1))
            .map(|p| p.0)
            .collect();
        on.iter().sum::<usize>() / on.len().max(1)
    };
    let sixth = (foot - top) / 6;
    let apart = middle(top..top + sixth).abs_diff(middle(foot - sixth..foot));
    assert!(apart < 12, "{apart} px apart");
}

#[test]
fn letters_spread_from_the_side_they_line_up_on_and_their_box_goes_with_them() {
    use lumit_core::text::TextAlign;
    let style = TextStyle {
        plate_on: true,
        plate: LinearColour([1.0, 0.0, 0.0, 1.0]),
        ..kerned()
    };
    let bounds = |align, tracking, red: bool| {
        let paragraph = ParagraphStyle {
            align,
            ..ParagraphStyle::default()
        };
        let b = block("SPREAD", &style, &paragraph);
        let x = GlyphXform {
            tracking,
            ..GlyphXform::default()
        };
        let grow = [600; 4];
        let r = rasterise_zoomed(&b, &[x; 6], 1.0, None, grow);
        let lit = |p: &[u8]| p[3] > 128 && ((p[1] < 128) == red);
        let columns = (0..r.width).filter(|x| {
            (0..r.height).any(|y| lit(&r.rgba[((y * r.width + x) * 4) as usize..][..4]))
        });
        let columns: Vec<u32> = columns.collect();
        [columns[0], columns[columns.len() - 1]].map(|x| x as f32)
    };
    for (align, left, right) in [
        (TextAlign::Left, 0.0, 1.0),
        (TextAlign::Centre, -0.5, 0.5),
        (TextAlign::Right, -1.0, 0.0),
    ] {
        let added = 5.0 * 72.0 * 0.4;
        for red in [false, true] {
            let (still, spread) = (bounds(align, 0.0, red), bounds(align, 400.0, red));
            let moved = [spread[0] - still[0], spread[1] - still[1]];
            let wanted = [added * left, added * right];
            assert!(
                (0..2).all(|i| (moved[i] - wanted[i]).abs() < 2.0),
                "{align:?}, box {red}: moved {moved:?}, wanted {wanted:?}"
            );
        }
    }
}

#[test]
fn a_see_through_bold_letter_is_one_shade_all_through() {
    let paragraph = ParagraphStyle::default();
    let style = TextStyle {
        faux_bold: true,
        ..kerned()
    };
    let b = block("I", &style, &paragraph);
    let half = GlyphXform {
        opacity: 0.5,
        ..GlyphXform::default()
    };
    let drawn = rasterise(&b, &[half]);
    let window = crate::window::Window {
        scale: 1.0,
        corner: (0.0, 0.0),
        size: (drawn.width, drawn.height),
    };
    let windowed = crate::window::rasterise(&b, &[half], None, [0; 4], &window, false);
    for rgba in [&drawn.rgba, &windowed] {
        let most = rgba.chunks_exact(4).map(|p| p[3]).max().unwrap();
        assert!((126..=130).contains(&most), "{most}");
    }
}

#[test]
fn a_faux_bold_letters_outline_is_as_thick_as_the_letter() {
    let paragraph = ParagraphStyle::default();
    let bold = TextStyle {
        faux_bold: true,
        ..kerned()
    };
    let widths = |style: &TextStyle| -> Vec<f64> {
        let items = crate::shape_items(&block("I", style, &paragraph), None, 0.0);
        lumit_core::shape::modifier::items(&items)
            .iter()
            .filter(|i| i.stroke.is_some())
            .map(|i| i.stroke_width.value_at(0.0))
            .collect()
    };
    let near = |a: Vec<f64>, b: &[f64]| {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)
    };
    assert!(widths(&kerned()).is_empty());
    assert!(near(widths(&bold), &[72.0 * 0.04]));
    let outlined = TextStyle {
        stroke_on: true,
        stroke_over: true,
        stroke_width: 9.0,
        ..bold
    };
    assert!(near(widths(&outlined), &[72.0 * 0.04, 9.0]));
}

#[test]
fn a_stroke_in_the_letters_own_colour_leaves_no_gap() {
    let paragraph = ParagraphStyle::default();
    let nearly_white = LinearColour([1.0, 1.0, 0.99, 1.0]);
    for scale in [0.5, 1.0, 3.0] {
        let window = crate::window::Window {
            scale,
            corner: (-8.0, -8.0),
            size: ((460.0 * scale) as u32, (130.0 * scale) as u32),
        };
        for (stroke_over, strokes_together) in
            [(true, false), (true, true), (false, false), (false, true)]
        {
            for stroke_width in [0.6, 2.0, 6.0] {
                let drawn = |stroke: LinearColour| {
                    let style = TextStyle {
                        stroke_on: true,
                        stroke_width,
                        stroke,
                        stroke_over,
                        strokes_together,
                        ..kerned()
                    };
                    let b = block("Guide.wav", &style, &paragraph);
                    crate::window::rasterise(&b, &[], None, [0; 4], &window, false)
                };
                let (same, apart) = (drawn(WHITE), drawn(nearly_white));
                let solid = apart.chunks_exact(4).filter(|p| p[3] == 255).count();
                assert!(solid > 100, "{solid}");
                let worst = same
                    .chunks_exact(4)
                    .zip(apart.chunks_exact(4))
                    .map(|(a, b)| a[3].abs_diff(b[3]))
                    .max()
                    .unwrap();
                assert!(
                    worst <= 1,
                    "{worst} at {scale}, {stroke_width}, {stroke_over}, {strokes_together}"
                );
            }
        }
    }
}

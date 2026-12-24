use super::*;

fn raster(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
    crate::pixels::px_tile(&px, w, h)
}

fn alpha_at(rgba: &[u8], w: u32, x: u32, y: u32) -> u8 {
    rgba[((y * w + x) as usize) * 4 + 3]
}

fn rgb_at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) as usize) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

/// A stroke drawn on a raster ten times its layer's size (a shape layer
/// scaled up) keeps an even edge: dabs spaced by the raster's radius stood
/// apart in layer units and scalloped it.
#[test]
fn a_stroke_drawn_large_keeps_an_even_edge() {
    let (w, h) = (800u32, 200u32);
    let mut rgba = raster(w, h, [0, 0, 0, 0]);
    let mut stroke = PaintStroke::new("Line", vec![(5.0, 10.0), (75.0, 10.0)]);
    stroke.width = 2.0;
    apply_strokes(&mut rgba, w, h, 80.0, 20.0, &[stroke], 0.0);
    for x in 80..720 {
        assert!(
            alpha_at(&rgba, w, x, 92) > 200,
            "the edge dipped at x={x} ({})",
            alpha_at(&rgba, w, x, 92)
        );
    }
}

#[test]
fn a_stroke_joins_its_points_up() {
    let mut rgba = raster(80, 20, [0, 0, 0, 0]);
    let mut stroke = PaintStroke::new("Line", vec![(5.0, 10.0), (75.0, 10.0)]);
    stroke.width = 6.0;
    apply_strokes(&mut rgba, 80, 20, 80.0, 20.0, &[stroke], 0.0);

    for x in 6..75 {
        assert!(
            alpha_at(&rgba, 80, x, 10) > 200,
            "the line broke at x={x} ({})",
            alpha_at(&rgba, 80, x, 10)
        );
    }
    assert_eq!(alpha_at(&rgba, 80, 40, 0), 0, "and it did not spread");
}

#[test]
fn a_soft_brush_fades_and_a_hard_one_does_not() {
    let dab = |hardness: f64| {
        let mut rgba = raster(40, 40, [0, 0, 0, 0]);
        let mut stroke = PaintStroke::new("Dab", vec![(20.0, 20.0)]);
        stroke.width = 20.0;
        stroke.hardness = hardness;
        apply_strokes(&mut rgba, 40, 40, 40.0, 40.0, &[stroke], 0.0);
        alpha_at(&rgba, 40, 25, 20)
    };
    assert_eq!(dab(1.0), 255, "a hard brush is solid to its edge");
    assert!(
        dab(0.0) < 200,
        "a soft one has faded by halfway: {}",
        dab(0.0)
    );
    assert!(dab(0.0) > 0, "but has not vanished");
}

#[test]
fn a_square_brush_marks_its_corners_and_a_round_one_does_not() {
    let dab = |shape: BrushShape| {
        let mut rgba = raster(40, 40, [0, 0, 0, 0]);
        let mut stroke = PaintStroke::new("Dab", vec![(20.0, 20.0)]);
        stroke.width = 20.0;
        stroke.hardness = 1.0;
        stroke.shape = shape;
        apply_strokes(&mut rgba, 40, 40, 40.0, 40.0, &[stroke], 0.0);
        rgba
    };
    let round = dab(BrushShape::Round);
    let square = dab(BrushShape::Square);
    // Just inside the corner of the 20×20 box, which is 14 px from the
    // centre in a straight line — outside a radius-10 circle, inside a
    // half-width-10 square.
    assert_eq!(
        alpha_at(&round, 40, 28, 28),
        0,
        "a round brush leaves its corners alone"
    );
    assert_eq!(
        alpha_at(&square, 40, 28, 28),
        255,
        "a square one fills them"
    );
    assert_eq!(alpha_at(&round, 40, 25, 20), alpha_at(&square, 40, 25, 20));
    assert_eq!(
        alpha_at(&square, 40, 20, 32),
        0,
        "the square stops at its own edge rather than growing"
    );
}

#[test]
fn start_and_end_trim_the_stroke_by_its_length() {
    let line = |start: f64, end: f64| {
        let mut rgba = raster(80, 20, [0, 0, 0, 0]);
        let mut stroke = PaintStroke::new("Line", vec![(5.0, 10.0), (75.0, 10.0)]);
        stroke.width = 6.0;
        stroke.start = Property::fixed(start);
        stroke.end = Property::fixed(end);
        apply_strokes(&mut rgba, 80, 20, 80.0, 20.0, &[stroke], 0.0);
        rgba
    };
    // Half drawn: the left half is marked and the right half is not. The
    // cut is at 5 + 35 = 40, and the brush is 6 wide, so 36 is inside and
    // 46 is clear of it.
    let half = line(0.0, 50.0);
    assert!(alpha_at(&half, 80, 36, 10) > 200, "the drawn half");
    assert_eq!(alpha_at(&half, 80, 46, 10), 0, "and nothing past the cut");

    let tail = line(50.0, 100.0);
    assert_eq!(alpha_at(&tail, 80, 34, 10), 0, "nothing before the cut");
    assert!(alpha_at(&tail, 80, 44, 10) > 200, "and the tail is drawn");

    let none = line(0.0, 0.0);
    assert!(none.iter().all(|&b| b == 0), "End at 0 draws nothing");
    let crossed = line(80.0, 20.0);
    assert!(crossed.iter().all(|&b| b == 0));

    let all = line(0.0, 100.0);
    let mut plain = raster(80, 20, [0, 0, 0, 0]);
    let mut stroke = PaintStroke::new("Line", vec![(5.0, 10.0), (75.0, 10.0)]);
    stroke.width = 6.0;
    apply_strokes(&mut plain, 80, 20, 80.0, 20.0, &[stroke], 0.0);
    assert_eq!(all, plain);
}

/// An untrimmed stroke says nothing about Start or End in the file, so
/// every project ever saved writes the bytes it wrote before.
#[test]
fn an_untrimmed_stroke_is_absent_from_the_file() {
    let stroke = PaintStroke::new("Line", vec![(1.0, 2.0), (3.0, 4.0)]);
    let json = serde_json::to_string(&stroke).expect("serialise");
    assert!(!json.contains("start"), "nothing about start: {json}");
    assert!(!json.contains("\"end\""), "nor end: {json}");

    let mut written = stroke.clone();
    written.end = Property::fixed(40.0);
    let json = serde_json::to_string(&written).expect("serialise");
    let back: PaintStroke = serde_json::from_str(&json).expect("read back");
    assert_eq!(back.end.value_at(0.0), 40.0);
    assert_eq!(back.start.value_at(0.0), 0.0, "the default comes back");
}

#[test]
fn a_strokes_blend_combines_it_with_what_is_under_it() {
    let dab = |blend: BlendMode, colour: LinearColour| {
        // A mid-grey layer to mark. Opaque, so the source-over that lays
        // the blended colour down is the blended colour.
        let mut rgba = raster(20, 20, [128, 128, 128, 255]);
        let mut stroke = PaintStroke::new("Dab", vec![(10.0, 10.0)]);
        stroke.width = 8.0;
        stroke.hardness = 1.0;
        stroke.colour = colour;
        stroke.blend = blend;
        apply_strokes(&mut rgba, 20, 20, 20.0, 20.0, &[stroke], 0.0);
        rgb_at(&rgba, 20, 10, 10)
    };
    let white = LinearColour([1.0, 1.0, 1.0, 1.0]);
    let black = LinearColour([0.0, 0.0, 0.0, 1.0]);

    assert_eq!(dab(BlendMode::Normal, white), [255, 255, 255], "over");
    assert_eq!(
        dab(BlendMode::Multiply, white),
        [128, 128, 128],
        "white multiplied into grey leaves the grey"
    );
    assert_eq!(
        dab(BlendMode::Multiply, black),
        [0, 0, 0],
        "and black takes it to black"
    );
    assert_eq!(
        dab(BlendMode::Lighten, black),
        [128, 128, 128],
        "the lighter of black and grey is the grey"
    );
    assert_eq!(
        dab(BlendMode::Darken, white),
        [128, 128, 128],
        "and the darker of white and grey is the grey"
    );
    let grey = LinearColour([
        crate::pixels::srgb_decode(128),
        crate::pixels::srgb_decode(128),
        crate::pixels::srgb_decode(128),
        1.0,
    ]);
    let diff = dab(BlendMode::Difference, grey);
    assert!(
        diff.iter().all(|&c| c <= 1),
        "a colour differenced with itself is black, got {diff:?}"
    );
}

#[test]
fn a_blended_stroke_keeps_its_colour_on_a_clear_layer() {
    for blend in [BlendMode::Multiply, BlendMode::Darken, BlendMode::Overlay] {
        let mut bytes = raster(20, 20, [0, 0, 0, 0]);
        let mut wide = vec![0u8; 20 * 20 * 16];
        let mut stroke = PaintStroke::new("Dab", vec![(10.0, 10.0)]);
        stroke.width = 8.0;
        stroke.hardness = 1.0;
        stroke.colour = LinearColour([1.0, 1.0, 1.0, 1.0]);
        stroke.blend = blend;
        let strokes = [stroke];
        apply_strokes(&mut bytes, 20, 20, 20.0, 20.0, &strokes, 0.0);
        apply_strokes_f32(&mut wide, 20, 20, 20.0, 20.0, &strokes, 0.0);
        assert_eq!(rgb_at(&bytes, 20, 10, 10), [255; 3], "{blend:?}");
        assert_eq!(crate::pixels::f32_px(&wide, 210), [1.0; 4], "{blend:?}");
    }
}

#[test]
fn a_stroke_follows_the_resolution_it_is_drawn_at() {
    let mut half = raster(20, 20, [0, 0, 0, 0]);
    let mut stroke = PaintStroke::new("Dab", vec![(20.0, 20.0)]);
    stroke.width = 20.0;
    apply_strokes(&mut half, 20, 20, 40.0, 40.0, &[stroke.clone()], 0.0);
    assert_eq!(
        alpha_at(&half, 20, 10, 10),
        255,
        "the dab is at the middle of the half-size raster"
    );
    assert_eq!(
        alpha_at(&half, 20, 10, 18),
        0,
        "and it is half the size, not the same number of pixels"
    );
}

#[test]
fn erasing_takes_alpha_away_and_leaves_the_colour() {
    let mut rgba = raster(20, 20, [200, 100, 50, 255]);
    let mut stroke = PaintStroke::new("Rub", vec![(10.0, 10.0)]);
    stroke.width = 8.0;
    stroke.mode = PaintMode::Erase;
    apply_strokes(&mut rgba, 20, 20, 20.0, 20.0, &[stroke], 0.0);

    assert_eq!(alpha_at(&rgba, 20, 10, 10), 0, "rubbed through");
    assert_eq!(
        rgb_at(&rgba, 20, 10, 10),
        [200, 100, 50],
        "colour untouched"
    );
    assert_eq!(alpha_at(&rgba, 20, 0, 0), 255, "and only where it brushed");
}

#[test]
fn cloning_copies_from_the_offset_it_was_given() {
    let mut rgba = raster(20, 20, [0, 0, 0, 0]);
    for y in 0..20u32 {
        for x in 0..10u32 {
            let i = ((y * 20 + x) as usize) * 4;
            rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
        }
    }
    let mut stroke = PaintStroke::new("Stamp", vec![(15.0, 10.0)]);
    stroke.width = 6.0;
    stroke.mode = PaintMode::Clone;
    stroke.clone_offset = (-10.0, 0.0);
    apply_strokes(&mut rgba, 20, 20, 20.0, 20.0, &[stroke], 0.0);

    assert_eq!(
        rgb_at(&rgba, 20, 15, 10),
        [255, 0, 0],
        "red was copied over"
    );
    assert_eq!(alpha_at(&rgba, 20, 15, 10), 255);
    assert_eq!(alpha_at(&rgba, 20, 19, 19), 0, "and only under the brush");
}

#[test]
fn a_short_raster_paints_nothing_rather_than_panicking() {
    let mut short = vec![0u8; 10];
    let mut stroke = PaintStroke::new("Dab", vec![(4.0, 4.0)]);
    stroke.width = 4.0;
    apply_strokes(&mut short, 8, 8, 8.0, 8.0, &[stroke], 0.0);
    assert!(short.iter().all(|&b| b == 0));
}

/// The coverage buffer is reused across the strokes of a pass, so one
/// stroke's marks must never leak into the next stroke's composite. The
/// second stroke's bounds rectangle here contains a pixel the first
/// stroke painted red — stale coverage there would turn it blue.
#[test]
fn a_reused_coverage_buffer_carries_nothing_between_strokes() {
    let mut rgba = raster(40, 40, [0, 0, 0, 0]);
    let mut red = PaintStroke::new("Red", vec![(10.0, 10.0)]);
    red.width = 4.0;
    red.colour = crate::model::LinearColour([1.0, 0.0, 0.0, 1.0]);
    // A wide dab lower down: its rectangle reaches (10, 10), but its round
    // brush does not.
    let mut blue = PaintStroke::new("Blue", vec![(24.0, 24.0)]);
    blue.width = 24.0;
    blue.colour = crate::model::LinearColour([0.0, 0.0, 1.0, 1.0]);
    apply_strokes(&mut rgba, 40, 40, 40.0, 40.0, &[red, blue], 0.0);

    assert_eq!(rgb_at(&rgba, 40, 10, 10), [255, 0, 0], "red stays red");
    assert_eq!(rgb_at(&rgba, 40, 24, 24), [0, 0, 255], "blue landed");
}

#[test]
fn painting_is_deterministic() {
    let strokes = vec![
        PaintStroke::new("A", vec![(2.0, 2.0), (18.0, 9.0)]),
        PaintStroke::new("B", vec![(4.0, 14.0)]),
    ];
    let mut once = raster(20, 20, [0, 0, 0, 0]);
    let mut twice = raster(20, 20, [0, 0, 0, 0]);
    apply_strokes(&mut once, 20, 20, 20.0, 20.0, &strokes, 0.0);
    apply_strokes(&mut twice, 20, 20, 20.0, 20.0, &strokes, 0.0);
    assert_eq!(once, twice);
}

fn marked_width(rgba: &[u8], w: u32, y: u32) -> u32 {
    (0..w).filter(|&x| alpha_at(rgba, w, x, y) > 0).count() as u32
}

/// Width scales by pressure, dab by dab. A golden-ish row rather than an
/// exact byte: what is being pinned is that half the pressure is half the
/// brush, not the anti-aliasing at its edge.
#[test]
fn pressure_scales_the_width_of_the_mark() {
    let dab = |pressure: Option<f64>| {
        let mut rgba = raster(60, 60, [0, 0, 0, 0]);
        let mut stroke = PaintStroke::new("Dab", vec![(30.0, 30.0)]);
        stroke.width = 40.0;
        stroke.hardness = 1.0;
        if let Some(p) = pressure {
            stroke.pressures = vec![p];
        }
        apply_strokes(&mut rgba, 60, 60, 60.0, 60.0, &[stroke], 0.0);
        marked_width(&rgba, 60, 30)
    };

    let full = dab(None);
    assert!((39..=42).contains(&full), "a 40px brush marks 40px: {full}");
    assert_eq!(dab(Some(1.0)), full, "a full press is the plain brush");
    let half = dab(Some(0.5));
    assert!(
        (19..=22).contains(&half),
        "half the press, half of it: {half}"
    );
    let light = dab(Some(0.25));
    assert!((9..=12).contains(&light), "and a quarter: {light}");
    assert_eq!(dab(Some(0.0)), 0, "nothing pressed is nothing drawn");
}

#[test]
fn a_short_or_absurd_pressure_list_is_read_calmly() {
    let mut stroke = PaintStroke::new("Line", vec![(5.0, 15.0), (55.0, 15.0)]);
    stroke.width = 10.0;
    stroke.pressures = vec![f64::NAN, 9.0, -4.0, 0.5];
    let mut rgba = raster(60, 30, [0, 0, 0, 0]);
    apply_strokes(&mut rgba, 60, 30, 60.0, 30.0, &[stroke], 0.0);
    assert!(alpha_at(&rgba, 60, 55, 15) > 0, "the far end is drawn");
}

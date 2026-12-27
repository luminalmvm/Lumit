use super::geometry::{self, flatten_path};
use super::modifier::{self, ModifierKind, Offset, Repeater, ShapeEntry, ShapeModifier, Trim};
use super::raster::{dashed, Art};
use super::*;
use crate::mask::{Mask, Vertex};

pub(super) fn square(x: f64, y: f64, side: f64) -> BezierPath {
    Mask::rectangle(x, y, side, side).path
}

pub(super) fn item(path: BezierPath) -> ShapeItem {
    ShapeItem::filled("Rectangle", path, LinearColour([1.0, 0.0, 0.0, 1.0]))
}

pub(super) fn entries(items: Vec<ShapeItem>) -> Vec<ShapeEntry> {
    items.into_iter().map(ShapeEntry::Item).collect()
}

pub(super) fn modifier(kind: ModifierKind) -> ShapeEntry {
    ShapeEntry::Modifier(ShapeModifier {
        id: Uuid::now_v7(),
        name: kind.label().into(),
        kind,
        hidden: false,
        own: false,
    })
}

pub(super) fn with(it: ShapeItem, kinds: Vec<ModifierKind>) -> Vec<ShapeEntry> {
    let mut out = entries(vec![it]);
    out.extend(kinds.into_iter().map(modifier));
    out
}

pub(super) fn points_of(contents: &[ShapeEntry], t: f64) -> Option<Vec<(f64, f64)>> {
    let art = modifier::lowered(contents);
    let first = art.first()?;
    first.item.trimmed_within(&first.mods, t, f64::INFINITY)
}

fn repeater(copies: f64, x: f64) -> Repeater {
    Repeater {
        copies: Property::fixed(copies),
        offset: Property::zero(),
        anchor_x: Property::zero(),
        anchor_y: Property::zero(),
        position_x: Property::fixed(x),
        position_y: Property::zero(),
        rotation: Property::zero(),
        scale: crate::paint::full(),
        start_opacity: crate::paint::full(),
        end_opacity: crate::paint::full(),
        extra: serde_json::Map::new(),
    }
}

fn trim(start: f64, end: f64) -> ModifierKind {
    ModifierKind::Trim(Trim {
        start: Property::fixed(start),
        end: Property::fixed(end),
        offset: Property::zero(),
        extra: serde_json::Map::new(),
    })
}

fn offset(amount: f64) -> ModifierKind {
    ModifierKind::Offset(Offset {
        amount: Property::fixed(amount),
        extra: serde_json::Map::new(),
    })
}

pub(super) fn alpha_at(rgba: &[u8], w: u32, x: u32, y: u32) -> u8 {
    rgba[((y * w + x) as usize) * 4 + 3]
}

fn rgb_at(rgba: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) as usize) * 4;
    [rgba[i], rgba[i + 1], rgba[i + 2]]
}

#[test]
fn a_layers_size_is_the_box_its_art_fills() {
    let contents = entries(vec![item(square(10.0, 20.0, 30.0))]);
    assert_eq!(
        contents_bounds(&contents, 0.0),
        Some((10.0, 20.0, 40.0, 50.0))
    );

    let contents = entries(vec![
        item(square(10.0, 20.0, 30.0)),
        item(square(-5.0, 0.0, 8.0)),
    ]);
    assert_eq!(
        contents_bounds(&contents, 0.0),
        Some((-5.0, 0.0, 40.0, 50.0))
    );

    assert!(contents_bounds(&[], 0.0).is_none());
}

#[test]
fn a_filled_shape_draws_its_colour_inside_and_nothing_outside() {
    let contents = entries(vec![item(square(0.0, 0.0, 20.0))]);
    let rgba = rasterise_contents(&contents, 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);
    assert_eq!(alpha_at(&rgba, 20, 10, 10), 255, "inside the square");
    assert_eq!(rgb_at(&rgba, 20, 10, 10), [255, 0, 0]);

    let contents = entries(vec![item(square(5.0, 5.0, 5.0))]);
    let rgba = rasterise_contents(&contents, 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);
    assert_eq!(alpha_at(&rgba, 20, 7, 7), 255);
    assert_eq!(alpha_at(&rgba, 20, 18, 18), 0, "outside the art");
}

#[test]
fn a_fill_and_a_stroke_are_both_drawn_and_the_stroke_is_on_top() {
    let mut it = item(square(4.0, 4.0, 12.0));
    it.stroke = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
    it.stroke_width = Property::fixed(3.0);
    let rgba = rasterise_contents(&entries(vec![it]), 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);

    assert_eq!(rgb_at(&rgba, 20, 10, 10), [255, 0, 0], "the fill inside");
    assert_eq!(
        rgb_at(&rgba, 20, 4, 10),
        [0, 255, 0],
        "the stroke on the edge"
    );
}

#[test]
fn items_are_drawn_in_order() {
    let under = item(square(0.0, 0.0, 20.0));
    let mut over = item(square(0.0, 0.0, 20.0));
    over.fill = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    let rgba = rasterise_contents(
        &entries(vec![under, over]),
        20,
        20,
        0.0,
        0.0,
        20.0,
        20.0,
        0.0,
    );
    assert_eq!(
        rgb_at(&rgba, 20, 10, 10),
        [0, 0, 255],
        "the later item wins"
    );
}

#[test]
fn nothing_in_it_draws_nothing_and_never_panics() {
    assert!(rasterise_contents(&[], 4, 4, 0.0, 0.0, 4.0, 4.0, 0.0)
        .iter()
        .all(|&b| b == 0));
    assert!(rasterise_contents(&[], 0, 0, 0.0, 0.0, 1.0, 1.0, 0.0).is_empty());

    let empty = item(BezierPath {
        vertices: Vec::new(),
        closed: true,
    });
    assert!(empty.bounds(&[], 0.0).is_none());
    assert!(
        rasterise_contents(&entries(vec![empty]), 4, 4, 0.0, 0.0, 4.0, 4.0, 0.0)
            .iter()
            .all(|&b| b == 0)
    );
}

fn length(points: &[(f64, f64)]) -> f64 {
    points
        .windows(2)
        .map(|p| ((p[1].0 - p[0].0).powi(2) + (p[1].1 - p[0].1).powi(2)).sqrt())
        .sum()
}

fn ink(rgba: &[u8]) -> u32 {
    rgba.chunks_exact(4).map(|p| u32::from(p[3])).sum()
}

#[test]
fn a_trim_cuts_the_path_by_its_own_length() {
    let it = item(square(0.0, 0.0, 20.0));
    let whole = length(&flatten_path(&it.path));
    let start = it.path.vertices[0].pos;
    let half = points_of(&with(it, vec![trim(0.0, 50.0)]), 0.0).expect("a trimmed piece");
    assert!(
        (length(&half) - whole / 2.0).abs() < 1e-6,
        "half the perimeter, got {} of {whole}",
        length(&half)
    );
    assert_eq!(half.first().copied(), Some(start));
}

#[test]
fn a_keyed_trim_is_read_on_the_layers_clock() {
    let key = |secs: i64, value: f64| crate::anim::Keyframe {
        time: crate::time::Rational::new(secs, 1).expect("a whole second"),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    let mut end = Property::zero();
    end.animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 100.0)]);
    let contents = with(
        item(square(0.0, 0.0, 20.0)),
        vec![ModifierKind::Trim(Trim {
            start: Property::zero(),
            end,
            offset: Property::zero(),
            extra: serde_json::Map::new(),
        })],
    );
    let at = |t: f64| {
        ink(&rasterise_contents(
            &contents, 20, 20, 0.0, 0.0, 20.0, 20.0, t,
        ))
    };
    assert_eq!(at(0.0), 0, "nothing drawn yet");
    assert!(at(1.0) > at(0.5), "and it fills in as it plays");
}

#[test]
fn paint_from_an_older_file_loads_unchanged_and_a_keyed_fill_moves() {
    let mut it = item(square(0.0, 0.0, 20.0));
    it.stroke = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    it.stroke_width = Property::fixed(3.0);
    it.opacity = Property::fixed(50.0);
    let written = serde_json::to_value(&it).expect("writes");
    assert_eq!(written["fill"], serde_json::json!([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(written["stroke_width"], serde_json::json!(3.0));
    assert_eq!(written["opacity"], serde_json::json!(50.0));
    let read: ShapeItem = serde_json::from_value(written).expect("reads");
    assert_eq!(read, it);

    let key = |secs: i64, value: f64| crate::anim::Keyframe {
        time: crate::time::Rational::new(secs, 1).expect("a whole second"),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    let mut keyed = item(square(0.0, 0.0, 20.0));
    if let Some(fill) = keyed.fill.as_mut() {
        fill[0].animation = crate::anim::Animation::Keyframed(vec![key(0, 1.0), key(1, 0.0)]);
        fill[2].animation = crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 1.0)]);
    }
    let keyed: ShapeItem =
        serde_json::from_value(serde_json::to_value(&keyed).expect("writes")).expect("reads");
    let contents = entries(vec![keyed]);
    let at = |t: f64| {
        rgb_at(
            &rasterise_contents(&contents, 20, 20, 0.0, 0.0, 20.0, 20.0, t),
            20,
            10,
            10,
        )
    };
    assert_eq!(at(0.0), [255, 0, 0], "red to start");
    assert_eq!(at(1.0), [0, 0, 255], "and blue a second in");
}

#[test]
fn the_dashes_are_cut_by_length_and_the_offset_slides_them() {
    let line: Vec<(f64, f64)> = vec![(0.0, 0.0), (100.0, 0.0)];
    let cut = |offset: f64| -> Vec<Vec<(f64, f64)>> {
        dashed(&line, &[], &[10.0, 10.0], offset, true)
            .into_iter()
            .map(|d| d.0)
            .collect()
    };
    let pieces = cut(0.0);
    assert_eq!(pieces.len(), 5);
    assert_eq!(pieces[0], vec![(0.0, 0.0), (10.0, 0.0)]);
    assert_eq!(pieces[1], vec![(20.0, 0.0), (30.0, 0.0)]);

    let slid = cut(5.0);
    assert_eq!(slid[0], vec![(0.0, 0.0), (5.0, 0.0)]);
    assert_eq!(slid[1], vec![(15.0, 0.0), (25.0, 0.0)]);

    assert_eq!(cut(20.0), pieces);
    let dots = |capped| dashed(&line, &[], &[0.0, 20.0], 0.0, capped).len();
    assert_eq!((dots(true), dots(false)), (5, 0));
}

#[test]
fn a_pattern_too_fine_to_see_is_drawn_solid_rather_than_cut_to_pieces() {
    let line: Vec<(f64, f64)> = vec![(0.0, 0.0), (1_000_000.0, 0.0)];
    let pieces = dashed(&line, &[], &[1.0, 1.0], 0.0, true);
    assert_eq!(pieces.len(), 1, "one solid piece, not half a million");
    assert_eq!(pieces[0].0, line);
}

#[test]
fn a_tapered_stroke_narrows_to_a_point_and_its_dashes_follow() {
    let end = |x: f64| Vertex {
        pos: (x, 20.5),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    let mut it = item(BezierPath {
        vertices: vec![end(10.0), end(90.0)],
        closed: false,
    });
    it.fill = None;
    it.stroke = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
    it.stroke_width = Property::fixed(12.0);
    it.taper = Some(Taper {
        start: Property::fixed(100.0),
        end: Property::fixed(100.0),
        start_length: Property::fixed(50.0),
        end_length: Property::fixed(50.0),
        ease: Property::zero(),
        scope: 0,
    });
    let wide = |rgba: &[u8], x: u32| (0..40).filter(|&y| alpha_at(rgba, 100, x, y) > 128).count();
    let rgba = rasterise_contents(
        &entries(vec![it.clone()]),
        100,
        40,
        0.0,
        0.0,
        100.0,
        40.0,
        0.0,
    );
    assert!(wide(&rgba, 50) >= 11, "full width in the middle");
    assert!(
        wide(&rgba, 20) < wide(&rgba, 35) && wide(&rgba, 35) < wide(&rgba, 50),
        "narrower towards the start"
    );
    assert!(alpha_at(&rgba, 100, 11, 20) > 0, "a point at the very end");
    assert_eq!(wide(&rgba, 5), 0, "and nothing past it");

    it.dashes = vec![Property::fixed(10.0), Property::fixed(10.0)];
    let rgba = rasterise_contents(&entries(vec![it]), 100, 40, 0.0, 0.0, 100.0, 40.0, 0.0);
    assert_eq!(wide(&rgba, 25), 0, "a gap");
    assert!(
        wide(&rgba, 15) > 0 && wide(&rgba, 15) < wide(&rgba, 45),
        "a dash near the end is thinner than one near the middle"
    );
}

#[test]
fn a_linear_gradient_ramps_across_the_fill() {
    let mut it = item(square(0.0, 0.0, 20.0));
    it.fill = Some(colour::still(LinearColour([1.0, 0.0, 0.0, 1.0])));
    it.gradient = 1;
    it.gradient_colour = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    it.gradient_start_x = Property::fixed(0.0);
    it.gradient_end_x = Property::fixed(20.0);
    let rgba = rasterise_contents(&entries(vec![it]), 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);

    let left = rgb_at(&rgba, 20, 0, 10);
    let right = rgb_at(&rgba, 20, 19, 10);
    let middle = rgb_at(&rgba, 20, 10, 10);
    assert!(
        left[0] > 200 && left[2] < 60,
        "the fill at the start: {left:?}"
    );
    assert!(
        right[2] > 200 && right[0] < 60,
        "the gradient colour at the end: {right:?}"
    );
    assert!(
        middle[0] > 40 && middle[2] > 40,
        "and a mix of the two between: {middle:?}"
    );
    assert_eq!(
        rgb_at(&rgba, 20, 10, 2),
        middle,
        "no ramp along the other axis"
    );
}

#[test]
fn a_radial_gradient_ramps_out_from_its_start() {
    let mut it = item(square(0.0, 0.0, 20.0));
    it.fill = Some(colour::still(LinearColour([1.0, 0.0, 0.0, 1.0])));
    it.gradient = 2;
    it.gradient_colour = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    it.gradient_start_x = Property::fixed(10.0);
    it.gradient_start_y = Property::fixed(10.0);
    it.gradient_end_x = Property::fixed(20.0);
    it.gradient_end_y = Property::fixed(10.0);
    let rgba = rasterise_contents(&entries(vec![it]), 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);

    assert!(rgb_at(&rgba, 20, 10, 10)[0] > 200, "the fill in the middle");
    let out = [(0u32, 10u32), (19, 10), (10, 0), (10, 19)];
    for (x, y) in out {
        assert!(
            rgb_at(&rgba, 20, x, y)[2] > 150,
            "the far colour at the edge ({x}, {y})"
        );
    }
}

#[test]
fn a_gradient_end_fades_to_clear() {
    let mut it = item(square(0.0, 0.0, 20.0));
    it.fill = Some(colour::still(LinearColour([1.0, 0.0, 0.0, 1.0])));
    it.gradient = 1;
    it.gradient_colour = Some(colour::still(LinearColour([1.0, 0.0, 0.0, 1.0])));
    it.gradient_start_x = Property::fixed(0.0);
    it.gradient_end_x = Property::fixed(20.0);
    it.gradient_end_opacity = Property::fixed(0.0);
    let rgba = rasterise_contents(
        &entries(vec![it.clone()]),
        20,
        20,
        0.0,
        0.0,
        20.0,
        20.0,
        0.0,
    );

    assert!(alpha_at(&rgba, 20, 0, 10) > 240, "solid at the start");
    assert!(alpha_at(&rgba, 20, 19, 10) < 15, "clear at the end");
    let middle = alpha_at(&rgba, 20, 10, 10);
    assert!((100..160).contains(&middle), "half way between: {middle}");
    assert!(rgb_at(&rgba, 20, 10, 10)[0] > 200, "and still the colour");

    it.gradient_end_opacity = Property::fixed(100.0);
    it.gradient_start_opacity = Property::fixed(0.0);
    let rgba = rasterise_contents(&entries(vec![it]), 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);
    assert!(alpha_at(&rgba, 20, 0, 10) < 15, "clear at the start");
    assert!(alpha_at(&rgba, 20, 19, 10) > 240, "solid at the end");
}

#[test]
fn a_gradient_passes_through_the_stops_between_its_ends() {
    let mut it = item(square(0.0, 0.0, 20.0));
    it.fill = Some(colour::still(LinearColour([1.0, 0.0, 0.0, 1.0])));
    it.gradient = 1;
    it.gradient_colour = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    it.gradient_start_x = Property::fixed(0.0);
    it.gradient_end_x = Property::fixed(20.0);
    it.gradient_stops = vec![GradientStop {
        position: Property::fixed(50.0),
        colour: colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])),
        opacity: Property::fixed(0.0),
        midpoint: 50.0,
    }];
    let rgba = rasterise_contents(
        &entries(vec![it.clone()]),
        20,
        20,
        0.0,
        0.0,
        20.0,
        20.0,
        0.0,
    );
    assert!(rgb_at(&rgba, 20, 0, 10)[0] > 200, "the fill at the start");
    assert!(
        rgb_at(&rgba, 20, 19, 10)[2] > 200,
        "the far colour at the end"
    );
    assert!(alpha_at(&rgba, 20, 10, 10) < 40, "and clear at the stop");

    let mut moved = it.clone();
    moved.gradient_stops.clear();
    moved.gradient_start_position = Property::fixed(80.0);
    moved.gradient_end_position = Property::fixed(30.0);
    let rgba = rasterise_contents(&entries(vec![moved]), 20, 20, 0.0, 0.0, 20.0, 20.0, 0.0);
    let read = [0, 5, 10, 16, 19].map(|x| rgb_at(&rgba, 20, x, 10));
    assert_eq!(read[0], read[1], "flat before the first colour");
    assert_eq!(read[3], read[4], "flat after the last");
    assert!(read[0][2] > 250 && read[0][0] < 5 && read[4][0] > 250 && read[4][2] < 5);
    assert!(read[2][0] > 50 && read[2][2] > 50, "and mixed between");

    let key = |secs: i64, value: f64| crate::anim::Keyframe {
        time: crate::time::Rational::new(secs, 1).expect("a whole second"),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    it.gradient_stops[0].opacity.animation =
        crate::anim::Animation::Keyframed(vec![key(0, 0.0), key(1, 100.0)]);
    let rgba = rasterise_contents(&entries(vec![it]), 20, 20, 0.0, 0.0, 20.0, 20.0, 1.0);
    let middle = rgb_at(&rgba, 20, 10, 10);
    assert!(
        middle[1] > 200 && middle[0] < 120 && middle[2] < 120,
        "green in the middle: {middle:?}"
    );
}

#[test]
fn an_offset_path_grows_the_shape_and_a_negative_one_shrinks_it() {
    let grown = rasterise_contents(
        &with(item(square(5.0, 5.0, 10.0)), vec![offset(3.0)]),
        20,
        20,
        0.0,
        0.0,
        20.0,
        20.0,
        0.0,
    );
    assert_eq!(
        alpha_at(&grown, 20, 3, 10),
        255,
        "outside the path, inside the offset"
    );
    assert_eq!(alpha_at(&grown, 20, 0, 10), 0, "and not beyond it");

    let shrunk = rasterise_contents(
        &with(item(square(5.0, 5.0, 10.0)), vec![offset(-3.0)]),
        20,
        20,
        0.0,
        0.0,
        20.0,
        20.0,
        0.0,
    );
    assert_eq!(
        alpha_at(&shrunk, 20, 6, 10),
        0,
        "inside the path, outside the offset"
    );
    assert_eq!(
        alpha_at(&shrunk, 20, 10, 10),
        255,
        "and the middle is still there"
    );
}

#[test]
fn a_repeater_draws_a_copy_at_every_step() {
    let contents = with(
        item(square(0.0, 0.0, 6.0)),
        vec![ModifierKind::Repeat(repeater(3.0, 10.0))],
    );
    let rgba = rasterise_contents(&contents, 40, 10, 0.0, 0.0, 40.0, 10.0, 0.0);
    for x in [3, 13, 23] {
        assert_eq!(alpha_at(&rgba, 40, x, 3), 255, "a copy at {x}");
    }
    for x in [8, 18, 33] {
        assert_eq!(alpha_at(&rgba, 40, x, 3), 0, "the gap at {x}");
    }
}

#[test]
fn the_copy_count_is_held_at_the_ceiling_and_never_fractional() {
    let copies = |n: f64| {
        let ShapeEntry::Modifier(m) = modifier(ModifierKind::Repeat(repeater(n, 1.0))) else {
            unreachable!()
        };
        modifier::copies_at(&[&m], 0.0).len()
    };
    assert_eq!(copies(1e9), modifier::MAX_COPIES as usize);
    assert_eq!(copies(-4.0), 1, "never fewer than the original");
    assert_eq!(copies(2.6), 3);
}

#[test]
fn modifiers_act_on_the_art_above_them_and_stack() {
    let drawn = |contents: &[ShapeEntry]| {
        let rgba = rasterise_contents(contents, 40, 40, 0.0, 0.0, 40.0, 40.0, 0.0);
        (0..40u32)
            .flat_map(|y| (0..40u32).map(move |x| (x, y)))
            .filter(|&(x, y)| alpha_at(&rgba, 40, x, y) > 0)
            .count()
    };
    let (a, b) = (item(square(0.0, 0.0, 4.0)), item(square(0.0, 10.0, 4.0)));
    let step = || modifier(ModifierKind::Repeat(repeater(2.0, 10.0)));

    let both = vec![
        ShapeEntry::Item(a.clone()),
        ShapeEntry::Item(b.clone()),
        step(),
    ];
    assert_eq!(drawn(&both), 4 * 16);

    let one = vec![
        ShapeEntry::Item(a.clone()),
        step(),
        ShapeEntry::Item(b.clone()),
    ];
    assert_eq!(drawn(&one), 3 * 16);

    let grid = vec![
        ShapeEntry::Item(a.clone()),
        step(),
        modifier(ModifierKind::Repeat(repeater(3.0, 0.0))),
    ];
    let art = modifier::lowered(&grid);
    assert_eq!(modifier::copies_at(&art[0].mods, 0.0).len(), 6);

    let grouped = vec![
        ShapeEntry::Item(a.clone()),
        ShapeEntry::Group(modifier::ShapeGroup {
            id: Uuid::now_v7(),
            name: "Group".into(),
            entries: vec![ShapeEntry::Item(b.clone()), step()],
            hidden: false,
            extra: serde_json::Map::new(),
        }),
    ];
    assert_eq!(drawn(&grouped), 3 * 16);

    let mut old_a = serde_json::to_value(&a).unwrap();
    old_a["repeat_copies"] = serde_json::json!(2.0);
    old_a["repeat_position_x"] = serde_json::json!(10.0);
    let mut old_b = serde_json::to_value(&b).unwrap();
    old_b["repeat_copies"] = serde_json::json!(2.0);
    old_b["repeat_position_x"] = serde_json::json!(10.0);
    let lifted: Vec<ShapeEntry> =
        modifier::read_entries(serde_json::json!([old_a, old_b])).unwrap();
    assert!(matches!(
        lifted.as_slice(),
        [ShapeEntry::Item(_), ShapeEntry::Modifier(_), ShapeEntry::Group(g)] if g.entries.len() == 2
    ));
    assert_eq!(drawn(&lifted), 4 * 16);
    let again = modifier::read_entries(serde_json::to_value(&lifted).unwrap()).unwrap();
    assert_eq!(lifted, again);
    let written = serde_json::to_string(&lifted).unwrap();
    assert!(!written.contains("repeat_copies"), "{written}");
    assert!(written.contains("\"modifier\":\"repeat\""), "{written}");
}

fn combined(kind: u32) -> (u8, u8, u8) {
    let mut b = item(square(10.0, 10.0, 20.0));
    b.combine = kind;
    b.fill = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
    let contents = entries(vec![item(square(0.0, 0.0, 20.0)), b]);
    let rgba = rasterise_contents(&contents, 30, 30, 0.0, 0.0, 30.0, 30.0, 0.0);
    (
        alpha_at(&rgba, 30, 5, 5),
        alpha_at(&rgba, 30, 15, 15),
        alpha_at(&rgba, 30, 25, 25),
    )
}

#[test]
fn an_intersect_keeps_only_what_both_paths_covered() {
    assert_eq!(combined(3), (0, 255, 0));
}

#[test]
fn an_exclude_keeps_what_exactly_one_path_covered() {
    assert_eq!(combined(4), (255, 0, 255));
}

#[test]
fn a_subtracted_hole_is_a_hole_and_the_ring_round_it_is_filled() {
    let mut hole = item(square(10.0, 10.0, 10.0));
    hole.combine = 2;
    let contents = entries(vec![item(square(0.0, 0.0, 30.0)), hole]);
    let rgba = rasterise_contents(&contents, 30, 30, 0.0, 0.0, 30.0, 30.0, 0.0);
    assert_eq!(alpha_at(&rgba, 30, 15, 15), 0, "the middle is empty");
    for (x, y) in [(5, 5), (25, 25), (5, 25), (25, 5)] {
        assert_eq!(alpha_at(&rgba, 30, x, y), 255, "the ring at {x},{y}");
    }
}

#[test]
fn a_path_that_crosses_itself_stays_filled_where_it_crosses() {
    let vertices = (0..5)
        .map(|i| {
            let a = (f64::from(i) * 144.0 - 90.0).to_radians();
            Vertex {
                pos: (15.0 + 14.0 * a.cos(), 15.0 + 14.0 * a.sin()),
                tan_in: (0.0, 0.0),
                tan_out: (0.0, 0.0),
            }
        })
        .collect();
    let star = BezierPath {
        vertices,
        closed: true,
    };
    let rgba = rasterise_contents(
        &entries(vec![item(star)]),
        30,
        30,
        0.0,
        0.0,
        30.0,
        30.0,
        0.0,
    );
    assert_eq!(alpha_at(&rgba, 30, 15, 15), 255, "the middle is filled");
}

#[test]
fn a_run_folds_left_to_right_so_three_items_read_in_order() {
    let mut b = item(square(15.0, 0.0, 15.0));
    b.combine = 1;
    let mut c = item(square(10.0, 0.0, 10.0));
    c.combine = 2;
    let contents = entries(vec![item(square(0.0, 0.0, 15.0)), b, c]);
    let rgba = rasterise_contents(&contents, 30, 10, 0.0, 0.0, 30.0, 10.0, 0.0);
    assert_eq!(alpha_at(&rgba, 30, 5, 5), 255, "A survives");
    assert_eq!(alpha_at(&rgba, 30, 15, 5), 0, "C cut the middle out");
    assert_eq!(alpha_at(&rgba, 30, 25, 5), 255, "B survives");
}

#[test]
fn a_trimmed_outline_stays_open_through_a_combine_and_what_follows() {
    let outlined = |mut it: ShapeItem| {
        it.fill = None;
        it.stroke = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
        it.stroke_width = Property::fixed(2.0);
        it
    };
    let drawn = |mut contents: Vec<ShapeEntry>, kinds: Vec<ModifierKind>| {
        contents.extend(kinds.into_iter().map(modifier));
        let lines: Vec<Vec<(f64, f64)>> = {
            let items = modifier::lowered(&contents);
            let art = Art::at(&items, 0..items.len(), 0.0).unwrap();
            let placed = art.placed(&Affine::IDENTITY);
            let lines = art.stroked(&placed, 1.0, 0.0);
            lines.into_iter().map(|l| l.0).collect()
        };
        assert_eq!(lines.len(), 1);
        lines.into_iter().next().unwrap()
    };
    let run = || {
        let mut b = item(square(10.0, 10.0, 20.0));
        b.combine = 1;
        entries(vec![outlined(item(square(0.0, 0.0, 20.0))), b])
    };
    let apart = |line: &[(f64, f64)]| geometry::dist(line[0], line[line.len() - 1]);
    let length =
        |line: &[(f64, f64)]| -> f64 { line.windows(2).map(|w| geometry::dist(w[0], w[1])).sum() };
    assert!((length(&drawn(run(), vec![])) - 120.0).abs() < 1e-6);
    let half = drawn(run(), vec![trim(0.0, 50.0)]);
    assert!((length(&half) - 60.0).abs() < 1e-6 && apart(&half) > 1.0);
    let ModifierKind::Trim(mut turned) = trim(0.0, 100.0) else {
        unreachable!()
    };
    turned.offset = Property::fixed(90.0);
    let whole = drawn(run(), vec![ModifierKind::Trim(turned)]);
    assert!((length(&whole) - 120.0).abs() < 1e-6, "no corner is cut");

    let mut back = square(10.0, 10.0, 20.0);
    back.vertices.reverse();
    for path in [square(10.0, 10.0, 20.0), back] {
        let one = || entries(vec![outlined(item(path.clone()))]);
        let pushed = drawn(one(), vec![trim(0.0, 50.0), offset(3.0)]);
        assert!(apart(&pushed) > 20.0);
        let (x0, y0) =
            (pushed.iter()).fold((99.0f64, 99.0f64), |(x, y), p| (x.min(p.0), y.min(p.1)));
        let (x1, y1) = (pushed.iter()).fold((0.0f64, 0.0f64), |(x, y), p| (x.max(p.0), y.max(p.1)));
        assert!(x0 < 8.0 || y0 < 8.0 || x1 > 32.0 || y1 > 32.0, "outward");
        let smooth = ModifierKind::Smooth(modifier::Smooth {
            amount: Property::fixed(2.0),
            extra: serde_json::Map::new(),
        });
        assert!(apart(&drawn(one(), vec![trim(0.0, 50.0), smooth])) > 20.0);
    }
}

#[test]
fn combining_a_shape_is_deterministic() {
    let mut b = item(square(3.0, 3.0, 9.0));
    b.combine = 2;
    let contents = entries(vec![item(square(0.0, 0.0, 10.0)), b]);
    let once = rasterise_contents(&contents, 16, 16, 0.0, 0.0, 16.0, 16.0, 0.0);
    let twice = rasterise_contents(&contents, 16, 16, 0.0, 0.0, 16.0, 16.0, 0.0);
    assert_eq!(once, twice);
}

fn shape_key(secs: i64, path: &BezierPath) -> crate::mask::PathKeyframe {
    crate::mask::PathKeyframe {
        time: crate::time::Rational::new(secs, 1).expect("a whole second"),
        path: path.clone(),
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    }
}

#[test]
fn the_morph_is_what_the_picture_and_the_box_both_read() {
    let (from, to) = (square(0.0, 0.0, 10.0), square(20.0, 0.0, 10.0));
    let mut it = item(from.clone());
    it.path_keys = vec![shape_key(0, &from), shape_key(2, &to)];

    assert_eq!(it.bounds(&[], 0.0), Some((0.0, 0.0, 10.0, 10.0)));
    assert_eq!(it.bounds(&[], 2.0), Some((20.0, 0.0, 30.0, 10.0)));
    assert_eq!(it.bounds(&[], 1.0), Some((10.0, 0.0, 20.0, 10.0)));

    let contents = entries(vec![it]);
    let rgba = rasterise_contents(&contents, 30, 10, 0.0, 0.0, 30.0, 10.0, 2.0);
    assert_eq!(alpha_at(&rgba, 30, 25, 5), 255, "drawn where the key says");
    assert_eq!(alpha_at(&rgba, 30, 5, 5), 0, "and nowhere else");
}

#[test]
fn an_unkeyed_shape_is_absent_from_the_file() {
    let json = serde_json::to_string(&item(square(0.0, 0.0, 4.0))).unwrap();
    assert!(!json.contains("path_keys"), "{json}");
    assert!(!json.contains("gradient"), "{json}");

    let mut keyed = item(square(0.0, 0.0, 4.0));
    keyed.path_keys = vec![shape_key(1, &square(2.0, 2.0, 4.0))];
    keyed.gradient = 1;
    keyed.gradient_end_opacity = Property::fixed(0.0);
    keyed.gradient_stops = vec![GradientStop {
        position: Property::fixed(40.0),
        colour: colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])),
        opacity: Property::fixed(50.0),
        midpoint: 50.0,
    }];
    let json = serde_json::to_string(&keyed).unwrap();
    assert!(json.contains("path_keys"), "{json}");
    let back: ShapeItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back.path_keys.len(), 1);
    assert_eq!(back, keyed);
}

#[test]
fn a_parametric_rectangle_draws_its_numbers_and_a_keyed_width_moves_it() {
    use crate::anim::{Animation, Keyframe, SideInterp};
    use crate::time::Rational;
    let key = |secs: i64, value: f64| Keyframe {
        time: Rational::new(secs, 1).unwrap(),
        value,
        interp_in: SideInterp::Linear,
        interp_out: SideInterp::Linear,
    };
    let mut made = item(square(0.0, 0.0, 1.0));
    made.primitive = Some(primitive::ShapePrimitive {
        kind: 0,
        position_x: Property::fixed(50.0),
        position_y: Property::fixed(50.0),
        width: Property {
            animation: Animation::Keyframed(vec![key(0, 40.0), key(1, 80.0)]),
            extra: serde_json::Map::new(),
        },
        height: Property::fixed(40.0),
        roundness: Property::zero(),
        points: Property::fixed(5.0),
        rotation: Property::zero(),
        outer_radius: Property::zero(),
        inner_radius: Property::zero(),
        outer_roundness: Property::zero(),
        inner_roundness: Property::zero(),
        extra: serde_json::Map::new(),
    });
    let contents = entries(vec![made]);
    assert!(modifier::items(&contents)[0].path_is_animated());
    assert_eq!(
        contents_bounds(&contents, 0.0),
        Some((30.0, 30.0, 70.0, 70.0))
    );
    assert_eq!(
        contents_bounds(&contents, 1.0),
        Some((10.0, 30.0, 90.0, 70.0))
    );
    let drawn = |c: &[ShapeEntry]| rasterise_contents(c, 100, 100, 0.0, 0.0, 100.0, 100.0, 0.0);
    assert_eq!(
        drawn(&contents),
        drawn(&entries(vec![item(
            Mask::rectangle(30.0, 30.0, 40.0, 40.0).path
        )]))
    );
}

#[test]
fn an_eye_switched_off_leaves_its_part_out() {
    let draw =
        |contents: &[ShapeEntry]| rasterise_contents(contents, 40, 20, 0.0, 0.0, 40.0, 20.0, 0.0);
    let mut over = item(square(0.0, 0.0, 20.0));
    over.fill = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
    let mut hidden = over.clone();
    hidden.hidden = true;
    let under = item(square(0.0, 0.0, 20.0));
    let rgba = draw(&entries(vec![under.clone(), hidden.clone()]));
    assert_eq!(
        rgb_at(&rgba, 40, 10, 10),
        [255, 0, 0],
        "the hidden item is not drawn"
    );
    assert_eq!(
        modifier::items(&entries(vec![under.clone(), hidden])).len(),
        2,
        "but it is still there to edit"
    );

    let mut outlined = item(square(4.0, 4.0, 12.0));
    outlined.stroke = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
    outlined.stroke_width = Property::fixed(3.0);
    outlined.fill_hidden = true;
    let rgba = draw(&entries(vec![outlined.clone()]));
    assert_eq!(alpha_at(&rgba, 40, 10, 10), 0, "no fill inside");
    assert_eq!(
        rgb_at(&rgba, 40, 4, 10),
        [0, 255, 0],
        "the outline still there"
    );
    outlined.fill_hidden = false;
    outlined.stroke_hidden = true;
    let rgba = draw(&entries(vec![outlined]));
    assert_eq!(rgb_at(&rgba, 40, 10, 10), [255, 0, 0], "the fill back");
    assert_eq!(rgb_at(&rgba, 40, 4, 10), [255, 0, 0], "the outline gone");

    let mut contents = with(
        item(square(0.0, 0.0, 6.0)),
        vec![ModifierKind::Repeat(repeater(3.0, 10.0))],
    );
    if let ShapeEntry::Modifier(m) = &mut contents[1] {
        m.hidden = true;
    }
    let rgba = draw(&contents);
    assert_eq!(alpha_at(&rgba, 40, 3, 3), 255, "the original");
    assert_eq!(
        alpha_at(&rgba, 40, 13, 3),
        0,
        "no copy from a hidden repeater"
    );

    let mut group = modifier::ShapeGroup::new("Group", entries(vec![under]));
    group.hidden = true;
    assert!(
        draw(&[ShapeEntry::Group(group)]).iter().all(|&b| b == 0),
        "a hidden group draws nothing"
    );
}

#[test]
fn an_items_own_modifier_acts_on_it_alone_and_a_global_one_on_every_item() {
    let own = |kind| match modifier(kind) {
        ShapeEntry::Modifier(m) => ShapeEntry::Modifier(ShapeModifier { own: true, ..m }),
        e => e,
    };
    let a = item(square(0.0, 0.0, 10.0));
    let b = item(square(50.0, 0.0, 10.0));
    let contents = vec![
        ShapeEntry::Item(a),
        own(ModifierKind::Repeat(repeater(3.0, 12.0))),
        ShapeEntry::Item(b),
        own(offset(2.0)),
        modifier(trim(0.0, 50.0)),
    ];
    let kinds = |n: usize| {
        modifier::lowered(&contents)[n]
            .mods
            .iter()
            .map(|m| m.kind.label())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        kinds(0),
        ["Repeater", "Trim paths"],
        "its own, then the global one"
    );
    assert_eq!(
        kinds(1),
        ["Offset paths", "Trim paths"],
        "not the first item's repeater"
    );
}

#[test]
fn a_keyed_path_moves_the_layers_picture_with_it() {
    let (from, to) = (square(20.0, 20.0, 100.0), square(250.0, 250.0, 50.0));
    let mut it = item(from.clone());
    it.path_keys = vec![shape_key(0, &from), shape_key(2, &to)];
    let layer = crate::edits::base_layer(
        "Box".to_owned(),
        crate::model::LayerKind::Shape {
            contents: entries(vec![it]),
        },
        crate::time::Rational::new(2, 1).expect("two seconds"),
        crate::model::TransformGroup::default(),
    );
    assert_eq!(crate::model::art_shift(&layer, 0.0), (0.0, 0.0));
    assert_eq!(crate::model::art_shift(&layer, 2.0), (230.0, 230.0));
    let read = |l: &crate::model::Layer, p: &crate::anim::Property| {
        let _ = l;
        p.value_at(2.0)
    };
    let placed = crate::model::placement(&layer, 2.0, &read);
    assert_eq!((placed.anchor.0, placed.anchor.1), (-230.0, -230.0));

    let mut doc = crate::model::Document::new();
    let (id, ops) = crate::edits::new_comp_ops(&doc, Default::default(), None);
    for op in &ops {
        crate::ops::apply(&mut doc, op).expect("a comp");
    }
    let mut comp = doc.comp(id).expect("the comp").clone();
    let mut child = crate::edits::base_layer(
        "Child".to_owned(),
        crate::model::LayerKind::Null,
        crate::time::Rational::new(2, 1).expect("two seconds"),
        crate::model::TransformGroup::default(),
    );
    child.parent = Some(layer.id);
    comp.layers = vec![layer, child];
    let parents = crate::model::parent_placements(&comp, &comp.layers[1], 2.0, &read, None);
    let anchor = parents[0].1.anchor;
    assert_eq!((anchor.0, anchor.1), (0.0, 0.0), "its children stay put");
}

#[test]
fn expanding_a_repeater_keeps_the_picture() {
    use super::expand;
    let same = |contents: &[ShapeEntry], what: &str| {
        let out = expand::all_expanded(contents, 0.0);
        assert!(
            !format!("{out:?}").contains("Repeat("),
            "{what}: still there"
        );
        for t in [0.0, 0.5] {
            let drawn = |c: &[ShapeEntry]| rasterise_contents(c, 120, 60, 0.0, 0.0, 120.0, 60.0, t);
            let (before, after) = (drawn(contents), drawn(&out));
            let worst = before.iter().zip(&after).map(|(a, b)| a.abs_diff(*b));
            let worst = worst.max().unwrap_or(0);
            assert!(worst <= 2, "{what} at {t}: off by {worst}");
            assert!(before.iter().any(|v| *v > 0), "{what}: nothing drawn");
        }
    };
    let key = |secs: i64, value: f64| crate::anim::Keyframe {
        time: crate::time::Rational::new(secs, 1).expect("a whole second"),
        value,
        interp_in: crate::anim::SideInterp::Linear,
        interp_out: crate::anim::SideInterp::Linear,
    };
    let fading = || {
        ModifierKind::Repeat(Repeater {
            scale: Property::fixed(90.0),
            end_opacity: Property::fixed(50.0),
            ..repeater(3.0, 30.0)
        })
    };

    let mut outlined = item(square(4.0, 4.0, 12.0));
    outlined.stroke = Some([0.0, 1.0, 0.0, 1.0].map(Property::fixed));
    outlined.stroke_width.animation =
        crate::anim::Animation::Keyframed(vec![key(0, 2.0), key(1, 4.0)]);
    outlined.dashes = vec![Property::fixed(3.0)];
    outlined.dash_offset = Property::fixed(1.0);
    let mut eased = outlined.clone();
    if let crate::anim::Animation::Keyframed(keys) = &mut eased.stroke_width.animation {
        keys[0].interp_out = crate::anim::SideInterp::Bezier {
            speed: 12.0,
            influence: 0.5,
        };
    }
    same(&with(outlined, vec![fading()]), "an outline and its dashes");
    same(&with(eased, vec![fading()]), "an eased outline");

    let mut ramp = item(square(4.0, 4.0, 12.0));
    ramp.gradient = 1;
    ramp.gradient_start_x = Property::fixed(4.0);
    ramp.gradient_end_x = Property::fixed(16.0);
    same(&with(ramp, vec![fading()]), "a gradient");

    let mut morph = item(square(4.0, 4.0, 12.0));
    morph.path_keys = vec![
        shape_key(0, &square(4.0, 4.0, 12.0)),
        shape_key(1, &square(4.0, 4.0, 20.0)),
    ];
    same(&with(morph, vec![fading()]), "shape keys");

    let primitive: primitive::ShapePrimitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": 10.0, "position_y": 10.0, "width": 12.0, "height": 12.0,
    }))
    .expect("a rectangle");
    let mut made = item(primitive.path_at(0.0));
    made.primitive = Some(primitive);
    same(&with(made, vec![fading()]), "a parametric shape");

    let mut joined = item(square(8.0, 8.0, 12.0));
    joined.combine = 1;
    let run = vec![
        ShapeEntry::Item(item(square(4.0, 4.0, 8.0))),
        ShapeEntry::Item(joined),
        modifier(fading()),
    ];
    same(&run, "a combined run");

    let trimmed = vec![
        ShapeEntry::Item(item(square(4.0, 4.0, 12.0))),
        modifier(trim(0.0, 50.0)),
        modifier(ModifierKind::Repeat(repeater(2.0, 30.0))),
    ];
    same(&trimmed, "a trim above it");

    let row = modifier::ShapeGroup::new(
        "Row",
        with(
            item(square(2.0, 2.0, 8.0)),
            vec![ModifierKind::Repeat(repeater(3.0, 12.0))],
        ),
    );
    let down = ModifierKind::Repeat(Repeater {
        position_y: Property::fixed(20.0),
        ..repeater(2.0, 0.0)
    });
    let grid = vec![ShapeEntry::Group(row.clone()), modifier(down)];
    same(&grid, "a grid");
    let cells = |c: &[ShapeEntry]| format!("{c:?}").matches("ShapeItem {").count();
    assert_eq!(cells(&expand::all_expanded(&grid, 0.0)), 6);

    let ShapeEntry::Modifier(inner) = &row.entries[1] else {
        panic!("the row's repeater");
    };
    let below = ShapeEntry::Item(item(square(2.0, 40.0, 8.0)));
    let beside = vec![ShapeEntry::Group(row.clone()), below.clone()];
    let out = expand::expanded(&beside, inner.id, 0.0).expect("it is there");
    assert_eq!(cells(&out), 4);
    let missing = Uuid::now_v7();
    assert!(expand::expanded(&beside, missing, 0.0).is_none());
    assert!(expand::split(&beside, missing, 0.0).is_none());

    let parts = expand::split_all(&grid, 0.0);
    assert_eq!(parts.len(), 6);
    let covered = |rgba: &[u8]| -> Vec<bool> { rgba.chunks(4).map(|p| p[3] > 0).collect() };
    let drawn = |c: &[ShapeEntry]| rasterise_contents(c, 120, 60, 0.0, 0.0, 120.0, 60.0, 0.0);
    let mut all = vec![false; 120 * 60];
    for part in &parts {
        for (a, b) in all.iter_mut().zip(covered(&drawn(part))) {
            *a |= b;
        }
    }
    assert_eq!(all, covered(&drawn(&grid)));
    let parts = expand::split(&beside, inner.id, 0.0).expect("it is there");
    assert_eq!(
        parts.iter().map(|p| cells(p)).collect::<Vec<_>>(),
        [2, 1, 1]
    );
    let names: Vec<&str> = parts
        .iter()
        .flatten()
        .filter_map(|e| match e {
            ShapeEntry::Group(g) => g.entries.first(),
            _ => None,
        })
        .filter_map(|e| match e {
            ShapeEntry::Item(i) => Some(i.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(names, ["Rectangle", "Rectangle 2", "Rectangle 3"]);
}

#[test]
fn an_expression_that_widens_a_shape_moves_its_corner_out() {
    let mut it = item(square(200.0, 200.0, 100.0));
    it.primitive = serde_json::from_value(serde_json::json!({
        "kind": 0, "position_x": 250.0, "position_y": 250.0, "height": 100.0,
        "width": { "animation": { "Expression": "100 + time * 40" } },
    }))
    .ok();
    let layer = crate::edits::base_layer(
        "Box".to_owned(),
        crate::model::LayerKind::Shape {
            contents: entries(vec![it]),
        },
        crate::time::Rational::new(2, 1).expect("two seconds"),
        crate::model::TransformGroup::default(),
    );
    let context = std::sync::Arc::new(crate::expression::ExpressionContext {
        comp_time: 2.0,
        ..crate::expression::ExpressionContext::detached()
    });
    let _on = crate::expression::OnLayer::at(context, 2.0);
    assert_eq!(crate::model::art_shift(&layer, 2.0), (-40.0, 0.0));
}

#[test]
fn nothing_is_drawn_outside_the_drawn_box() {
    let held = |kinds: Vec<ModifierKind>, change: &dyn Fn(&mut ShapeItem)| {
        let mut holder = item(Mask::rectangle(0.0, 0.0, 200.0, 120.0).path);
        holder.fill_hidden = true;
        let mut art = item(Mask::ellipse(60.0, 50.0, 25.0, 18.0).path);
        art.stroke = Some(colour::still(LinearColour([1.0; 4])));
        art.stroke_width = Property::fixed(6.0);
        change(&mut art);
        let mut group = with(art, kinds);
        group.insert(0, ShapeEntry::Item(holder));
        group
    };
    let line = |i: &mut ShapeItem| i.fill = None;
    let cases = [
        held(vec![], &|_| {}),
        held(vec![trim(10.0, 35.0)], &line),
        held(vec![trim(5.0, 60.0), offset(7.0)], &|_| {}),
        held(vec![ModifierKind::Repeat(repeater(3.0, 40.0))], &|_| {}),
    ];
    for (n, contents) in cases.iter().enumerate() {
        let whole = contents_bounds(contents, 0.0).unwrap();
        let (x0, y0, x1, y1) = drawn_bounds(contents, 0.0).unwrap();
        assert!((x1 - x0) * (y1 - y0) < 0.7 * (whole.2 - whole.0) * (whole.3 - whole.1));
        let rgba = rasterise_contents(contents, 200, 120, 0.0, 0.0, 200.0, 120.0, 0.0);
        let mut lit = 0;
        for (x, y) in (0..200).flat_map(|x| (0..120).map(move |y| (x, y))) {
            let (px, py) = (f64::from(x), f64::from(y));
            let inside = px + 1.0 > x0 && px < x1 && py + 1.0 > y0 && py < y1;
            let alpha = alpha_at(&rgba, 200, x, y);
            assert!(inside || alpha == 0, "case {n} draws at {x}, {y}");
            lit += u32::from(alpha > 0);
        }
        assert!(lit > 100, "case {n} draws something");
    }
    let faded = held(vec![], &|i| i.opacity = Property::zero());
    assert!(drawn_bounds(&faded, 0.0).is_none());
}

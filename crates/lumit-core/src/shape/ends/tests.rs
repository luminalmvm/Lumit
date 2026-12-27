use super::super::tests::{alpha_at, entries, item, square};
use super::{StrokeEnds, BEVEL, BUTT, MITRE, ROUND, SQUARE};
use crate::anim::Property;
use crate::mask::{BezierPath, Vertex};
use crate::model::LinearColour;
use crate::shape::{colour, rasterise_contents, ShapeItem};

fn outlined(points: &[(f64, f64)], closed: bool, width: f64, ends: StrokeEnds) -> ShapeItem {
    let mut it = item(BezierPath {
        vertices: points
            .iter()
            .map(|&pos| Vertex {
                pos,
                tan_in: (0.0, 0.0),
                tan_out: (0.0, 0.0),
            })
            .collect(),
        closed,
    });
    it.fill = None;
    it.stroke = Some(colour::still(LinearColour([0.0, 1.0, 0.0, 1.0])));
    it.stroke_width = Property::fixed(width);
    it.stroke_ends = Some(Box::new(ends));
    it
}

fn drawn(it: ShapeItem) -> Vec<u8> {
    rasterise_contents(&entries(vec![it]), 100, 80, 0.0, 0.0, 100.0, 80.0, 0.0)
}

fn rounded(cap: u32, join: u32, roundness: f64) -> StrokeEnds {
    let mut ends = StrokeEnds::new(cap, join);
    ends.cap_roundness = Property::fixed(roundness);
    ends
}

fn outlined_with(cap: u32, join: u32, roundness: f64, corner: bool) -> Vec<u8> {
    let mut points = vec![(20.0, 20.5), (80.0, 20.5)];
    if corner {
        points.push((80.0, 60.5));
    }
    drawn(outlined(
        &points,
        false,
        12.0,
        rounded(cap, join, roundness),
    ))
}

#[test]
fn a_butt_end_stops_at_the_last_point_and_a_square_one_goes_half_the_width_past_it() {
    let butt = outlined_with(BUTT, ROUND, 0.0, false);
    assert!(alpha_at(&butt, 100, 21, 20) > 200, "drawn up to the end");
    assert_eq!(alpha_at(&butt, 100, 18, 20), 0, "and not past it");
    assert!(alpha_at(&butt, 100, 21, 15) > 200, "its corner is square");

    let square = outlined_with(SQUARE, ROUND, 0.0, false);
    assert!(
        alpha_at(&square, 100, 15, 20) > 200,
        "half the width past the end"
    );
    assert!(alpha_at(&square, 100, 15, 15) > 200, "with a square corner");
    assert_eq!(alpha_at(&square, 100, 12, 20), 0, "and no further");

    let round = outlined_with(SQUARE, ROUND, 100.0, false);
    assert!(
        alpha_at(&round, 100, 15, 20) > 200,
        "a fully rounded square end still reaches"
    );
    assert_eq!(alpha_at(&round, 100, 15, 15), 0, "but its corner is gone");
}

#[test]
fn a_rounded_butt_end_rounds_inside_the_line() {
    let rounded_end = outlined_with(BUTT, ROUND, 100.0, false);
    assert_eq!(
        alpha_at(&rounded_end, 100, 18, 20),
        0,
        "still stops at the end"
    );
    assert_eq!(
        alpha_at(&rounded_end, 100, 20, 15),
        0,
        "its corner rounded away"
    );
    assert!(
        alpha_at(&rounded_end, 100, 21, 20) > 200,
        "the middle reaches the end"
    );

    let mut dashed = outlined(
        &[(20.0, 20.5), (80.0, 20.5)],
        false,
        20.0,
        rounded(BUTT, ROUND, 50.0),
    );
    dashed.dashes = vec![Property::fixed(10.0)];
    let dashed = drawn(dashed);
    assert!(
        alpha_at(&dashed, 100, 25, 20) > 200,
        "a dash no longer than its rounding still draws"
    );
    assert_eq!(alpha_at(&dashed, 100, 35, 20), 0, "and its gap does not");
}

#[test]
fn a_mitre_fills_the_corner_and_a_bevel_cuts_it() {
    let mitre = outlined_with(BUTT, MITRE, 0.0, true);
    assert!(alpha_at(&mitre, 100, 85, 15) > 200, "the mitre's tip");
    let bevel = outlined_with(BUTT, BEVEL, 0.0, true);
    assert_eq!(alpha_at(&bevel, 100, 85, 15), 0, "cut off");
    assert!(alpha_at(&bevel, 100, 82, 18) > 200, "the bevel itself");
    let round = outlined_with(BUTT, ROUND, 0.0, true);
    assert_eq!(
        alpha_at(&round, 100, 85, 15),
        0,
        "a round corner stops short of the tip"
    );
    assert!(alpha_at(&round, 100, 83, 17) > 200, "but fills the arc");

    let mut limited = rounded(BUTT, MITRE, 0.0);
    limited.mitre_limit = Property::fixed(1.2);
    let limited = drawn(outlined(
        &[(20.0, 20.5), (80.0, 20.5), (80.0, 60.5)],
        false,
        12.0,
        limited,
    ));
    assert_eq!(
        alpha_at(&limited, 100, 85, 15),
        0,
        "past its limit a mitre is cut"
    );

    let mut ring = outlined(
        &[(20.0, 20.0), (60.0, 20.0), (60.0, 60.0), (20.0, 60.0)],
        true,
        10.0,
        rounded(BUTT, MITRE, 0.0),
    );
    ring.dashes = vec![Property::fixed(30.0), Property::fixed(10.0)];
    ring.dash_offset = Property::fixed(10.0);
    assert!(
        alpha_at(&drawn(ring), 100, 17, 17) > 200,
        "a dash over the first point turns its corner whole"
    );
}

#[test]
fn round_ends_and_corners_are_the_brush_they_always_were() {
    let it = outlined(
        &[(20.0, 20.5), (80.0, 20.5)],
        false,
        12.0,
        rounded(ROUND, ROUND, 50.0),
    );
    let mut plain = it.clone();
    plain.stroke_ends = None;
    assert_eq!(drawn(plain), drawn(it));
}

#[test]
fn round_stroke_ends_are_absent_from_the_file() {
    let it = item(square(0.0, 0.0, 10.0));
    let json = serde_json::to_string(&it).expect("writes");
    assert!(!json.contains("stroke_ends"));
    let mut chosen = it;
    let mut ends = rounded(SQUARE, MITRE, 25.0);
    ends.mitre_limit = Property::fixed(10.0);
    chosen.stroke_ends = Some(Box::new(ends));
    let json = serde_json::to_string(&chosen).expect("writes");
    let back: ShapeItem = serde_json::from_str(&json).expect("reads");
    assert_eq!(back.stroke_ends, chosen.stroke_ends);

    let newer: StrokeEnds =
        serde_json::from_value(serde_json::json!({"cap": 7, "join": 1})).expect("reads");
    assert_eq!(
        newer,
        StrokeEnds::new(ROUND, MITRE),
        "an unknown cap is round"
    );
}

#[test]
fn the_box_holds_a_mitres_tip_and_a_square_end() {
    let close = |a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)| {
        [a.0 - b.0, a.1 - b.1, a.2 - b.2, a.3 - b.3]
            .iter()
            .all(|d| d.abs() < 1e-9)
    };
    let line = [(0.0, 0.0), (100.0, 0.0)];
    let reach = 20.0 * std::f64::consts::SQRT_2;
    let square = outlined(&line, false, 40.0, StrokeEnds::new(SQUARE, ROUND));
    let square = square.bounds(&[], 0.0).expect("a box");
    assert!(
        close(square, (-reach, -reach, 100.0 + reach, reach)),
        "{square:?}"
    );
    let corners = [(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)];
    let mitre = outlined(&corners, true, 40.0, StrokeEnds::new(BUTT, MITRE));
    let mitre = mitre.bounds(&[], 0.0).expect("a box");
    assert!(close(mitre, (-80.0, -80.0, 180.0, 180.0)), "{mitre:?}");
}

#[test]
fn a_solid_outline_ends_as_the_flat_one_does() {
    let reach = |cap: u32| {
        let line = [[20.0, 20.0], [80.0, 20.0]];
        let contours =
            crate::shape::solid::outline_of(&line, 10.0, Some(&StrokeEnds::new(cap, MITRE)), 0.0);
        let xs = contours.iter().flatten().map(|p| p[0]);
        let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        (lo, hi)
    };
    let (lo, hi) = reach(BUTT);
    assert!(
        (lo - 20.0).abs() < 1e-3 && (hi - 80.0).abs() < 1e-3,
        "butt: {lo}..{hi}"
    );
    let (lo, hi) = reach(SQUARE);
    assert!(
        (lo - 15.0).abs() < 1e-3 && (hi - 85.0).abs() < 1e-3,
        "square: {lo}..{hi}"
    );
}

#[test]
fn an_outline_with_a_taper_is_as_wide_as_one_without() {
    let plain = outlined(
        &[(20.0, 20.5), (80.0, 60.0)],
        false,
        5.0,
        StrokeEnds::new(ROUND, ROUND),
    );
    let mut tapered = plain.clone();
    tapered.taper = Some(crate::shape::Taper {
        start: Property::zero(),
        end: Property::zero(),
        start_length: Property::fixed(50.0),
        end_length: Property::fixed(50.0),
        ease: Property::zero(),
        scope: 0,
    });
    let (plain, tapered) = (drawn(plain), drawn(tapered));
    let apart = plain.iter().zip(&tapered).map(|(a, b)| a.abs_diff(*b));
    let apart = apart.skip(3).step_by(4).max();
    assert!(apart <= Some(26), "{apart:?}");
}

#[test]
fn a_line_that_doubles_back_is_rounded_past_its_turn_whichever_way_it_heads() {
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let from = (50.0 - 20.0 * dx, 40.0 - 20.0 * dy);
        let turned = drawn(outlined(
            &[from, (50.0, 40.0), from],
            false,
            20.0,
            StrokeEnds::new(BUTT, ROUND),
        ));
        let (x, y) = ((50.0 + 7.0 * dx) as u32, (40.0 + 7.0 * dy) as u32);
        assert!(alpha_at(&turned, 100, x, y) > 200, "heading {dx}, {dy}");
    }
}

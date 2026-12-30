use lumit_core::mask::MaskPolyline;
use lumit_core::text::{ParagraphStyle, TextStyle};

use super::tests::{block, kerned};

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
fn an_emoji_is_drawn_whole_whichever_way_its_path_runs() {
    let (style, paragraph) = (TextStyle::default(), ParagraphStyle::default());
    let one = block("\u{1F680}", &style, &paragraph);
    let window = crate::window::Window {
        scale: 1.0,
        corner: (0.0, 0.0),
        size: (400, 400),
    };
    let ink = |degrees: f32| {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let path = MaskPolyline {
            points: vec![
                [200.0 - 150.0 * cos, 200.0 - 150.0 * sin],
                [200.0 + 150.0 * cos, 200.0 + 150.0 * sin],
            ],
            arc: vec![0.0, 300.0],
            ..MaskPolyline::default()
        };
        let along = Some((&path, 110.0));
        let rgba = crate::window::rasterise(&one, &[], along, [0; 4], &window, false);
        rgba.chunks_exact(4).map(|p| f64::from(p[3])).sum::<f64>()
    };
    let flat = ink(0.0);
    assert!(flat > 0.0);
    for degrees in [10.0, 45.0, 90.0, 135.0, 180.0, 250.0, 320.0] {
        let share = ink(degrees) / flat;
        assert!((share - 1.0).abs() < 0.02, "{degrees} degrees: {share}");
    }
}

#![allow(clippy::unwrap_used)]

use super::frame::most_present;

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 12)
}

#[test]
fn a_frame_gives_its_common_colours_and_a_small_accent_and_skips_what_is_transparent() {
    let mut rgba = Vec::new();
    for i in 0..100_000_u32 {
        let shade = (i % 40) as u8;
        rgba.extend(match i % 100 {
            0 => [230, 30, 40, 255],
            1..=30 => [200 + shade / 8, 200 + shade / 8, 200 + shade / 8, 255],
            31..=60 => [0, 255, 0, 0],
            _ => [20 + shade / 4, 40 + shade / 4, 120 + shade, 255],
        });
    }
    let three = most_present(&rgba, 3);
    assert_eq!(three.len(), 3);
    assert!(three[0][2] > 110 && three[0][0] < 40, "{three:?}");
    assert_eq!(three[1], [230, 30, 40]);
    assert!(near(three[2], [202, 202, 202]), "{three:?}");
    assert_eq!(most_present(&rgba, 3), three);
    assert!(most_present(&rgba, 8)
        .iter()
        .all(|c| !near(*c, [0, 255, 0])));

    let mut browns = Vec::new();
    for i in 0..100_000_u32 {
        let shade = (i % 61) as u8;
        browns.extend(match i % 1000 {
            0 | 1 => [60, 190, 70, 255],
            2..=8 => [240, 240, 240, 255],
            _ => [70 + shade, 45 + shade / 3 * 2, 27 + shade / 3, 255],
        });
    }
    let few = most_present(&browns, 3);
    assert_eq!(few[1..], [[60, 190, 70], [240, 240, 240]], "{few:?}");
    assert!(most_present(&browns, 16).len() < 8);

    let flat = [[255, 136, 0, 255]; 64].concat();
    assert_eq!(most_present(&flat, 5), vec![[255, 136, 0]]);
    assert!(most_present(&[10, 20, 30, 0], 5).is_empty());
}

#[test]
fn a_composition_gives_each_colour_its_shown_elements_use_once() {
    use crate::edits::{base_layer, new_comp_ops, CompSettings};
    use crate::mask::BezierPath;
    use crate::model::{Document, LayerKind, LinearColour};
    use crate::ops::{apply, Op};
    use crate::shape::ShapeItem;

    let mut doc = Document::new();
    let (comp, ops) = new_comp_ops(&doc, CompSettings::default(), None);
    for op in &ops {
        apply(&mut doc, op).unwrap();
    }
    let duration = doc.comp(comp).unwrap().duration.0;
    let red = LinearColour([1.0, 0.0, 0.0, 1.0]);
    let blue = LinearColour([0.0, 0.0, 1.0, 1.0]);
    let green = LinearColour([0.0, 1.0, 0.0, 1.0]);
    let path = BezierPath {
        vertices: Vec::new(),
        closed: true,
    };
    let shape = |fill| ShapeItem::filled("Shape", path.clone(), fill);
    let mut ramp = shape(red);
    ramp.gradient = 1;
    ramp.gradient_colour = Some(crate::shape::colour::still(blue));
    let mut unseen = shape(green);
    unseen.hidden = true;
    let layer = |items: Vec<ShapeItem>| {
        let contents = items
            .into_iter()
            .map(crate::shape::modifier::ShapeEntry::Item)
            .collect();
        base_layer(
            "Shapes".into(),
            LayerKind::Shape { contents },
            duration,
            Default::default(),
        )
    };
    let mut off = layer(vec![shape(green)]);
    off.switches.visible = false;
    for layer in [layer(vec![ramp, unseen, shape(red)]), off] {
        let add = Op::AddLayer {
            comp,
            index: 0,
            layer: Box::new(layer),
        };
        apply(&mut doc, &add).unwrap();
    }
    let bytes: Vec<_> = super::of_composition(&doc, comp, 0.0)
        .iter()
        .map(|colour| colour.map(|v| (v * 255.0).round() as u8))
        .collect();
    assert_eq!(bytes, vec![[255, 0, 0], [0, 0, 255]]);
}

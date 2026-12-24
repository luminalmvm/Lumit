use lumit_core::anim::Property;
use lumit_core::shape::modifier::{ShapeEntry, ShapeGroup};
use lumit_core::shape::primitive::ShapePrimitive;
use lumit_core::shape::ShapeItem;

use crate::{styled, TextBlock};

#[must_use]
pub fn group(block: &TextBlock<'_>) -> Option<ShapeEntry> {
    let boxes = styled::plate::still(block);
    let entries: Vec<ShapeEntry> = boxes
        .into_iter()
        .map(|(r, radius, colour, _)| {
            let [left, top, right, bottom] = r.map(f64::from);
            let number = |v: f64| Property::fixed(v);
            let made = ShapePrimitive {
                kind: 0,
                position_x: number((left + right) * 0.5),
                position_y: number((top + bottom) * 0.5),
                width: number(right - left),
                height: number(bottom - top),
                roundness: number(f64::from(radius)),
                points: number(5.0),
                rotation: Property::zero(),
                outer_radius: Property::zero(),
                inner_radius: Property::zero(),
                outer_roundness: Property::zero(),
                inner_roundness: Property::zero(),
                extra: serde_json::Map::new(),
            };
            let mut item = ShapeItem::filled(NAME, made.path_at(0.0), colour);
            item.primitive = Some(made);
            ShapeEntry::Item(item)
        })
        .collect();
    (!entries.is_empty()).then(|| ShapeEntry::Group(ShapeGroup::new(NAME, entries)))
}

const NAME: &str = "Background";

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use lumit_core::model::LinearColour;
    use lumit_core::text::{ParagraphStyle, TextStyle};

    #[test]
    fn a_background_becomes_a_box_where_it_is_drawn() {
        let style = TextStyle {
            plate_on: true,
            plate: LinearColour([1.0, 0.0, 0.0, 1.0]),
            plate_padding: 12.0,
            ..TextStyle::default()
        };
        let paragraph = ParagraphStyle::default();
        let mut block = TextBlock {
            text: "One\nLonger",
            size: 40.0,
            fill: LinearColour([1.0; 4]),
            style: &style,
            paragraph: &paragraph,
            boxed: false,
        };
        let made = group(&block).expect("a box");
        let (x0, y0, x1, y1) = lumit_core::shape::contents_bounds(&[made], 0.0).unwrap();
        let drawn = crate::rasterise(&block, &[]);
        let red = |i: usize| drawn.rgba[i * 4] > 250 && drawn.rgba[i * 4 + 1] < 5;
        let w = drawn.width as usize;
        let at: Vec<(usize, usize)> = (0..w * drawn.height as usize)
            .filter(|i| red(*i))
            .map(|i| (i % w, i / w))
            .collect();
        let edge = |v: Option<usize>, by: f64| v.unwrap() as f64 + by;
        let seen = [
            edge(at.iter().map(|p| p.0).min(), 0.0),
            edge(at.iter().map(|p| p.1).min(), 0.0),
            edge(at.iter().map(|p| p.0).max(), 1.0),
            edge(at.iter().map(|p| p.1).max(), 1.0),
        ];
        for (got, want) in [x0, y0, x1, y1].into_iter().zip(seen) {
            assert!(
                (got - want).abs() < 1.5,
                "{:?} not {seen:?}",
                [x0, y0, x1, y1]
            );
        }
        block.text = " ";
        let plain = TextStyle::default();
        block.style = &plain;
        assert!(group(&block).is_none());
    }
}

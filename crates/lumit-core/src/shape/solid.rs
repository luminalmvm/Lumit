use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

use super::ends::StrokeEnds;
use super::raster::{runs, Art};
use super::{colour, contents_bounds, modifier, Affine, ShapeEntry};

#[derive(Debug, Clone, PartialEq)]
pub struct Solid {
    pub contours: Vec<Vec<[f64; 2]>>,
    /// Linear, its fill or, with none, its outline.
    pub fill: [f32; 4],
    /// Linear, its outline where it has one as well as a fill.
    pub outline: Option<[f32; 4]>,
}

#[must_use]
pub fn outline_of(
    line: &[[f64; 2]],
    width: f64,
    ends: Option<&StrokeEnds>,
    t: f64,
) -> Vec<Vec<[f64; 2]>> {
    brushed(line, &[], width, ends, t)
}

fn brushed(
    line: &[[f64; 2]],
    pressures: &[f64],
    width: f64,
    ends: Option<&StrokeEnds>,
    t: f64,
) -> Vec<Vec<[f64; 2]>> {
    let round = StrokeEnds::new(super::ends::ROUND, super::ends::ROUND);
    let ends = ends.unwrap_or(&round);
    let none: Vec<Vec<[f64; 2]>> = Vec::new();
    super::ends::outline_polygons(line, pressures, width.max(0.0), ends, t)
        .overlay(&none, OverlayRule::Subject, FillRule::NonZero)
        .into_iter()
        .flatten()
        .collect()
}

/// `contours` with the part of a brush `width` wide that falls outside them, so
/// a stroked fill keeps the silhouette it paints. Cleaned first, so each ring
/// turns the way a brush's own shape does and the two add up rather than cancel.
#[must_use]
pub fn with_stroke(
    contours: &[Vec<[f64; 2]>],
    width: f64,
    ends: Option<&StrokeEnds>,
    t: f64,
) -> Vec<Vec<[f64; 2]>> {
    if width <= 0.0 {
        return contours.to_vec();
    }
    let mut out = cleaned(contours);
    for c in contours {
        let mut ring = c.clone();
        if let (Some(first), true) = (c.first().copied(), c.first() != c.last()) {
            ring.push(first);
        }
        out.extend(outline_of(&ring, width, ends, t));
    }
    out
}

fn cleaned(contours: &[Vec<[f64; 2]>]) -> Vec<Vec<[f64; 2]>> {
    let none: Vec<Vec<[f64; 2]>> = Vec::new();
    let clean = contours
        .to_vec()
        .overlay(&none, OverlayRule::Subject, FillRule::NonZero);
    clean.into_iter().flatten().collect()
}

/// The outlines of `contents` at `t`, in the order they're painted. A run with a fill gives its fill's
/// outline, and one with only an outline gives the shape that outline paints.
/// A run with neither paints nothing, so it gives nothing.
#[must_use]
pub fn solids(contents: &[ShapeEntry], t: f64) -> Vec<Solid> {
    let mut out = Vec::new();
    // The picture's corner is the corner of the art's box.
    let Some((x0, y0, ..)) = contents_bounds(contents, t) else {
        return out;
    };
    let to_box = Affine::translation(-x0, -y0);
    let contents = super::morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    for run in runs(&items) {
        let Some(item) = items.get(run.start).map(|art| art.item) else {
            continue;
        };
        let opacity = (item.opacity.value_at(t).clamp(0.0, 100.0) / 100.0) as f32;
        let Some(art) = Art::at(&items, run, t) else {
            continue;
        };
        let width = item.stroke_width.value_at(t);
        let stroke = item.stroke_shown().map(|c| colour::at(c, t).0);
        let stroke = stroke.filter(|_| width > 0.0);
        let fill = item.fill_shown().map(|c| colour::at(c, t).0);
        let Some(paint) = fill.or(stroke) else {
            continue;
        };
        // Last copy first, so the original paints on top of what it made.
        for (copy, ramp) in modifier::copies_at(art.mods, t).into_iter().rev() {
            let share = opacity * ramp as f32;
            if share <= 0.0 {
                continue;
            }
            let place = copy.then(&to_box);
            let placed = art.placed(&place);
            let mut contours = match fill {
                Some(_) => {
                    let flat: Vec<_> = placed.iter().map(crate::extrude::flattened).collect();
                    match stroke {
                        Some(_) => cleaned(&flat),
                        None => flat,
                    }
                }
                None => Vec::new(),
            };
            if stroke.is_some() {
                for (line, pressures) in art.stroked(&placed, copy.scale(), t) {
                    let line: Vec<[f64; 2]> = line.iter().map(|&(x, y)| [x, y]).collect();
                    let ends = item.stroke_ends.as_deref();
                    let width = width * copy.scale();
                    contours.extend(brushed(&line, &pressures, width, ends, t));
                }
            }
            let mut fill = paint;
            fill[3] *= share;
            out.push(Solid {
                contours,
                fill,
                outline: stroke.filter(|_| item.fill_shown().is_some()),
            });
        }
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::{ShapeItem, Taper};
    use super::*;
    use crate::anim::Property;
    use crate::mask::{BezierPath, Vertex};
    use crate::model::LinearColour;

    fn line(closed: bool) -> ShapeItem {
        let corner = |x: f64, y: f64| Vertex {
            pos: (x, y),
            tan_in: (0.0, 0.0),
            tan_out: (0.0, 0.0),
        };
        let vertices = vec![corner(0.0, 0.0), corner(100.0, 0.0), corner(100.0, 100.0)];
        let red = LinearColour([1.0, 0.0, 0.0, 1.0]);
        let mut item = ShapeItem::filled("Line", BezierPath { vertices, closed }, red);
        item.stroke = Some(colour::still(LinearColour([0.0, 0.0, 1.0, 1.0])));
        item.stroke_width = Property::fixed(20.0);
        item
    }

    fn solid(item: &ShapeItem) -> Vec<Solid> {
        solids(&[ShapeEntry::Item(item.clone())], 0.0)
    }

    fn holds(solid: &Solid, p: [f64; 2]) -> bool {
        let turns: i32 = solid
            .contours
            .iter()
            .map(|ring| {
                let pairs = ring.iter().zip(ring.iter().cycle().skip(1));
                pairs.fold(0, |sum, (a, b)| {
                    let across = (b[0] - a[0]) * (p[1] - a[1]) - (p[0] - a[0]) * (b[1] - a[1]);
                    match (a[1] <= p[1], b[1] <= p[1]) {
                        (true, false) if across > 0.0 => sum + 1,
                        (false, true) if across < 0.0 => sum - 1,
                        _ => sum,
                    }
                })
            })
            .sum();
        turns != 0
    }

    #[test]
    fn a_solid_takes_only_the_paint_that_shows() {
        let mut item = line(true);
        item.fill_hidden = true;
        let made = solid(&item);
        assert_eq!(made.len(), 1);
        assert_eq!(made[0].fill, [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(made[0].outline, None);
        item.fill_hidden = false;
        item.stroke_hidden = true;
        let made = solid(&item);
        assert_eq!(made[0].fill, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(made[0].outline, None);
    }

    #[test]
    fn a_solids_outline_is_the_one_the_flat_shape_paints() {
        let mut item = line(false);
        let filled = solid(&item);
        let corner = [10.0, 10.0];
        assert!(holds(&filled[0], [corner[0] + 60.0, corner[1] + 20.0]));
        assert!(
            !holds(&filled[0], [corner[0] + 46.0, corner[1] + 54.0]),
            "the open side was given an outline"
        );
        item.fill = None;
        let open = solid(&item);
        assert!(holds(&open[0], [corner[0] - 8.0, corner[1]]), "a round end");
        assert!(
            holds(&open[0], [corner[0] + 106.0, corner[1] - 6.0]),
            "a round corner"
        );
        let wide = |s: &Solid| {
            let ys = s
                .contours
                .iter()
                .flatten()
                .filter(|p| p[0] < 30.0)
                .map(|p| p[1]);
            ys.clone().fold(f64::MIN, f64::max) - ys.fold(f64::MAX, f64::min)
        };
        assert!(wide(&open[0]) > 19.0);
        item.taper = Some(Taper {
            start: Property::fixed(100.0),
            end: Property::fixed(100.0),
            start_length: Property::fixed(50.0),
            end_length: Property::fixed(50.0),
            ease: Property::zero(),
            scope: 0,
        });
        let thin = solid(&item);
        assert!(!holds(&thin[0], [corner[0] + 2.0, corner[1] + 8.0]));
    }
}

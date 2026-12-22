use super::coverage::{self, ROWS};
use super::ends::{self, StrokeEnds};
use super::geometry::Affine;
use super::ink::{self, Ink};
use super::modifier::{self, ShapeEntry};
use super::raster::{painter, runs, Art, Ramp};
use super::{colour, gradient, morph};
use crate::mask::scan::contour_rows;
use crate::mask::BezierPath;
use crate::model::LinearColour;

type Box4 = (f64, f64, f64, f64);

pub(super) fn contents<I: Ink<N>, const N: usize>(
    contents: &[ShapeEntry],
    (w, h): (u32, u32),
    (min_x, min_y, max_x, max_y): Box4,
    t: f64,
    (display, project): (bool, u32),
) -> Vec<u8> {
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * N];
    if w == 0 || h == 0 {
        return rgba;
    }
    let sx = f64::from(w) / (max_x - min_x).max(1e-9);
    let sy = f64::from(h) / (max_y - min_y).max(1e-9);
    let clip = coverage::reach((w, h), 0.0);
    let round = StrokeEnds::new(ends::ROUND, ends::ROUND);

    let contents = morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    for run in runs(&items) {
        let Some(item) = items.get(run.start).map(|art| art.item) else {
            continue;
        };
        let opacity = (item.opacity.value_at(t).clamp(0.0, 100.0) / 100.0) as f32;
        if opacity <= 0.0 {
            continue;
        }
        let Some(art) = Art::at_within(&items, run, t, Some(sx.max(sy))) else {
            continue;
        };

        for (copy, ramp) in modifier::copies_at(art.mods, t).into_iter().rev() {
            let opacity = opacity * ramp as f32;
            if opacity <= 0.0 {
                continue;
            }
            let to_box = copy.then(&Affine::translation(-min_x, -min_y));
            let placed = art.placed(&to_box);

            if let Some(fill) = item.fill_shown().map(|c| colour::at(c, t)) {
                let contours: Vec<Vec<(f64, f64)>> = placed
                    .iter()
                    .map(|p| coverage::contour(&closed(p), (sx, sy), clip))
                    .collect();
                let ramp = item.ramp_at(t, &to_box, (sx, sy), (display, project));
                paint::<I, N>(&mut rgba, (w, h), &contours, fill, ramp.as_ref(), opacity);
            }

            let width = item.stroke_width.value_at(t);
            if let (Some(stroke), true) =
                (item.stroke_shown().map(|c| colour::at(c, t)), width > 0.0)
            {
                let ramp = item.stroke_ramp_at(t, &to_box, (sx, sy), (display, project));
                let ramp = ramp.as_ref();
                let pieces = art.stroked(&placed, copy.scale(), t);
                let width = width * copy.scale();
                let chosen = item.stroke_ends.as_deref().filter(|e| !e.is_round());
                let tapered = pieces.iter().any(|(_, pressures)| !pressures.is_empty());
                let (contours, reach) = if chosen.is_some() || tapered {
                    let ends = chosen.unwrap_or(&round);
                    let line = (pieces.as_slice(), width, t);
                    (ends.outlined(line, (sx, sy), clip), ends.reach(t))
                } else {
                    let lines: Vec<Vec<(f64, f64)>> = pieces
                        .into_iter()
                        .map(|(points, _)| points)
                        .filter(|p| p.len() >= 2)
                        .collect();
                    (coverage::outlined(&lines, width, (sx, sy), clip), 1.0)
                };
                let field = ramp.filter(|r| r.along()).map(|_| {
                    let reach = width * sx.max(sy) / 2.0 * reach + 1.5;
                    gradient::Field::measure(&art.lines(&placed), (w, h), (sx, sy), reach)
                });
                let paint = painter::<I, N>(stroke, ramp, field.as_ref(), opacity);
                contour_rows::<N>(&contours, (w, h), true, ROWS, &mut rgba, paint);
            }
        }
    }
    rgba
}

fn closed(p: &BezierPath) -> std::borrow::Cow<'_, BezierPath> {
    if p.closed {
        return std::borrow::Cow::Borrowed(p);
    }
    let mut vertices = p.vertices.clone();
    if let Some(first) = vertices.first_mut() {
        first.tan_in = (0.0, 0.0);
    }
    if let Some(last) = vertices.last_mut() {
        last.tan_out = (0.0, 0.0);
    }
    std::borrow::Cow::Owned(BezierPath {
        vertices,
        closed: true,
    })
}

pub(super) fn paint<I: Ink<N>, const N: usize>(
    rgba: &mut [u8],
    size: (u32, u32),
    contours: &[Vec<(f64, f64)>],
    colour: LinearColour,
    ramp: Option<&Ramp>,
    opacity: f32,
) {
    let paint = painter::<I, N>(colour, ramp, None, opacity);
    contour_rows::<N>(contours, size, true, ROWS, rgba, paint);
}

pub(super) fn deep(contents: &[ShapeEntry], t: f64) -> bool {
    let contents = morph::resolved(contents, t);
    modifier::lowered(&contents).iter().any(|art| {
        let item = art.item;
        let opacity = (item.opacity.value_at(t).clamp(0.0, 100.0) / 100.0) as f32;
        let faint = |c| ink::needs_depth(colour::at(c, t), opacity);
        let stroked = item.stroke_width.value_at(t) > 0.0;
        opacity > 0.0
            && (item
                .fill_shown()
                .is_some_and(|c| item.gradient != 0 || faint(c))
                || item.stroke_shown().filter(|_| stroked).is_some_and(|c| {
                    faint(c) || item.stroke_gradient.as_ref().is_some_and(|g| g.kind != 0)
                }))
    })
}

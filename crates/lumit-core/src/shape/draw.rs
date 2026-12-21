use super::coverage::{self, ROWS};
use super::geometry::Affine;
use super::ink::{self, Ink, Shade};
use super::modifier::{self, ShapeEntry};
use super::raster::{runs, Art, Pressed, Ramp};
use super::{colour, gradient, morph, ShapeItem};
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
                let outline_ramp = item.stroke_ramp_at(t, &to_box, (sx, sy), (display, project));
                let pieces = art.stroked(&placed, copy.scale(), t);
                let width = width * copy.scale();
                if pieces.iter().any(|(_, pressures)| !pressures.is_empty()) {
                    let along = || art.lines(&placed);
                    let at = (item, stroke, opacity);
                    brushed::<I, N>(
                        &mut rgba,
                        (w, h),
                        (sx, sy),
                        at,
                        (pieces, width),
                        outline_ramp,
                        along,
                    );
                    continue;
                }
                let lines: Vec<Vec<(f64, f64)>> = pieces
                    .into_iter()
                    .map(|(points, _)| points)
                    .filter(|p| p.len() >= 2)
                    .collect();
                let contours = coverage::outlined(&lines, width, (sx, sy), clip);
                match outline_ramp {
                    None => {
                        paint::<I, N>(&mut rgba, (w, h), &contours, stroke, None, opacity);
                    }
                    Some(outline_ramp) => {
                        let lines = if outline_ramp.along() {
                            art.lines(&placed)
                        } else {
                            Vec::new()
                        };
                        let reach = width * sx.max(sy) / 2.0;
                        gradient::ramped_outline::<I, N>(
                            &mut rgba,
                            (w, h),
                            &contours,
                            (&outline_ramp, &lines),
                            (sx, sy, reach),
                            opacity,
                        );
                    }
                }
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
    let [r, g, b, alpha] = ink::shade(colour);
    let flat = I::colour([r, g, b]);
    contour_rows::<N>(contours, size, true, ROWS, rgba, |dst, y, x, row| {
        let pixels = dst.chunks_exact_mut(N).zip(row);
        if let Some(ramp) = ramp {
            for (i, (px, &c)) in pixels.enumerate() {
                if c != 0 {
                    let (colour, alpha) = ramp.at((x + i) as f64 + 0.5, y as f64 + 0.5);
                    I::over(
                        px,
                        I::colour(colour),
                        (f32::from(c) / 255.0) * opacity * alpha,
                    );
                }
            }
        } else {
            for (px, &c) in pixels {
                if c != 0 {
                    I::over(px, flat, (f32::from(c) / 255.0) * opacity * alpha);
                }
            }
        }
    });
}

fn brushed<I: Ink<N>, const N: usize>(
    rgba: &mut [u8],
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
    (item, stroke, opacity): (&ShapeItem, LinearColour, f32),
    (pieces, width): (Vec<Pressed>, f64),
    outline_ramp: Option<Ramp>,
    along: impl FnOnce() -> Vec<Vec<(f64, f64)>>,
) {
    let flat: Shade = ink::shade(stroke);
    let brushes: Vec<crate::paint::PaintStroke> = pieces
        .into_iter()
        .filter(|(p, _)| p.len() >= 2)
        .map(|(points, pressures)| crate::paint::PaintStroke {
            id: item.id,
            name: item.name.clone(),
            points,
            pressures,
            colour: LinearColour([1.0; 4]),
            width,
            hardness: 1.0,
            shape: crate::paint::BrushShape::Round,
            opacity: f64::from(opacity) * 100.0,
            start: crate::anim::Property::zero(),
            end: crate::anim::Property::fixed(100.0),
            mode: crate::paint::PaintMode::Paint,
            blend: crate::model::BlendMode::Normal,
            clone_offset: (0.0, 0.0),
            extra: serde_json::Map::new(),
        })
        .collect();
    let natural = (f64::from(w) / sx, f64::from(h) / sy);
    let lines = match &outline_ramp {
        Some(ramp) if ramp.along() => along(),
        _ => Vec::new(),
    };
    gradient::paint_brushed::<I, N>(
        rgba,
        (w, h),
        natural,
        &brushes,
        flat,
        outline_ramp.as_ref().map(|ramp| (ramp, lines.as_slice())),
        (sx, sy, width * sx.max(sy) / 2.0),
    );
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

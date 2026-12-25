use super::coverage;
use super::geometry::Affine;
use super::modifier::{self, ShapeEntry};
use super::raster::{runs, Art, Pressed, Ramp};
use super::{colour, gradient, morph, ShapeItem};
use crate::mask::BezierPath;
use crate::model::LinearColour;
use crate::pixels::over;

type Box4 = (f64, f64, f64, f64);

pub(super) fn contents(
    contents: &[ShapeEntry],
    (w, h): (u32, u32),
    (min_x, min_y, max_x, max_y): Box4,
    t: f64,
    (display, project): (bool, u32),
    target: &mut super::surface::Surface,
) {
    if w == 0 || h == 0 {
        return;
    }
    let sx = f64::from(w) / (max_x - min_x).max(1e-9);
    let sy = f64::from(h) / (max_y - min_y).max(1e-9);
    let clip = coverage::reach((w, h), 0.0);

    let contents = morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    let mut strokes = crate::paint::StrokeBuffer::default();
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

        let fill_table = std::cell::OnceCell::new();
        let stroke_table = std::cell::OnceCell::new();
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
                let ramp = item.ramp_at(t, &to_box, (sx, sy), (display, project), &fill_table);
                paint(target, (w, h), &contours, fill, ramp.as_ref(), opacity);
            }

            let width = item.stroke_width.value_at(t);
            if let (Some(stroke), true) =
                (item.stroke_shown().map(|c| colour::at(c, t)), width > 0.0)
            {
                let outline_ramp =
                    item.stroke_ramp_at(t, &to_box, (sx, sy), (display, project), &stroke_table);
                let pieces = art.stroked(&placed, copy.scale(), t);
                let width = width * copy.scale();
                if pieces.iter().any(|(_, pressures)| !pressures.is_empty()) {
                    let along = || art.lines(&placed);
                    let at = (item, stroke, opacity);
                    brushed(
                        (target, &mut strokes),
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
                    None => paint(target, (w, h), &contours, stroke, None, opacity),
                    Some(outline_ramp) => {
                        let lines = if outline_ramp.along() {
                            art.lines(&placed)
                        } else {
                            Vec::new()
                        };
                        let reach = width * sx.max(sy) / 2.0;
                        gradient::ramped_outline(
                            target.bytes(w, h),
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

fn paint(
    target: &mut super::surface::Surface,
    size: (u32, u32),
    contours: &[Vec<(f64, f64)>],
    colour: LinearColour,
    ramp: Option<&Ramp>,
    opacity: f32,
) {
    let solid = crate::pixels::solid_rgba(colour);
    let opaque = (ramp.is_none() && solid[3] == 255 && opacity == 1.0).then_some(solid);
    target.fill(contours, size, opaque, |px, x, y, c| {
        let [r, g, b, a] = ramp.map_or(solid, |ramp| ramp.at(x as f64 + 0.5, y as f64 + 0.5));
        if c == 255 && opacity == 1.0 && a != 0 && (a == 255 || px[3] == 0) {
            px.copy_from_slice(&[r, g, b, a]);
        } else {
            over(
                px,
                [r, g, b],
                f32::from(c) / 255.0 * opacity * (f32::from(a) / 255.0),
            );
        }
    });
}

fn brushed(
    (target, strokes): (
        &mut super::surface::Surface,
        &mut crate::paint::StrokeBuffer,
    ),
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
    (item, stroke, opacity): (&ShapeItem, LinearColour, f32),
    (pieces, width): (Vec<Pressed>, f64),
    outline_ramp: Option<Ramp>,
    along: impl FnOnce() -> Vec<Vec<(f64, f64)>>,
) {
    let stroke = match outline_ramp {
        Some(_) => LinearColour([1.0; 4]),
        None => stroke,
    };
    let brushes: Vec<crate::paint::PaintStroke> = pieces
        .into_iter()
        .filter(|(p, _)| p.len() >= 2)
        .map(|(points, pressures)| crate::paint::PaintStroke {
            id: item.id,
            name: item.name.clone(),
            points,
            pressures,
            colour: stroke,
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
    match outline_ramp {
        None => target.stroke(strokes, (w, h), natural, &brushes),
        Some(outline_ramp) => {
            let lines = if outline_ramp.along() {
                along()
            } else {
                Vec::new()
            };
            let reach = width * sx.max(sy) / 2.0;
            gradient::paint_ramped(
                target.bytes(w, h),
                (w, h),
                natural,
                &brushes,
                &outline_ramp,
                &lines,
                (sx, sy, reach),
            );
        }
    }
}

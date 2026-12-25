//! A layer's artwork as paths rather than pixels, for making shape layers
//! from it.
//!
//! The page is walked by the same PDF reader that draws it, with a device
//! that keeps each path it is asked to paint instead of painting it. Clipping
//! masks, placed pictures and live text are left out.

use std::path::Path;

use hayro::hayro_interpret::encode::EncodedShadingType;
use hayro::hayro_interpret::font::GlyphRun;
use hayro::hayro_interpret::gradient::SvgGradientKind;
use hayro::hayro_interpret::pattern::Pattern;
use hayro::hayro_interpret::util::TransformExt;
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, FillRule, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, Paint, SoftMask, StrokeProps,
};
use hayro::kurbo::{Affine, BezPath, Cap, Join, PathEl, Point, Rect, Shape, Vec2};

use super::pieces::{hold, looked, objects, pick, Held, Told};
use super::{bad, guarded, page, picked, sublayers, AiArtboard, AiPart, Pdf};
use crate::MediaError;

/// The most points a layer's paths may hold. A detailed logo is a few
/// thousand.
pub const MAX_POINTS: usize = 1 << 20;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiPath {
    pub contours: Vec<AiContour>,
    /// sRGB and alpha, from 0 to 255. `None` paints nothing.
    pub fill: Option<[u8; 4]>,
    pub stroke: Option<[u8; 4]>,
    #[serde(default)]
    pub line: AiLine,
    #[serde(default)]
    pub even_odd: bool,
    #[serde(default)]
    pub gradient: Option<AiGradient>,
    #[serde(default)]
    pub owner: Option<u32>,
    #[serde(default)]
    pub blend: String,
}

/// How a stroke is drawn, lengths in pixels.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiLine {
    pub width: f64,
    pub cap: AiCap,
    pub join: AiJoin,
    pub mitre_limit: f64,
    pub dashes: Vec<f64>,
    pub dash_offset: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AiCap {
    #[default]
    Butt,
    Round,
    Square,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum AiJoin {
    #[default]
    Mitre,
    Round,
    Bevel,
}

impl AiLine {
    fn new(stroke: &StrokeProps, scale: f64) -> Self {
        let dashes: Vec<f64> = (stroke.dash_array.iter())
            .map(|d| f64::from(*d) * scale)
            .collect();
        Self {
            width: f64::from(stroke.line_width) * scale,
            cap: match stroke.line_cap {
                Cap::Butt => AiCap::Butt,
                Cap::Round => AiCap::Round,
                Cap::Square => AiCap::Square,
            },
            join: match stroke.line_join {
                Join::Miter => AiJoin::Mitre,
                Join::Round => AiJoin::Round,
                Join::Bevel => AiJoin::Bevel,
            },
            mitre_limit: f64::from(stroke.miter_limit),
            dashes: if dashes.iter().sum::<f64>() > 0.0 {
                dashes
            } else {
                Vec::new()
            },
            dash_offset: f64::from(stroke.dash_offset) * scale,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiGradient {
    pub radial: bool,
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub highlight: f64,
    pub stops: Vec<(f64, [u8; 4])>,
}

/// One run of a path, in the artboard's pixels from its top left. Each point
/// is its position, then its handles in and out, measured from it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AiContour {
    pub closed: bool,
    pub points: Vec<[f64; 6]>,
}

pub(super) fn paths(
    bytes: Vec<u8>,
    artboard: u32,
    index: Option<u32>,
    run: Option<AiPart>,
) -> Result<Vec<AiPath>, MediaError> {
    let (pdf, doc) = picked(bytes, artboard, index, run)?;
    walked(&pdf, artboard, &doc, None)
}

pub(super) fn objects_held(
    held: &mut Option<Held>,
    path: &Path,
    artboard: u32,
    index: u32,
) -> Result<Vec<AiPath>, MediaError> {
    let held = hold(held, path)?;
    guarded(|| {
        let (pdf, doc, agreed) = looked(held, artboard)?;
        let whole = page(pdf, artboard)?;
        let keep = usize::try_from(index).ok();
        let told = keep.and_then(|keep| objects(whole, doc, agreed, keep));
        let picked = pick(pdf, artboard, doc, &mut [None, None], Some(index), None)?;
        walked(picked.as_ref().unwrap_or(pdf), artboard, doc, told)
    })
}

fn walked(
    pdf: &Pdf,
    artboard: u32,
    doc: &AiArtboard,
    held: Option<Told>,
) -> Result<Vec<AiPath>, MediaError> {
    let page = page(pdf, artboard)?;
    // The same fit the picture is drawn with, so the paths land on it.
    let (wide, high) = page.render_dimensions();
    let fit = Affine::scale_non_uniform(
        f64::from(doc.width) / f64::from(wide).max(1.0),
        f64::from(doc.height) / f64::from(high).max(1.0),
    );
    let cache = InterpreterCache::new();
    let mut context = Context::new(
        fit * page.initial_transform(true).to_kurbo(),
        Rect::new(0.0, 0.0, f64::from(doc.width), f64::from(doc.height)),
        &cache,
        page.xref(),
        InterpreterSettings::default(),
    );
    let mut kept = Kept {
        to_page: (fit * page.initial_transform(true).to_kurbo()).inverse(),
        ..Kept::default()
    };
    interpret_page(page, &mut context, &mut kept);
    if kept.points > MAX_POINTS {
        return Err(bad("the layer holds too many points"));
    }
    if let Some((b, owners, blends)) = held {
        told(&mut kept.paths, &kept.starts, &b, &owners, &blends);
    }
    for path in kept.paths.iter_mut().filter(|p| p.fill.is_some()) {
        if path.stroke.is_none() || path.contours.len() > 1 {
            path.contours.iter_mut().for_each(close);
            path.contours.retain(|c| c.points.len() >= 2);
        }
    }
    Ok(kept.paths)
}

fn told(
    paths: &mut [AiPath],
    starts: &[Option<Point>],
    b: &[Option<Point>],
    owners: &[Option<u32>],
    blends: &[String],
) {
    let mut on: Vec<Option<usize>> = vec![None; paths.len()];
    for (k, j) in sublayers::align(starts, b) {
        if let Some(slot) = on.get_mut(k) {
            *slot = Some(j);
        }
    }
    let mut last = on.iter().flatten().next().copied();
    for (path, j) in paths.iter_mut().zip(on) {
        last = j.or(last);
        if let Some(j) = last {
            path.owner = owners.get(j).copied().flatten();
            path.blend = blends.get(j).cloned().unwrap_or_default();
        }
    }
}

#[derive(Default)]
struct Kept {
    paths: Vec<AiPath>,
    starts: Vec<Option<Point>>,
    to_page: Affine,
    last: Option<BezPath>,
    points: usize,
}

impl<'a> Device<'a> for Kept {
    fn draw_path(&mut self, path: &BezPath, props: DrawProps<'a>, mode: &DrawMode) {
        if self.points > MAX_POINTS {
            return;
        }
        let placed = props.transform * path.clone();
        let gradient = match (&props.paint, mode) {
            (Paint::Pattern(pattern), DrawMode::Fill(_) | DrawMode::FillAndStroke(..)) => {
                gradient(pattern, &placed)
            }
            _ => None,
        };
        let colour = match (&props.paint, &gradient) {
            (Paint::Color(colour), _) => colour.to_rgba().to_rgba8(),
            (_, Some(gradient)) => gradient.stops.first().map_or([128; 4], |s| s.1),
            (Paint::Pattern(_), None) => [128, 128, 128, 255],
        };
        let line = |s| AiLine::new(s, props.transform.determinant().abs().sqrt());
        // A path both filled and outlined arrives twice, the fill first, so
        // the outline joins the fill it follows.
        if let DrawMode::Stroke(stroke) = mode {
            let last = self.paths.last_mut().filter(|p| p.stroke.is_none());
            if let (Some(last), true) = (last, self.last.as_ref() == Some(&placed)) {
                last.stroke = Some(colour);
                last.line = line(stroke);
                return;
            }
        }
        let (fill, stroke, line) = match mode {
            DrawMode::Fill(_) => (Some(colour), None, AiLine::default()),
            DrawMode::Stroke(s) => (None, Some(colour), line(s)),
            DrawMode::FillAndStroke(_, s) => (Some(colour), Some(colour), line(s)),
            DrawMode::Invisible => return,
        };
        let even_odd = matches!(
            mode,
            DrawMode::Fill(FillRule::EvenOdd) | DrawMode::FillAndStroke(FillRule::EvenOdd, _)
        );
        let contours = contours(&placed);
        self.points += contours.iter().map(|c| c.points.len()).sum::<usize>();
        self.paths.push(AiPath {
            contours,
            fill,
            stroke,
            line,
            even_odd,
            gradient,
            owner: None,
            blend: String::new(),
        });
        let start = placed.elements().iter().find_map(|e| match e {
            PathEl::MoveTo(p) => Some(self.to_page * *p),
            _ => None,
        });
        self.starts.push(start);
        self.last = Some(placed);
    }
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, _: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

fn gradient(pattern: &Pattern<'_>, placed: &BezPath) -> Option<AiGradient> {
    let Pattern::Shading(shading) = pattern else {
        return None;
    };
    let encoded = shading.encode();
    let EncodedShadingType::RadialAxial(ramp) = &encoded.shading_type else {
        return None;
    };
    let svg = ramp.as_svg_gradient(&encoded, placed.bounding_box(), 1.0 / 255.0)?;
    let to = svg.transform;
    let (radial, start, end, highlight, inner) = match svg.kind {
        SvgGradientKind::Linear { start, end } => (false, to * start, to * end, 0.0, 0.0),
        SvgGradientKind::Radial {
            start_center,
            start_radius,
            end_center,
            end_radius,
        } => {
            let radius = f64::from(end_radius) * to.determinant().abs().sqrt();
            let (focal, centre) = (to * start_center, to * end_center);
            let off = focal - centre;
            let length = off.hypot();
            let towards = if length > 1e-9 {
                off / length
            } else {
                Vec2::new(1.0, 0.0)
            };
            let ratio = start_radius / end_radius;
            let inner = if ratio.is_nan() {
                0.0
            } else {
                ratio.clamp(0.0, 1.0)
            };
            let highlight = (length / radius.max(1e-9)).min(0.99);
            (true, centre, centre + towards * radius, highlight, inner)
        }
    };
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut stops: Vec<(f64, [u8; 4])> = svg
        .stops
        .iter()
        .filter(|s| s.offset.is_finite())
        .map(|s| {
            let at = inner + s.offset * (1.0 - inner);
            (f64::from(at.clamp(0.0, 1.0)), s.color.map(byte))
        })
        .collect();
    let most = 18 - usize::from(inner > 0.0);
    if stops.len() > most {
        let last = stops.len() - 1;
        stops = (0..most).map(|i| stops[i * last / (most - 1)]).collect();
    }
    if let Some(&(_, c)) = stops.first().filter(|s| s.0 > 0.0) {
        stops.insert(0, (0.0, c));
    }
    let finite = [start.x, start.y, end.x, end.y]
        .iter()
        .all(|v| v.is_finite());
    (finite && !stops.is_empty()).then_some(AiGradient {
        radial,
        start: [start.x, start.y],
        end: [end.x, end.y],
        highlight,
        stops,
    })
}

/// `path`'s runs as points with handles.
fn contours(path: &BezPath) -> Vec<AiContour> {
    let mut out = Vec::new();
    let mut points: Vec<[f64; 6]> = Vec::new();
    let (mut start, mut last) = (Point::ZERO, Point::ZERO);
    let curve = |points: &mut Vec<[f64; 6]>, from: Point, c1: Point, c2: Point, to: Point| {
        if let Some(previous) = points.last_mut() {
            previous[4] = c1.x - from.x;
            previous[5] = c1.y - from.y;
        }
        points.push([to.x, to.y, c2.x - to.x, c2.y - to.y, 0.0, 0.0]);
    };
    for element in path.elements() {
        match *element {
            PathEl::MoveTo(p) => {
                end(&mut points, false, &mut out);
                points.push([p.x, p.y, 0.0, 0.0, 0.0, 0.0]);
                (start, last) = (p, p);
            }
            PathEl::LineTo(p) => {
                points.push([p.x, p.y, 0.0, 0.0, 0.0, 0.0]);
                last = p;
            }
            // A quadratic is the cubic with its handles two thirds of the way
            // to the one control point.
            PathEl::QuadTo(c, p) => {
                let (c1, c2) = (last + (c - last) * (2.0 / 3.0), p + (c - p) * (2.0 / 3.0));
                curve(&mut points, last, c1, c2, p);
                last = p;
            }
            PathEl::CurveTo(c1, c2, p) => {
                curve(&mut points, last, c1, c2, p);
                last = p;
            }
            PathEl::ClosePath => {
                end(&mut points, true, &mut out);
                last = start;
            }
        }
    }
    end(&mut points, false, &mut out);
    out
}

/// Finish the run in `points`. A closed run that ends back on its first point
/// loses that last point, and its handle in moves onto the first.
fn end(points: &mut Vec<[f64; 6]>, closed: bool, out: &mut Vec<AiContour>) {
    let mut contour = AiContour {
        closed: false,
        points: std::mem::take(points),
    };
    if closed {
        close(&mut contour);
    }
    if contour.points.len() >= 2 {
        out.push(contour);
    }
}

fn close(contour: &mut AiContour) {
    let points = &mut contour.points;
    if !contour.closed && points.len() >= 2 {
        let (first, last) = (points[0], points[points.len() - 1]);
        if (first[0] - last[0]).abs() < 1e-6 && (first[1] - last[1]).abs() < 1e-6 {
            points.pop();
            points[0][2] = last[2];
            points[0][3] = last[3];
        }
    }
    contour.closed = true;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::fixture::{document, Layer};
    use super::*;

    #[test]
    fn a_layer_reads_as_its_own_paths() {
        let layers = [
            Layer::solid("Back", [0, 0, 6, 8], [255, 0, 0]),
            Layer::solid("Square", [1, 2, 3, 6], [0, 0, 255]),
        ];
        let paths = paths(document(8, 6, &layers), 0, Some(1), None).unwrap();
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].fill, Some([0, 0, 255, 255]));
        let run = &paths[0].contours[0];
        assert!(run.closed);
        let mut corners: Vec<(i64, i64)> = run
            .points
            .iter()
            .map(|p| (p[0].round() as i64, p[1].round() as i64))
            .collect();
        corners.sort_unstable();
        assert_eq!(corners, [(2, 1), (2, 3), (6, 1), (6, 3)]);
    }

    #[test]
    fn an_open_path_with_a_fill_and_a_stroke_stays_open() {
        let file = document(8, 6, &[Layer::solid("Back", [0, 0, 6, 8], [1, 1, 1])]);
        let at = |what: &[u8]| file.windows(what.len()).position(|w| w == what).unwrap();
        let (from, to) = (at(b"BDC\n") + 4, at(b"\nEMC"));
        let drawn = |path: &str| {
            let mut file = file.clone();
            let padded = format!("{path:<0$}", to - from);
            assert_eq!(padded.len(), to - from, "it fits");
            file[from..to].copy_from_slice(padded.as_bytes());
            let paths = paths(file, 0, Some(0), None).unwrap();
            (paths[0].stroke.is_some(), paths[0].contours[0].closed)
        };
        assert_eq!(drawn("1 1 m 5 1 l 5 4 l B"), (true, false));
        assert_eq!(drawn("1 1 m 5 1 l 5 4 l b"), (true, true));
        assert_eq!(drawn("1 1 m 5 1 l 5 4 l f"), (false, true));
    }

    #[test]
    fn a_stroke_keeps_its_ends_corners_and_dashes() {
        let mut file = document(8, 6, &[Layer::solid("Back", [0, 0, 6, 8], [1, 1, 1])]);
        let find = |file: &[u8], what: &[u8]| {
            let mut windows = file.windows(what.len());
            windows.position(|w| w == what).unwrap()
        };
        let grey = 1.0 / 255.0;
        let colour = format!("{grey} {grey} {grey} rg");
        let at = find(&file, colour.as_bytes());
        let stroke = format!("{:<1$}", "2 w 1 J 2 j [3 1] 2 d", colour.len());
        file[at..at + stroke.len()].copy_from_slice(stroke.as_bytes());
        let fill = at + find(&file[at..], b"\nf\n") + 1;
        file[fill] = b'S';
        let paths = paths(file, 0, Some(0), None).unwrap();
        let line = AiLine {
            width: 2.0,
            cap: AiCap::Round,
            join: AiJoin::Bevel,
            mitre_limit: paths[0].line.mitre_limit,
            dashes: vec![3.0, 1.0],
            dash_offset: 2.0,
        };
        assert_eq!(paths[0].line, line);
    }
}

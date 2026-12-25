use lumit_core::anim::Property;
use lumit_core::mask::{BezierPath, Vertex};
use lumit_core::model::LinearColour;
use lumit_core::shape::geometry::{flatten_path, Affine};
use lumit_core::shape::modifier::{ShapeEntry, ShapeGroup};
use lumit_core::shape::ShapeItem;
use lumit_import::report::ItemPath;
use usvg::tiny_skia_path::PathSegment;
use uuid::Uuid;

use super::paint::{paint_fill, paint_stroke};
use super::Sx;
use crate::import::paints::winding;
use crate::import::shapes;
use crate::LottieError;

pub(super) fn affine(t: usvg::Transform) -> Affine {
    Affine([
        f64::from(t.sx),
        f64::from(t.ky),
        f64::from(t.kx),
        f64::from(t.sy),
        f64::from(t.tx),
        f64::from(t.ty),
    ])
}

pub(super) fn contours(data: &usvg::tiny_skia_path::Path, m: &Affine) -> Vec<BezierPath> {
    let at = |p: usvg::tiny_skia_path::Point| m.apply((f64::from(p.x), f64::from(p.y)));
    let mut out = Vec::new();
    let mut current: Vec<Vertex> = Vec::new();
    let finish = |current: &mut Vec<Vertex>, closed: bool, out: &mut Vec<BezierPath>| {
        let mut vertices = std::mem::take(current);
        if closed && vertices.len() > 2 {
            if let (Some(first), Some(last)) = (vertices.first(), vertices.last()) {
                if (first.pos.0 - last.pos.0).abs() < 1e-6
                    && (first.pos.1 - last.pos.1).abs() < 1e-6
                {
                    let tan_in = last.tan_in;
                    vertices.pop();
                    if let Some(first) = vertices.first_mut() {
                        first.tan_in = tan_in;
                    }
                }
            }
        }
        if vertices.len() > 1 {
            out.push(BezierPath { vertices, closed });
        }
    };
    let corner = |pos: (f64, f64)| Vertex {
        pos,
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    for segment in data.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                finish(&mut current, false, &mut out);
                current.push(corner(at(p)));
            }
            PathSegment::LineTo(p) => current.push(corner(at(p))),
            PathSegment::QuadTo(c, p) => {
                let from = current.last().map_or((0.0, 0.0), |v| v.pos);
                let (c, to) = (at(c), at(p));
                let c1 = (
                    from.0 + (c.0 - from.0) * 2.0 / 3.0,
                    from.1 + (c.1 - from.1) * 2.0 / 3.0,
                );
                let c2 = (
                    to.0 + (c.0 - to.0) * 2.0 / 3.0,
                    to.1 + (c.1 - to.1) * 2.0 / 3.0,
                );
                cubic(&mut current, c1, c2, to);
            }
            PathSegment::CubicTo(c1, c2, p) => cubic(&mut current, at(c1), at(c2), at(p)),
            PathSegment::Close => finish(&mut current, true, &mut out),
        }
    }
    finish(&mut current, false, &mut out);
    out
}

fn cubic(current: &mut Vec<Vertex>, c1: (f64, f64), c2: (f64, f64), to: (f64, f64)) {
    if let Some(last) = current.last_mut() {
        last.tan_out = (c1.0 - last.pos.0, c1.1 - last.pos.1);
    }
    current.push(Vertex {
        pos: to,
        tan_in: (c2.0 - to.0, c2.1 - to.1),
        tan_out: (0.0, 0.0),
    });
}

pub(super) fn path_entries(
    cx: &mut Sx,
    place: &ItemPath,
    p: &usvg::Path,
    fade: f64,
    clips: &[BezierPath],
    out: &mut Vec<ShapeEntry>,
) -> Result<(), LottieError> {
    let name = cx.name(p.id(), String::from("Path"));
    let mut shapes = path_shapes(cx, place, p, fade, clips)?;
    match shapes.as_mut_slice() {
        [] => {}
        [one] if one.len() == 1 => out.append(one),
        [one] => out.push(ShapeEntry::Group(ShapeGroup::new(
            name,
            std::mem::take(one),
        ))),
        _ => {
            let count = shapes.len();
            let inner = shapes
                .into_iter()
                .enumerate()
                .flat_map(|(n, shape)| {
                    if shape.len() == 1 {
                        shape
                    } else {
                        let label = shape_label(&name, n, count);
                        vec![ShapeEntry::Group(ShapeGroup::new(label, shape))]
                    }
                })
                .collect();
            out.push(ShapeEntry::Group(ShapeGroup::new(name, inner)));
        }
    }
    Ok(())
}

pub(super) fn shape_label(name: &str, n: usize, count: usize) -> String {
    if count > 1 {
        format!("{name} {}", n + 1)
    } else {
        name.to_owned()
    }
}

pub(super) fn path_shapes(
    cx: &mut Sx,
    place: &ItemPath,
    p: &usvg::Path,
    fade: f64,
    clips: &[BezierPath],
) -> Result<Vec<Vec<ShapeEntry>>, LottieError> {
    if !p.is_visible() {
        return Ok(Vec::new());
    }
    let m = affine(p.abs_transform());
    let pieces = contours(p.data(), &m);
    cx.budget.take_items(pieces.len() as u64)?;
    if pieces.is_empty() {
        return Ok(Vec::new());
    }
    let name = cx.name(p.id(), String::from("Path"));
    let blank = ShapeItem {
        fill: None,
        ..ShapeItem::filled(
            name.clone(),
            BezierPath {
                vertices: Vec::new(),
                closed: true,
            },
            LinearColour::BLACK,
        )
    };

    let fill = match p.fill() {
        Some(f) => {
            let mut item = blank.clone();
            if paint_fill(cx, place, f.paint(), &m, &mut item) {
                item.opacity = Property::fixed(f64::from(f.opacity().get()) * fade * 100.0);
                Some((item, f.rule() == usvg::FillRule::EvenOdd))
            } else {
                None
            }
        }
        None => None,
    };
    let stroke = match p.stroke() {
        Some(s) => {
            let mut item = blank.clone();
            if paint_stroke(cx, place, s, &m, &mut item) {
                if let Some(length) = cx.lengths.get(p.id()) {
                    let share = drawn_length(p.data()) / length;
                    for dash in item.dashes.iter_mut().chain([&mut item.dash_offset]) {
                        shapes::affine(dash, share, 0.0);
                    }
                }
                item.opacity = Property::fixed(f64::from(s.opacity().get()) * fade * 100.0);
                Some(item)
            } else {
                None
            }
        }
        None => None,
    };
    if stroke.is_some() && !clips.is_empty() {
        cx.approximated(place, "Clip path");
    }
    let stroke_first = p.paint_order() == usvg::PaintOrder::StrokeAndFill;

    let even_odd = fill.as_ref().is_some_and(|(_, eo)| *eo);
    let vertices: usize = pieces.iter().map(|piece| piece.vertices.len()).sum();
    let pairs = (pieces.len() as u64).saturating_mul(vertices as u64);
    let groups = match cx.budget.take_work(pairs) {
        Ok(()) => clusters(&pieces, even_odd),
        Err(_) => vec![(0..pieces.len()).collect()],
    };
    let count = groups.len();
    let clip_points = clips.iter().map(|c| c.vertices.len()).sum::<usize>() as u64;
    cx.budget
        .take_work(clip_points.saturating_mul(count as u64))?;
    let mut shapes = Vec::with_capacity(count);
    for (n, group) in groups.into_iter().enumerate() {
        let label = shape_label(&name, n, count);
        let pieces: Vec<&BezierPath> = group.iter().filter_map(|&i| pieces.get(i)).collect();
        shapes.push(shape(&fill, &stroke, &pieces, clips, stroke_first, &label));
    }
    Ok(shapes)
}

fn drawn_length(data: &usvg::tiny_skia_path::Path) -> f64 {
    contours(data, &Affine::IDENTITY)
        .iter()
        .flat_map(|contour| {
            let points = flatten_path(contour);
            let steps: Vec<f64> = points
                .windows(2)
                .filter_map(|w| {
                    let [a, b] = w else { return None };
                    Some((b.0 - a.0).hypot(b.1 - a.1))
                })
                .collect();
            steps
        })
        .sum()
}

fn shape(
    fill: &Option<(ShapeItem, bool)>,
    stroke: &Option<ShapeItem>,
    pieces: &[&BezierPath],
    clips: &[BezierPath],
    stroke_first: bool,
    name: &str,
) -> Vec<ShapeEntry> {
    let named = |item: &ShapeItem, path: &BezierPath| {
        let mut item = item.clone();
        item.id = Uuid::now_v7();
        item.name = name.to_owned();
        item.path = path.clone();
        item
    };
    if let (Some((f, _)), Some(s), [piece], [], false) = (fill, stroke, pieces, clips, stroke_first)
    {
        if f.opacity == s.opacity {
            let mut item = named(f, piece);
            item.stroke = s.stroke.clone();
            item.stroke_width = s.stroke_width.clone();
            item.dashes = s.dashes.clone();
            item.dash_offset = s.dash_offset.clone();
            item.stroke_gradient = s.stroke_gradient.clone();
            item.stroke_ends = s.stroke_ends.clone();
            return vec![ShapeEntry::Item(item)];
        }
    }

    let mut fills = Vec::new();
    if let Some((f, even_odd)) = fill {
        let mut order: Vec<&BezierPath> = pieces.to_vec();
        order.sort_by(|a, b| winding(b).abs().total_cmp(&winding(a).abs()));
        let first = order.first().map_or(0.0, |p| winding(p));
        for (n, piece) in order.into_iter().enumerate() {
            let mut item = named(f, piece);
            item.combine = match n {
                0 => 0,
                _ if *even_odd => 4,
                _ if winding(piece) * first >= 0.0 => 1,
                _ => 2,
            };
            fills.push(ShapeEntry::Item(item));
        }
        for clip in clips {
            let mut cut = named(f, clip);
            cut.name = String::from("Clip path");
            cut.combine = 3;
            fills.push(ShapeEntry::Item(cut));
        }
    }
    let mut strokes: Vec<ShapeEntry> = match stroke {
        Some(s) => pieces
            .iter()
            .map(|piece| ShapeEntry::Item(named(s, piece)))
            .collect(),
        None => Vec::new(),
    };
    if stroke_first {
        strokes.append(&mut fills);
        strokes
    } else {
        fills.append(&mut strokes);
        fills
    }
}

pub(super) fn clusters(pieces: &[BezierPath], even_odd: bool) -> Vec<Vec<usize>> {
    let boxes: Vec<[f64; 4]> = pieces.iter().map(control_box).collect();
    let outlines: Vec<Vec<(f64, f64)>> = pieces.iter().map(flatten_path).collect();
    let inside = |a: usize, b: usize| -> bool {
        let (Some(p), Some(q), Some(ring)) = (boxes.get(a), boxes.get(b), outlines.get(b)) else {
            return false;
        };
        let boxed = q[0] <= p[0] && p[2] <= q[2] && q[1] <= p[1] && p[3] <= q[3];
        boxed
            && pieces
                .get(a)
                .and_then(|p| p.vertices.first())
                .is_some_and(|v| within(v.pos, ring))
    };
    let mut root: Vec<usize> = (0..pieces.len()).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while let Some(&up) = root.get(i) {
            if up == i {
                break;
            }
            i = up;
        }
        i
    }
    for a in 0..boxes.len() {
        for b in a + 1..boxes.len() {
            let (Some(p), Some(q)) = (boxes.get(a), boxes.get(b)) else {
                continue;
            };
            let crossing = p[0] <= q[2] && q[0] <= p[2] && p[1] <= q[3] && q[1] <= p[3];
            if (even_odd && crossing) || inside(a, b) || inside(b, a) {
                let (ra, rb) = (find(&mut root, a), find(&mut root, b));
                if let Some(r) = root.get_mut(ra.max(rb)) {
                    *r = ra.min(rb);
                }
            }
        }
    }
    let mut out: Vec<(usize, Vec<usize>)> = Vec::new();
    for i in 0..pieces.len() {
        let r = find(&mut root, i);
        match out.iter_mut().find(|(at, _)| *at == r) {
            Some((_, group)) => group.push(i),
            None => out.push((r, vec![i])),
        }
    }
    out.into_iter().map(|(_, group)| group).collect()
}

fn control_box(path: &BezierPath) -> [f64; 4] {
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for v in &path.vertices {
        for (x, y) in [
            v.pos,
            (v.pos.0 + v.tan_in.0, v.pos.1 + v.tan_in.1),
            (v.pos.0 + v.tan_out.0, v.pos.1 + v.tan_out.1),
        ] {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
        }
    }
    b
}

fn within(point: (f64, f64), ring: &[(f64, f64)]) -> bool {
    let (x, y) = point;
    let mut inside = false;
    let mut last = match ring.last() {
        Some(&p) => p,
        None => return false,
    };
    for &(px, py) in ring {
        let (qx, qy) = last;
        if (py > y) != (qy > y) && x < (qx - px) * (y - py) / (qy - py) + px {
            inside = !inside;
        }
        last = (px, py);
    }
    inside
}

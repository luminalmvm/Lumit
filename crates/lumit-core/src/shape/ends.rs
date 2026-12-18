//! An outline whose ends or corners are not round, built as polygons and
//! filled.
//!
//! The round outline is a brush run along the line ([`crate::paint`]): a
//! round dab can only leave round ends and round corners, which is what every
//! outline was. A butt or square end, a mitre or a bevel is drawn here
//! instead, as the union of a quadrilateral per segment, a wedge per corner
//! and a piece per end, every one of them wound the same way round so the
//! nonzero fill of [`crate::mask::fill_contours`] joins them with no seams.
//! Each piece is as wide as the line is where it sits, so a taper narrows
//! the corners and the ends with it.

use super::raster::Pressed;
use super::{StrokeEnds, MITER_LIMIT};

type Point = (f64, f64);

/// How far a curve drawn in straight steps may stray from the arc, in raster
/// pixels.
const ARC_TOLERANCE: f64 = 0.1;

/// The 0..255 coverage of `pieces`, each a line and how wide it is along it
/// ([`super::raster::Art::stroked`]), outlined `width` layer pixels wide with
/// the ends and corners `ends` asks for. `roundness` is the ends' corner
/// roundness, per cent. The lines are in layer pixels; `(sx, sy)` puts them on
/// the `w` × `h` raster.
pub(super) fn coverage(
    pieces: &[Pressed],
    ends: &StrokeEnds,
    width: f64,
    roundness: f64,
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
) -> Vec<u8> {
    let scale = sx.min(sy).max(1e-9);
    let roundness = if roundness.is_finite() {
        (roundness / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut polygons: Vec<Vec<Point>> = Vec::new();
    for (points, pressures) in pieces {
        outline(
            points,
            pressures,
            ends,
            width / 2.0,
            roundness,
            scale,
            &mut polygons,
        );
    }
    let on_raster: Vec<Vec<Point>> = polygons
        .into_iter()
        .map(|p| p.into_iter().map(|(x, y)| (x * sx, y * sy)).collect())
        .collect();
    crate::mask::fill_contours(&on_raster, w, h, true)
}

/// The box an outline of half width `h` with `ends` fills round `path`, in
/// layer pixels (left, top, right, bottom), or `None` where half the width all
/// round is the answer: round ends and corners, no width, or a segment of no
/// length.
///
/// A Butt end stops at the last point, a Square end goes half the width on, a
/// Mitre corner reaches its tip up to [`MITER_LIMIT`] and is cut as a Bevel
/// past it, and a Round corner or end is a disc. Curves are walked at sixteen
/// points, offset both ways. The Viewer's `_strokeReach`
/// (`flutter_ui/lib/state/layer_bounds.dart`) is this, step for step, so the
/// box drawn is the box the picture was drawn into.
pub(super) fn reach_box(
    path: &crate::mask::BezierPath,
    ends: &StrokeEnds,
    h: f64,
) -> Option<(f64, f64, f64, f64)> {
    if ends.is_round() || !(h > 0.0) {
        return None;
    }
    let vs = &path.vertices;
    if vs.is_empty() {
        return None;
    }
    let closed = path.closed && vs.len() > 1;
    let mut b = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let mut add_point = |x: f64, y: f64| {
        b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
    };
    let count = if closed { vs.len() } else { vs.len() - 1 };
    let mut starts: Vec<Point> = Vec::with_capacity(count);
    let mut arrivals: Vec<Point> = Vec::with_capacity(count);
    let mut discs: Vec<Point> = Vec::new();
    for i in 0..count {
        let a = &vs[i];
        let z = &vs[(i + 1) % vs.len()];
        let p0 = a.pos;
        let c1 = (a.pos.0 + a.tan_out.0, a.pos.1 + a.tan_out.1);
        let c2 = (z.pos.0 + z.tan_in.0, z.pos.1 + z.tan_in.1);
        let p1 = z.pos;
        let curved = a.tan_out != (0.0, 0.0) || z.tan_in != (0.0, 0.0);
        let steps = if curved { 16 } else { 1 };
        for k in 0..=steps {
            let s = f64::from(k) / f64::from(steps);
            let u = 1.0 - s;
            let x = u * u * u * p0.0
                + 3.0 * u * u * s * c1.0
                + 3.0 * u * s * s * c2.0
                + s * s * s * p1.0;
            let y = u * u * u * p0.1
                + 3.0 * u * u * s * c1.1
                + 3.0 * u * s * s * c2.1
                + s * s * s * p1.1;
            let mut d = (
                3.0 * u * u * (c1.0 - p0.0)
                    + 6.0 * u * s * (c2.0 - c1.0)
                    + 3.0 * s * s * (p1.0 - c2.0),
                3.0 * u * u * (c1.1 - p0.1)
                    + 6.0 * u * s * (c2.1 - c1.1)
                    + 3.0 * s * s * (p1.1 - c2.1),
            );
            if d.0 * d.0 + d.1 * d.1 < 1e-18 {
                d = (p1.0 - p0.0, p1.1 - p0.1);
            }
            let length = (d.0 * d.0 + d.1 * d.1).sqrt();
            if length <= 1e-9 {
                discs.push((x, y));
                continue;
            }
            let (ux, uy) = (d.0 / length, d.1 / length);
            add_point(x - uy * h, y + ux * h);
            add_point(x + uy * h, y - ux * h);
            if k == 0 {
                starts.push((ux, uy));
            }
            if k == steps {
                arrivals.push((ux, uy));
            }
        }
    }
    if starts.len() != count || arrivals.len() != count {
        return None;
    }
    let corners = if closed { 0..vs.len() } else { 1..vs.len() - 1 };
    for i in corners {
        let d0 = arrivals[(i + count - 1) % count];
        let d1 = starts[i % count];
        let p = vs[i].pos;
        match ends.join {
            1 => {
                let cross = d0.0 * d1.1 - d0.1 * d1.0;
                let side = if cross > 0.0 { -1.0 } else { 1.0 };
                let n0 = (-d0.1 * side, d0.0 * side);
                let n1 = (-d1.1 * side, d1.0 * side);
                let bisector = (n0.0 + n1.0, n0.1 + n1.1);
                let length = (bisector.0 * bisector.0 + bisector.1 * bisector.1).sqrt();
                let cos_half = length / 2.0;
                if length > 1e-12 && cos_half > 1.0 / MITER_LIMIT {
                    add_point(
                        p.0 + bisector.0 / length * h / cos_half,
                        p.1 + bisector.1 / length * h / cos_half,
                    );
                }
            }
            2 => {}
            _ => discs.push(p),
        }
    }
    if !closed {
        let s = starts.first().copied().unwrap_or((0.0, 0.0));
        let e = arrivals.last().copied().unwrap_or((0.0, 0.0));
        let first = vs[0].pos;
        let last = vs[vs.len() - 1].pos;
        for (p, d) in [(first, (-s.0, -s.1)), (last, e)] {
            match ends.cap {
                1 => {}
                2 => {
                    add_point(p.0 + d.0 * h - d.1 * h, p.1 + d.1 * h + d.0 * h);
                    add_point(p.0 + d.0 * h + d.1 * h, p.1 + d.1 * h - d.0 * h);
                }
                _ => discs.push(p),
            }
        }
        if vs.len() == 1 {
            discs.push(first);
        }
    }
    for (x, y) in discs {
        add_point(x - h, y - h);
        add_point(x + h, y + h);
    }
    b.0.is_finite().then_some(b)
}

/// One line's pieces, pushed onto `out`, in layer pixels.
fn outline(
    points: &[Point],
    pressures: &[f64],
    ends: &StrokeEnds,
    half: f64,
    roundness: f64,
    scale: f64,
    out: &mut Vec<Vec<Point>>,
) {
    if !(half > 0.0) {
        return;
    }
    // Points that sit on top of each other have no direction between them.
    let mut line: Vec<(Point, f64)> = Vec::with_capacity(points.len());
    for (i, &p) in points.iter().enumerate() {
        let pressure = pressures.get(i).copied().unwrap_or(1.0).max(0.0);
        match line.last() {
            Some(&(q, _)) if distance(p, q) <= 1e-9 => {}
            _ => line.push((p, pressure)),
        }
    }
    // A ring comes back to its first point, and has a corner there rather
    // than two ends.
    let ring = line.len() >= 4 && distance(line[0].0, line[line.len() - 1].0) <= 1e-6;
    if ring {
        line.pop();
    }
    match line.len() {
        0 => return,
        1 => {
            // A dot: only an end with a shape of its own leaves a mark.
            let (p, pressure) = line[0];
            let r = half * pressure;
            if r > 0.0 && ends.cap != 1 {
                if ends.cap == 0 {
                    out.push(arc(p, r, 0.0, std::f64::consts::TAU, scale));
                } else {
                    out.push(end_piece(p, (1.0, 0.0), r, r, r * roundness, scale));
                    out.push(end_piece(p, (-1.0, 0.0), r, r, r * roundness, scale));
                }
            }
            return;
        }
        _ => {}
    }
    if !ring {
        trim_for_ends(&mut line, ends.cap, roundness, half);
        if line.len() < 2 {
            return;
        }
    }
    let n = line.len();
    let segments = if ring { n } else { n - 1 };
    for i in 0..segments {
        let (a, pa) = line[i];
        let (b, pb) = line[(i + 1) % n];
        let Some(u) = unit(a, b) else { continue };
        let nl = (-u.1, u.0);
        let (ra, rb) = (half * pa, half * pb);
        out.push(wound(vec![
            add(a, nl, ra),
            add(b, nl, rb),
            add(b, nl, -rb),
            add(a, nl, -ra),
        ]));
    }
    // The corners: every point with a segment either side.
    let corners: Box<dyn Iterator<Item = usize>> = if ring {
        Box::new(0..n)
    } else {
        Box::new(1..n - 1)
    };
    for i in corners {
        let (p, pressure) = line[i];
        let before = line[(i + n - 1) % n].0;
        let after = line[(i + 1) % n].0;
        let (Some(d0), Some(d1)) = (unit(before, p), unit(p, after)) else {
            continue;
        };
        corner(p, d0, d1, half * pressure, ends.join, scale, out);
    }
    if !ring {
        let (first, p0) = line[0];
        let (last, p1) = line[n - 1];
        let start = unit(line[1].0, first);
        let finish = unit(line[n - 2].0, last);
        for (at, outward, pressure) in [(first, start, p0), (last, finish, p1)] {
            let Some(u) = outward else { continue };
            let r = half * pressure;
            if r <= 0.0 {
                continue;
            }
            match ends.cap {
                0 => {
                    let angle = u.1.atan2(u.0);
                    out.push(arc(
                        at,
                        r,
                        angle - std::f64::consts::FRAC_PI_2,
                        angle + std::f64::consts::FRAC_PI_2,
                        scale,
                    ));
                }
                cap => {
                    let corner = r * roundness;
                    // A butt end's rounding is taken back inside the line
                    // ([`trim_for_ends`]), a square end's fits in what it
                    // reaches past it.
                    let reach = if cap == 2 { r } else { corner };
                    if reach > 0.0 {
                        out.push(end_piece(at, u, r, reach, corner, scale));
                    }
                }
            }
        }
    }
}

/// A butt end with rounded corners stops at the last point: the line is cut
/// back by the corners' radius, and the end piece put back over that much
/// with its corners rounded.
fn trim_for_ends(line: &mut Vec<(Point, f64)>, cap: u32, roundness: f64, half: f64) {
    if cap != 1 || roundness <= 0.0 {
        return;
    }
    let length: f64 = line.windows(2).map(|w| distance(w[0].0, w[1].0)).sum();
    if length <= 1e-9 {
        return;
    }
    let start = (half * line[0].1 * roundness).min(length / 2.0);
    let end = (half * line[line.len() - 1].1 * roundness).min(length / 2.0);
    cut_front(line, start);
    line.reverse();
    cut_front(line, end);
    line.reverse();
}

/// Take `by` layer pixels off the front of `line`, the new first point and its
/// width found between the two it falls between.
fn cut_front(line: &mut Vec<(Point, f64)>, by: f64) {
    if by <= 0.0 {
        return;
    }
    let mut left = by;
    let mut drop = 0;
    for i in 0..line.len() - 1 {
        let ((a, pa), (b, pb)) = (line[i], line[i + 1]);
        let d = distance(a, b);
        if d >= left {
            let t = if d > 0.0 { left / d } else { 0.0 };
            line[i] = (
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
                pa + (pb - pa) * t,
            );
            break;
        }
        left -= d;
        drop = i + 1;
    }
    if drop > 0 {
        line.drain(..drop.min(line.len() - 1));
    }
}

/// The wedge that fills the outside of the corner at `p`, where the line
/// turns from heading `d0` to heading `d1`, `r` wide either side.
fn corner(
    p: Point,
    d0: Point,
    d1: Point,
    r: f64,
    join: u32,
    scale: f64,
    out: &mut Vec<Vec<Point>>,
) {
    if r <= 0.0 {
        return;
    }
    let cross = d0.0 * d1.1 - d0.1 * d1.0;
    let dot = d0.0 * d1.0 + d0.1 * d1.1;
    if cross.abs() <= 1e-12 && dot > 0.0 {
        return;
    }
    // The outside of the turn: right of the line when it turns left.
    let side = if cross > 0.0 { -1.0 } else { 1.0 };
    let n0 = (-d0.1 * side, d0.0 * side);
    let n1 = (-d1.1 * side, d1.0 * side);
    let a = add(p, n0, r);
    let b = add(p, n1, r);
    match join {
        1 => {
            // The mitre's tip lies along the bisector of the two normals,
            // 1 / cos(half the turn) half widths out.
            let bisector = (n0.0 + n1.0, n0.1 + n1.1);
            let length = (bisector.0 * bisector.0 + bisector.1 * bisector.1).sqrt();
            let cos_half = length / 2.0;
            if length > 1e-12 && cos_half > 1.0 / MITER_LIMIT {
                let tip = add(p, (bisector.0 / length, bisector.1 / length), r / cos_half);
                out.push(wound(vec![p, a, tip, b]));
            } else {
                out.push(wound(vec![p, a, b]));
            }
        }
        2 => out.push(wound(vec![p, a, b])),
        _ => {
            let from = n0.1.atan2(n0.0);
            let mut to = n1.1.atan2(n1.0);
            // The short way round, on the outside.
            let mut sweep = to - from;
            while sweep > std::f64::consts::PI {
                sweep -= std::f64::consts::TAU;
            }
            while sweep < -std::f64::consts::PI {
                sweep += std::f64::consts::TAU;
            }
            to = from + sweep;
            out.push(arc(p, r, from.min(to), from.max(to), scale));
        }
    }
}

/// The piece past an end at `at`, heading `u` out of the line: `reach`
/// long and `r` wide either side, its two far corners rounded by `corner`.
fn end_piece(at: Point, u: Point, r: f64, reach: f64, corner: f64, scale: f64) -> Vec<Point> {
    let n = (-u.1, u.0);
    let corner = corner.min(r).min(reach).max(0.0);
    let mut out = vec![add(at, n, -r)];
    let straight = reach - corner;
    let along = add(at, u, straight);
    if corner > 0.0 {
        // Each corner a quarter turn round its own centre.
        let c1 = add(along, n, -(r - corner));
        let c2 = add(along, n, r - corner);
        let angle = u.1.atan2(u.0);
        let steps = arc_steps(corner, std::f64::consts::FRAC_PI_2, scale);
        for (centre, from) in [(c1, angle - std::f64::consts::FRAC_PI_2), (c2, angle)] {
            for k in 0..=steps {
                let a = from + std::f64::consts::FRAC_PI_2 * k as f64 / steps as f64;
                out.push((centre.0 + corner * a.cos(), centre.1 + corner * a.sin()));
            }
        }
    } else {
        out.push(add(along, n, -r));
        out.push(add(along, n, r));
    }
    out.push(add(at, n, r));
    wound(out)
}

/// A pie slice of a circle round `c`, from angle `from` to `to` (radians).
fn arc(c: Point, r: f64, from: f64, to: f64, scale: f64) -> Vec<Point> {
    let steps = arc_steps(r, to - from, scale);
    let full = (to - from) >= std::f64::consts::TAU - 1e-9;
    let mut out = Vec::with_capacity(steps + 2);
    if !full {
        out.push(c);
    }
    let last = if full { steps - 1 } else { steps };
    for k in 0..=last {
        let a = from + (to - from) * k as f64 / steps as f64;
        out.push((c.0 + r * a.cos(), c.1 + r * a.sin()));
    }
    wound(out)
}

/// How many straight steps draw `sweep` radians of a circle `r` layer pixels
/// round, close enough on the raster.
fn arc_steps(r: f64, sweep: f64, scale: f64) -> usize {
    let r_px = (r * scale).max(1e-6);
    let step = if r_px <= ARC_TOLERANCE {
        std::f64::consts::FRAC_PI_2
    } else {
        2.0 * (1.0 - ARC_TOLERANCE / r_px).clamp(-1.0, 1.0).acos()
    };
    ((sweep.abs() / step.max(1e-3)).ceil() as usize).clamp(2, 256)
}

/// `polygon` wound counter-clockwise on the raster (y down), so every piece
/// counts the same way and the nonzero fill unions them.
fn wound(mut polygon: Vec<Point>) -> Vec<Point> {
    let mut area = 0.0;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        area += a.0 * b.1 - b.0 * a.1;
    }
    if area < 0.0 {
        polygon.reverse();
    }
    polygon
}

fn unit(a: Point, b: Point) -> Option<Point> {
    let d = distance(a, b);
    (d > 1e-9).then(|| ((b.0 - a.0) / d, (b.1 - a.1) / d))
}

fn add(p: Point, d: Point, by: f64) -> Point {
    (p.0 + d.0 * by, p.1 + d.1 * by)
}

fn distance(a: Point, b: Point) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

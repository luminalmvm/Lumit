use super::geometry::{cubic_point, segment_at, segment_steps};
use crate::mask::BezierPath;

pub(super) const ROWS: usize = 16;
pub(super) const TOLERANCE: f64 = 0.1;
const GUARD: f64 = 2.0;

pub(super) fn reach((w, h): (u32, u32), pad: f64) -> [f64; 4] {
    let pad = pad + GUARD;
    [-pad, -pad, f64::from(w) + pad, f64::from(h) + pad]
}

pub(super) fn outside(p: &[(f64, f64); 4], [x0, y0, x1, y1]: [f64; 4]) -> bool {
    p.iter().all(|q| q.0 < x0)
        || p.iter().all(|q| q.0 > x1)
        || p.iter().all(|q| q.1 < y0)
        || p.iter().all(|q| q.1 > y1)
}

pub(super) fn contour(path: &BezierPath, (sx, sy): (f64, f64), clip: [f64; 4]) -> Vec<(f64, f64)> {
    let n = path.vertices.len();
    if n < 2 {
        return Vec::new();
    }
    let to = |(x, y): (f64, f64)| (x * sx, y * sy);
    let last = if path.closed { n } else { n - 1 };
    let mut out = vec![to(path.vertices[0].pos)];
    for i in 0..last {
        let p = segment_at(path, i).map(to);
        if outside(&p, clip) {
            out.push(p[3]);
            continue;
        }
        let steps = segment_steps(p, TOLERANCE);
        for k in 1..=steps {
            out.push(cubic_point(p, k as f64 / steps as f64));
        }
    }
    out
}

pub(super) fn outlined(
    lines: &[Vec<(f64, f64)>],
    width: f64,
    (sx, sy): (f64, f64),
    clip: [f64; 4],
) -> Vec<Vec<(f64, f64)>> {
    use i_overlay::mesh::stroke::offset::StrokeOffset;
    use i_overlay::mesh::style::{LineCap, LineJoin, StrokeStyle};
    let width = width * sx.min(sy);
    if !(width.is_finite() && width > 0.0) {
        return Vec::new();
    }
    let angle = (8.0 * TOLERANCE / (width / 2.0)).sqrt();
    let style = || {
        StrokeStyle::new(width)
            .line_join(LineJoin::Round(angle))
            .start_cap(LineCap::Round(angle))
            .end_cap(LineCap::Round(angle))
    };
    let half = width / 2.0;
    let clip = [
        clip[0] - half,
        clip[1] - half,
        clip[2] + half,
        clip[3] + half,
    ];
    let mut out = Vec::new();
    for line in lines {
        let points: Vec<[f64; 2]> = line
            .iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .map(|&(x, y)| [x * sx, y * sy])
            .collect();
        let ring = points.len() > 2 && points.first() == points.last();
        for (piece, closed) in near(&points, clip, ring) {
            let piece = if closed {
                &piece[..piece.len() - 1]
            } else {
                &piece[..]
            };
            if piece.len() < 2 {
                continue;
            }
            let shapes = piece.stroke(style(), closed);
            for contour in shapes.into_iter().flatten() {
                out.push(contour.into_iter().map(|[x, y]| (x, y)).collect());
            }
        }
    }
    out
}

fn near(points: &[[f64; 2]], [x0, y0, x1, y1]: [f64; 4], ring: bool) -> Vec<(Vec<[f64; 2]>, bool)> {
    let touches = |a: [f64; 2], b: [f64; 2]| {
        a[0].min(b[0]) <= x1 && a[0].max(b[0]) >= x0 && a[1].min(b[1]) <= y1 && a[1].max(b[1]) >= y0
    };
    if points.windows(2).all(|p| touches(p[0], p[1])) {
        return vec![(points.to_vec(), ring)];
    }
    let mut out: Vec<(Vec<[f64; 2]>, bool)> = Vec::new();
    let mut run: Vec<[f64; 2]> = Vec::new();
    for pair in points.windows(2) {
        if touches(pair[0], pair[1]) {
            if run.is_empty() {
                run.push(pair[0]);
            }
            run.push(pair[1]);
        } else if !run.is_empty() {
            out.push((std::mem::take(&mut run), false));
        }
    }
    if !run.is_empty() {
        if let (true, Some(first)) = (ring, out.first_mut()) {
            if first.0.first() == run.last() {
                run.extend_from_slice(&first.0[1..]);
                first.0 = run;
                return out;
            }
        }
        out.push((run, false));
    }
    out
}

use super::BezierPath;

pub(crate) fn paint<const N: usize>(
    paths: &[BezierPath],
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
    nonzero: bool,
    target: &mut [u8],
    pixel: impl Fn(&mut [u8], usize, usize, u8) + Sync,
) {
    rows(
        paths,
        (w, h),
        (sx, sy),
        nonzero,
        (target, w as usize * N),
        |row, x, y, values| {
            let end = x + values.len();
            for ((px, v), i) in row[x * N..end * N].chunks_exact_mut(N).zip(values).zip(x..) {
                let c = coverage(std::mem::take(v));
                if c != 0 {
                    pixel(px, i, y, c);
                }
            }
        },
    );
}

#[inline]
pub(crate) fn coverage(v: f32) -> u8 {
    if v >= 1.0 {
        255
    } else if v <= 0.0 {
        0
    } else {
        (v * 255.0).round() as u8
    }
}

pub(crate) fn rows<T: Send>(
    paths: &[BezierPath],
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
    nonzero: bool,
    (target, stride): (&mut [T], usize),
    paint_row: impl Fn(&mut [T], usize, usize, &mut [f32]) + Sync,
) {
    if w == 0 || h == 0 {
        return;
    }
    const SEGS: usize = 24;
    let mut contours: Vec<Vec<(f64, f64)>> = Vec::with_capacity(paths.len());
    for path in paths {
        if path.vertices.len() < 2 || !path.closed {
            continue;
        }
        let n = path.vertices.len();
        let mut points: Vec<(f64, f64)> = Vec::with_capacity(n * SEGS);
        for i in 0..n {
            let a = &path.vertices[i];
            let b = &path.vertices[(i + 1) % n];
            let p0 = (a.pos.0 * sx, a.pos.1 * sy);
            let p1 = ((a.pos.0 + a.tan_out.0) * sx, (a.pos.1 + a.tan_out.1) * sy);
            let p2 = ((b.pos.0 + b.tan_in.0) * sx, (b.pos.1 + b.tan_in.1) * sy);
            let p3 = (b.pos.0 * sx, b.pos.1 * sy);
            for s in 0..SEGS {
                let t = s as f64 / SEGS as f64;
                let u = 1.0 - t;
                let x = u * u * u * p0.0
                    + 3.0 * u * u * t * p1.0
                    + 3.0 * u * t * t * p2.0
                    + t * t * t * p3.0;
                let y = u * u * u * p0.1
                    + 3.0 * u * u * t * p1.1
                    + 3.0 * u * t * t * p2.1
                    + t * t * t * p3.1;
                points.push((x, y));
            }
        }
        contours.push(points);
    }
    if contours.is_empty() {
        return;
    }

    let top = |e: &[(f64, f64); 2]| e[0].1.min(e[1].1);
    let mut edges: Vec<[(f64, f64); 2]> = contours
        .iter()
        .flat_map(|points| {
            (0..points.len()).map(move |e| [points[e], points[(e + 1) % points.len()]])
        })
        .filter(|[a, b]| a.1 != b.1)
        .collect();
    edges.sort_by(|a, b| top(a).total_cmp(&top(b)));
    let Some(first) = edges.first() else { return };
    let y0 = (top(first).floor() as usize).min(h as usize);
    let y1 = edges
        .iter()
        .map(|[a, b]| a.1.max(b.1).ceil() as usize)
        .max()
        .unwrap_or(0)
        .min(h as usize);
    let bounds = edges
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(l, r), p| {
            (l.min(p.0), r.max(p.0))
        });
    let left = bounds.0.floor() as usize;
    let right = (bounds.1.ceil() as usize).min(w as usize);
    if y0 >= y1 || left >= right {
        return;
    }
    let target = &mut target[y0 * stride..y1 * stride];
    let draw = |start_row: usize, band: &mut [T]| {
        let mut next = 0;
        let mut active: Vec<usize> = Vec::new();

        let mut xs: Vec<(f64, i32)> = Vec::with_capacity(16);
        let mut row_cov = vec![0.0f32; right - left];
        for (dy, dest) in band.chunks_exact_mut(stride).enumerate() {
            let row = (start_row + dy) as u32;
            let (mut lo, mut hi) = (right, left);
            for sub in 0..2 {
                let y = f64::from(row) + 0.25 + 0.5 * f64::from(sub);
                while next < edges.len() && top(&edges[next]) <= y {
                    active.push(next);
                    next += 1;
                }
                active.retain(|&i| edges[i][0].1.max(edges[i][1].1) > y);
                xs.clear();
                for &i in &active {
                    let [(x0, y0), (x1, y1)] = edges[i];
                    let up = if y1 > y0 { 1 } else { -1 };
                    xs.push((x0 + (y - y0) / (y1 - y0) * (x1 - x0), up));
                }
                if xs.is_empty() {
                    continue;
                }

                xs.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let mut winding = 0;
                for (k, pair) in xs.windows(2).enumerate() {
                    winding += pair[0].1;
                    let inside = if nonzero { winding != 0 } else { k % 2 == 0 };
                    if !inside {
                        continue;
                    }
                    let (start, end) = (pair[0].0.max(0.0), pair[1].0.min(f64::from(w)));
                    if end <= start {
                        continue;
                    }
                    let (first, last) = (
                        start.floor() as usize,
                        (end.ceil() as usize).min(w as usize),
                    );

                    let first = first.max(left);
                    let last = last.min(right);
                    if first >= last {
                        continue;
                    }
                    lo = lo.min(first);
                    hi = hi.max(last);
                    let segment = &mut row_cov[first - left..last - left];
                    if segment.len() == 1 {
                        segment[0] += ((end - start) * 0.5) as f32;
                    } else {
                        let n = segment.len();
                        segment[0] += ((first as f64 + 1.0 - start) * 0.5) as f32;
                        for v in &mut segment[1..n - 1] {
                            *v += 0.5;
                        }
                        segment[n - 1] += ((end - (last - 1) as f64) * 0.5) as f32;
                    }
                }
            }
            if lo >= hi {
                continue;
            }
            let cells = &mut row_cov[lo - left..hi - left];
            paint_row(dest, lo, row as usize, cells);
        }
    };
    let rows = y1 - y0;
    if (right - left) * rows < 128 * 1024 || rows < 32 {
        draw(y0, target);
    } else {
        use rayon::prelude::*;
        let height = rows.div_ceil(16).max(16);
        target
            .par_chunks_mut(stride * height)
            .enumerate()
            .for_each(|(i, part)| draw(y0 + i * height, part));
    }
}

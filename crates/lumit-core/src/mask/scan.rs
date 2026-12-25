use super::BezierPath;

pub(crate) fn rows<const N: usize>(
    paths: &[BezierPath],
    (w, h): (u32, u32),
    (sx, sy): (f64, f64),
    nonzero: bool,
    output: &mut [u8],
    paint: impl Fn(&mut [u8], usize, usize, &[u8]) + Sync,
) {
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
    contour_rows::<N>(&contours, (w, h), nonzero, 2, output, paint);
}

pub(crate) fn contour_rows<const N: usize>(
    contours: &[Vec<(f64, f64)>],
    (w, h): (u32, u32),
    nonzero: bool,
    sub: usize,
    output: &mut [u8],
    paint: impl Fn(&mut [u8], usize, usize, &[u8]) + Sync,
) {
    scan(
        contours,
        (w, h),
        nonzero,
        sub,
        (output, w as usize * N),
        |pixels, row, left, span| {
            paint(
                &mut pixels[left * N..(left + span.len()) * N],
                row,
                left,
                span,
            );
        },
    );
}

pub(crate) fn scan<T: Send>(
    contours: &[Vec<(f64, f64)>],
    (w, h): (u32, u32),
    nonzero: bool,
    sub: usize,
    (output, stride): (&mut [T], usize),
    paint: impl Fn(&mut [T], usize, usize, &[u8]) + Sync,
) {
    let sub = sub.max(1);
    let weight = 1.0 / sub as f64;
    let top = |e: &[(f64, f64); 2]| e[0].1.min(e[1].1);
    let mut edges: Vec<[(f64, f64); 2]> = contours
        .iter()
        .flat_map(|points| {
            (0..points.len()).map(move |e| [points[e], points[(e + 1) % points.len()]])
        })
        .filter(|[a, b]| {
            a.1 != b.1 && a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()
        })
        .collect();
    edges.sort_by(|a, b| top(a).total_cmp(&top(b)));
    let first = edges.first().map_or(h, |e| top(e).floor() as u32);
    let last = edges
        .iter()
        .map(|[a, b]| a.1.max(b.1).ceil() as u32)
        .max()
        .unwrap_or(0)
        .min(h);
    if first >= last || w == 0 {
        return;
    }
    let output = &mut output[first as usize * stride..last as usize * stride];
    let band = |start: u32, dst: &mut [T]| {
        let mut next = 0;
        let mut active: Vec<usize> = Vec::new();

        let mut xs: Vec<(f64, i32)> = Vec::with_capacity(16);
        let mut row_cov = vec![0.0f32; w as usize];
        let mut run = vec![0.0f32; w as usize + 1];
        let mut bytes = vec![0; w as usize];
        for (row, pixels) in (start..last).zip(dst.chunks_exact_mut(stride)) {
            if active.is_empty() && next == edges.len() {
                break;
            }
            let (mut left, mut right) = (w as usize, 0);
            for step in 0..sub {
                let y = f64::from(row) + (step as f64 + 0.5) * weight;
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
                    left = left.min(first);
                    right = right.max(last);
                    if first + 1 == last {
                        row_cov[first] += ((end - start) * weight) as f32;
                    } else if last > first {
                        row_cov[first] += ((first as f64 + 1.0 - start) * weight) as f32;
                        row_cov[last - 1] += ((end - (last - 1) as f64) * weight) as f32;
                        if last > first + 2 {
                            run[first + 1] += weight as f32;
                            run[last - 1] -= weight as f32;
                        }
                    }
                }
            }
            if left < right {
                let span = &mut bytes[left..right];
                let mut inside = 0.0f32;
                for ((out, c), r) in span
                    .iter_mut()
                    .zip(&mut row_cov[left..right])
                    .zip(&mut run[left..right])
                {
                    inside += *r;
                    *r = 0.0;
                    *out = ((*c + inside).clamp(0.0, 1.0) * 255.0).round() as u8;
                    *c = 0.0;
                }
                run[right] = 0.0;
                paint(pixels, row as usize, left, span);
            }
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    if (last - first) >= 64 && (last - first) as usize * w as usize >= 262144 {
        use rayon::prelude::*;
        const ROWS: usize = 32;
        output
            .par_chunks_mut(stride * ROWS)
            .enumerate()
            .for_each(|(i, dst)| band(first + (i * ROWS) as u32, dst));
        return;
    }
    band(first, output);
}

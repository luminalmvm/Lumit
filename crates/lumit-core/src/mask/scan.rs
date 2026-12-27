use std::ops::Range;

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
    size: (u32, u32),
    nonzero: bool,
    sub: usize,
    output: &mut [u8],
    paint: impl Fn(&mut [u8], usize, usize, &[u8]) + Sync,
) {
    if let Some(scan) = Scan::new(contours, size, nonzero, sub) {
        in_bands::<N>(
            size.0,
            scan.rows.clone(),
            scan.work(),
            output,
            |from, dst| {
                scan.band::<N>(from, dst, &mut Scratch::new(size.0), &paint);
            },
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
const BAND: usize = 32;

pub(crate) fn in_bands<const N: usize>(
    w: u32,
    rows: Range<u32>,
    work: usize,
    output: &mut [u8],
    band: impl Fn(u32, &mut [u8]) + Sync,
) {
    let stride = w as usize * N;
    let output = &mut output[rows.start as usize * stride..rows.end as usize * stride];
    #[cfg(not(target_arch = "wasm32"))]
    if rows.len() >= BAND * 2 && work >= 262_144 {
        use rayon::prelude::*;
        output
            .par_chunks_mut(stride * BAND)
            .enumerate()
            .for_each(|(i, dst)| band(rows.start + (i * BAND) as u32, dst));
        return;
    }
    let _ = work;
    band(rows.start, output);
}

pub(crate) struct Scratch {
    active: Vec<usize>,
    xs: Vec<(f64, i32)>,
    row_cov: Vec<f32>,
    run: Vec<f32>,
    bytes: Vec<u8>,
}

impl Scratch {
    pub(crate) fn new(w: u32) -> Self {
        Self {
            active: Vec::new(),
            xs: Vec::with_capacity(16),
            row_cov: vec![0.0; w as usize],
            run: vec![0.0; w as usize + 1],
            bytes: vec![0; w as usize],
        }
    }
}

pub(crate) struct Scan {
    edges: Vec<[(f64, f64); 2]>,
    pub(crate) rows: Range<u32>,
    w: u32,
    nonzero: bool,
    sub: usize,
}

fn top(e: &[(f64, f64); 2]) -> f64 {
    e[0].1.min(e[1].1)
}

impl Scan {
    pub(crate) fn new(
        contours: &[Vec<(f64, f64)>],
        (w, h): (u32, u32),
        nonzero: bool,
        sub: usize,
    ) -> Option<Self> {
        let mut edges: Vec<[(f64, f64); 2]> = contours
            .iter()
            .flat_map(|points| {
                (0..points.len()).map(move |e| [points[e], points[(e + 1) % points.len()]])
            })
            .filter(|[a, b]| {
                a.1 != b.1
                    && a.0.is_finite()
                    && a.1.is_finite()
                    && b.0.is_finite()
                    && b.1.is_finite()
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
        (first < last && w != 0).then_some(Self {
            edges,
            rows: first..last,
            w,
            nonzero,
            sub: sub.max(1),
        })
    }

    pub(crate) fn work(&self) -> usize {
        self.w as usize * self.rows.len()
    }

    pub(crate) fn band<const N: usize>(
        &self,
        from: u32,
        dst: &mut [u8],
        scratch: &mut Scratch,
        paint: &impl Fn(&mut [u8], usize, usize, &[u8]),
    ) {
        let stride = self.w as usize * N;
        self.spans(
            from,
            from + (dst.len() / stride) as u32,
            scratch,
            |row, left, span| {
                let at = (row - from as usize) * stride + left * N;
                paint(&mut dst[at..at + span.len() * N], row, left, span);
            },
        );
    }

    pub(crate) fn spans(
        &self,
        from: u32,
        to: u32,
        scratch: &mut Scratch,
        mut paint: impl FnMut(usize, usize, &[u8]),
    ) {
        let Self {
            edges,
            rows,
            w,
            nonzero,
            sub,
        } = self;
        let (w, sub) = (*w, *sub);
        let weight = 1.0 / sub as f64;
        let Scratch {
            active,
            xs,
            row_cov,
            run,
            bytes,
        } = scratch;
        active.clear();
        let mut next = 0;
        let start = rows.start.max(from);
        for row in start..rows.end.min(to) {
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
                for &i in active.iter() {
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
                    let inside = if *nonzero { winding != 0 } else { k % 2 == 0 };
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
                settle(span, &mut row_cov[left..right], &mut run[left..right]);
                run[right] = 0.0;
                paint(row as usize, left, span);
            }
        }
    }
}

fn settle(bytes: &mut [u8], cover: &mut [f32], run: &mut [f32]) {
    const AT_ONCE: usize = 16;
    let shown = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut inside = 0.0f32;
    let parts = cover.chunks_mut(AT_ONCE).zip(run.chunks_mut(AT_ONCE));
    for (bytes, (cover, run)) in bytes.chunks_mut(AT_ONCE).zip(parts) {
        let bits = |all: &[f32]| all.iter().fold(0, |any, v| any | v.to_bits());
        if bits(cover) | bits(run) == 0 {
            bytes.fill(shown(inside));
            continue;
        }
        for ((out, c), r) in bytes.iter_mut().zip(&mut *cover).zip(&mut *run) {
            inside += *r;
            *out = shown(*c + inside);
        }
        cover.fill(0.0);
        run.fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_row_settles_as_it_does_a_pixel_at_a_time() {
        for (from, to) in [(0, 1), (3, 90), (15, 17), (16, 48), (31, 100), (40, 99)] {
            let (mut cover, mut run) = (vec![0.0f32; 100], vec![0.0f32; 100]);
            for step in 0..16 {
                let (a, b) = (from + step % 3, to - step % 2);
                cover[a.min(99)] += 0.03;
                if b > a + 1 {
                    run[a + 1] += 1.0 / 16.0;
                    run[b - 1] -= 1.0 / 16.0;
                }
            }
            let mut inside = 0.0f32;
            let each: Vec<u8> = cover
                .iter()
                .zip(&run)
                .map(|(c, r)| {
                    inside += r;
                    ((c + inside).clamp(0.0, 1.0) * 255.0).round() as u8
                })
                .collect();
            let mut bytes = vec![7; 100];
            super::settle(&mut bytes, &mut cover, &mut run);
            assert_eq!(bytes, each, "{from} to {to}");
            assert!(cover.iter().chain(&run).all(|v| *v == 0.0), "left clean");
        }
    }
}

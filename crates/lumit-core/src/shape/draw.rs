use std::ops::Range;

use super::coverage::{self, ROWS};
use super::ends::{self, StrokeEnds};
use super::geometry::Affine;
use super::ink::{self, Ink};
use super::modifier::{self, Lowered, ShapeEntry};
use super::raster::{painter, runs, Art, Pressed, Ramp};
use super::surface::Row;
use super::{colour, gradient, morph, ShapeItem};
use crate::mask::scan::{contour_rows, in_bands, Scan, Scratch};
use crate::mask::BezierPath;
use crate::model::LinearColour;

type Box4 = (f64, f64, f64, f64);
type Contours = Vec<Vec<(f64, f64)>>;

const TOGETHER: usize = 64;

pub(super) struct Job {
    scan: Scan,
    colour: LinearColour,
    ramp: Option<Ramp>,
    field: Option<gradient::Field>,
    opacity: f32,
}

struct Page {
    size: (u32, u32),
    corner: (f64, f64),
    scale: (f64, f64),
    clip: [f64; 4],
    t: f64,
    mix: (bool, u32),
}

pub(super) fn contents<I: Ink<N>, const N: usize>(
    contents: &[ShapeEntry],
    (w, h): (u32, u32),
    (min_x, min_y, max_x, max_y): Box4,
    t: f64,
    mix: (bool, u32),
) -> Vec<u8> {
    let mut rgba = vec![0u8; (w as usize) * (h as usize) * N];
    if w == 0 || h == 0 {
        return rgba;
    }
    batches(
        contents,
        (w, h),
        (min_x, min_y, max_x, max_y),
        t,
        mix,
        |jobs| lay::<I, N>(&mut rgba, w, jobs),
    );
    rgba
}

pub(super) fn batches(
    contents: &[ShapeEntry],
    (w, h): (u32, u32),
    (min_x, min_y, max_x, max_y): Box4,
    t: f64,
    mix: (bool, u32),
    mut paint: impl FnMut(&[Job]),
) {
    let page = Page {
        size: (w, h),
        corner: (min_x, min_y),
        scale: (
            f64::from(w) / (max_x - min_x).max(1e-9),
            f64::from(h) / (max_y - min_y).max(1e-9),
        ),
        clip: coverage::reach((w, h), 0.0),
        t,
        mix,
    };
    let contents = morph::resolved(contents, t);
    let items = modifier::lowered(&contents);
    let runs = runs(&items);
    let heavy = |run: &Range<usize>| {
        items.get(run.start).is_some_and(|art| {
            let ramp = art.item.stroke_gradient.as_ref();
            ramp.is_some_and(|g| g.kind == gradient::ALONG)
                || modifier::copies_at(&art.mods, t).len() > TOGETHER
        })
    };
    let mut rest = runs.as_slice();
    while let Some(first) = rest.first() {
        if heavy(first) {
            page.jobs(&items, first.clone(), &mut |job| {
                paint(&[job]);
            });
            rest = &rest[1..];
            continue;
        }
        let light = rest.iter().take(TOGETHER).take_while(|run| !heavy(run));
        let (some, later) = rest.split_at(light.count());
        paint(&page.jobs_of(&items, some));
        rest = later;
    }
}

impl Job {
    fn sparse(&self, from: u32, rows: &mut [Row], scratch: &mut Scratch) {
        let flat = self.ramp.is_none() && self.field.is_none();
        let paint = painter::<ink::Eight, 4>(
            self.colour,
            self.ramp.as_ref(),
            self.field.as_ref(),
            self.opacity,
        );
        let to = from + rows.len() as u32;
        self.scan.spans(from, to, scratch, |y, x, cells| {
            let row = &mut rows[y - from as usize];
            row.fill(x, y, cells, flat, &|px, j, y, v| paint(px, y, j, &[v]));
        });
    }
}

fn touched(jobs: &[Job]) -> Option<(Range<u32>, usize)> {
    let rows = jobs.iter().map(|job| job.scan.rows.clone());
    let rows = rows.reduce(|a, b| a.start.min(b.start)..a.end.max(b.end))?;
    Some((rows, jobs.iter().map(|job| job.scan.work()).sum()))
}

pub(super) fn sparse(rows: &mut [Row], w: u32, jobs: &[Job]) {
    let Some((touched, work)) = touched(jobs) else {
        return;
    };
    in_bands(1, touched, work, rows, |from, rows| {
        let mut scratch = Scratch::new(w);
        for job in jobs {
            job.sparse(from, rows, &mut scratch);
        }
    });
}

fn lay<I: Ink<N>, const N: usize>(rgba: &mut [u8], w: u32, jobs: &[Job]) {
    let Some((rows, work)) = touched(jobs) else {
        return;
    };
    in_bands(w as usize * N, rows, work, rgba, |from, dst| {
        let mut scratch = Scratch::new(w);
        let to = from + (dst.len() / (w as usize * N)) as u32;
        for job in jobs {
            if job.scan.rows.start < to && job.scan.rows.end > from {
                let (ramp, field) = (job.ramp.as_ref(), job.field.as_ref());
                let paint = painter::<I, N>(job.colour, ramp, field, job.opacity);
                job.scan.band::<N>(from, dst, &mut scratch, &paint);
            }
        }
    });
}

impl Page {
    fn jobs_of(&self, items: &[Lowered], runs: &[Range<usize>]) -> Vec<Job> {
        let of = |run: &Range<usize>| {
            let mut out = Vec::new();
            self.jobs(items, run.clone(), &mut |job| out.push(job));
            out
        };
        #[cfg(not(target_arch = "wasm32"))]
        if runs.len() >= 8 {
            use rayon::prelude::*;
            return runs.par_iter().map(of).flatten_iter().collect();
        }
        runs.iter().flat_map(of).collect()
    }

    fn jobs(&self, items: &[Lowered], run: Range<usize>, out: &mut impl FnMut(Job)) {
        let Page {
            size,
            corner: (min_x, min_y),
            scale: (sx, sy),
            clip,
            t,
            mix,
        } = *self;
        let Some(item) = items.get(run.start).map(|art| art.item) else {
            return;
        };
        let opacity = (item.opacity.value_at(t).clamp(0.0, 100.0) / 100.0) as f32;
        if opacity <= 0.0 {
            return;
        }
        let Some(art) = Art::at_within(items, run, t, Some(sx.max(sy))) else {
            return;
        };
        for (copy, ramp) in modifier::copies_at(art.mods, t).into_iter().rev() {
            let opacity = opacity * ramp as f32;
            if opacity <= 0.0 {
                continue;
            }
            let to_box = copy.then(&Affine::translation(-min_x, -min_y));
            let placed = art.placed(&to_box);

            if let Some(colour) = item.fill_shown().map(|c| colour::at(c, t)) {
                let contours: Vec<Vec<(f64, f64)>> = placed
                    .iter()
                    .map(|p| coverage::contour(&closed(p), (sx, sy), clip))
                    .collect();
                if let Some(scan) = Scan::new(&contours, size, true, ROWS) {
                    out(Job {
                        scan,
                        colour,
                        ramp: item.ramp_at(t, &to_box, (sx, sy), mix),
                        field: None,
                        opacity,
                    });
                }
            }

            let width = item.stroke_width.value_at(t);
            let Some(colour) = item.stroke_shown().map(|c| colour::at(c, t)) else {
                continue;
            };
            if width > 0.0 {
                let width = width * copy.scale();
                let mut lines = art.lines(&placed);
                if let Some(pen) = item.pen {
                    for p in lines.iter_mut().flatten() {
                        *p = pen.stretch(*p);
                    }
                }
                let pieces = art.stroked_from(lines, copy.scale(), t);
                let (contours, reach) = self.outline(item, pieces, width);
                let Some(scan) = Scan::new(&contours, size, true, ROWS) else {
                    continue;
                };
                let ramp = item.stroke_ramp_at(t, &to_box, (sx, sy), mix);
                let field = ramp.as_ref().filter(|r| r.along()).map(|_| {
                    let reach = width * sx.max(sy) / 2.0 * reach + 1.5;
                    gradient::Field::measure(&art.lines(&placed), size, (sx, sy), reach)
                });
                out(Job {
                    scan,
                    colour,
                    ramp,
                    field,
                    opacity,
                });
            }
        }
    }

    fn outline(&self, item: &ShapeItem, pieces: Vec<Pressed>, width: f64) -> (Contours, f64) {
        let Some(pen) = item.pen else {
            return self.brushed(item, pieces, width);
        };
        let (sx, sy) = self.scale;
        let fine = sx.max(sy) * pen.reach();
        let [x0, y0, x1, y1] = self.clip;
        let page = Page {
            scale: (fine, fine),
            clip: pen
                .around([x0 / sx, y0 / sy, x1 / sx, y1 / sy])
                .map(|v| v * fine),
            ..*self
        };
        let (mut contours, reach) = page.brushed(item, pieces, width);
        for p in contours.iter_mut().flatten() {
            let (x, y) = pen.back((p.0 / fine, p.1 / fine));
            *p = (x * sx, y * sy);
        }
        (contours, reach * pen.reach())
    }

    fn brushed(&self, item: &ShapeItem, pieces: Vec<Pressed>, width: f64) -> (Contours, f64) {
        let chosen = item.stroke_ends.as_deref().filter(|e| !e.is_round());
        let tapered = pieces.iter().any(|(_, pressures)| !pressures.is_empty());
        if chosen.is_some() || tapered {
            let round = StrokeEnds::new(ends::ROUND, ends::ROUND);
            let ends = chosen.unwrap_or(&round);
            let line = (pieces.as_slice(), width, self.t);
            let contours = ends.outlined(line, self.scale, self.clip);
            return (contours, ends.reach(self.t));
        }
        let lines: Contours = pieces
            .into_iter()
            .map(|(points, _)| points)
            .filter(|p| p.len() >= 2)
            .collect();
        let contours = coverage::outlined(&lines, width, self.scale, self.clip);
        (contours, 1.0)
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

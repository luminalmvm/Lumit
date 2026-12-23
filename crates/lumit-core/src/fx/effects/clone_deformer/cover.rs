use super::{
    outline_bounds, placed, CloneDeformer, Reads, DEFORM_ALIGN, DEFORM_ROUND, MODE_VECTOR,
};

pub const SUBS: usize = 4;

const COPIES_ON_CARD: usize = 256;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Runs {
    pub top: u32,
    pub starts: Vec<u32>,
    pub runs: Vec<[f32; 2]>,
}

impl Runs {
    #[must_use]
    pub fn rows(&self) -> u32 {
        (self.starts.len().saturating_sub(1) / SUBS) as u32
    }
}

#[must_use]
pub fn runs(contours: &[Vec<[f32; 2]>], k: f32, offset: [f32; 2], w: u32, h: u32) -> Runs {
    let at = |p: [f32; 2]| [p[0] * k + offset[0], p[1] * k + offset[1]];
    let edges: Vec<[[f32; 2]; 2]> = contours
        .iter()
        .filter(|c| c.len() >= 3)
        .flat_map(|c| (0..c.len()).map(move |i| [at(c[i]), at(c[(i + 1) % c.len()])]))
        .filter(|[a, b]| a[1] != b[1] && a.iter().chain(b).all(|v| v.is_finite()))
        .collect();
    let (lo, hi) = edges
        .iter()
        .flatten()
        .fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p[1]), hi.max(p[1]))
        });
    let top = (lo.floor().max(0.0) as u32).min(h);
    let bottom = (hi.ceil().max(0.0) as u32).min(h);
    if edges.is_empty() || w == 0 || bottom <= top {
        return Runs::default();
    }
    let lines = (bottom - top) as usize * SUBS;
    let height =
        |line: usize| (top as usize + line / SUBS) as f32 + ((line % SUBS) as f32 + 0.5) / 4.0;
    let crossed = |[a, b]: &[[f32; 2]; 2]| {
        let (from, to) = (a[1].min(b[1]), a[1].max(b[1]));
        let first = |y: f32| {
            let near = ((y - top as f32) * SUBS as f32 - 0.5).ceil().max(0.0) as usize;
            let mut line = near.min(lines);
            while line > 0 && height(line - 1) >= y {
                line -= 1;
            }
            while line < lines && height(line) < y {
                line += 1;
            }
            line
        };
        first(from)..first(to)
    };
    let mut ends = vec![0usize; lines + 1];
    for edge in &edges {
        for line in crossed(edge) {
            ends[line + 1] += 1;
        }
    }
    for line in 0..lines {
        ends[line + 1] += ends[line];
    }
    let mut next = ends.clone();
    let mut crossings = vec![(0.0f32, 0i32); ends[lines]];
    for edge in &edges {
        let [a, b] = edge;
        for line in crossed(edge) {
            let x = a[0] + (height(line) - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            crossings[next[line]] = (x, if b[1] > a[1] { 1 } else { -1 });
            next[line] += 1;
        }
    }
    let mut out = Runs {
        top,
        starts: Vec::with_capacity(lines + 1),
        runs: Vec::with_capacity(crossings.len()),
    };
    out.starts.push(0);
    for line in 0..lines {
        let row = &mut crossings[ends[line]..ends[line + 1]];
        row.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in row.windows(2) {
            winding += pair[0].1;
            let (start, end) = (pair[0].0.max(0.0), pair[1].0.min(w as f32));
            if winding != 0 && end > start {
                out.runs.push([start, end]);
            }
        }
        out.starts.push(out.runs.len() as u32);
    }
    out
}
pub fn cover(
    into: &mut [f32],
    w: u32,
    h: u32,
    contours: &[Vec<[f32; 2]>],
    k: f32,
    offset: [f32; 2],
    opacity: f32,
) {
    let Runs { top, starts, runs } = runs(contours, k, offset, w, h);
    let mut row = vec![0.0f32; w as usize];
    for (y, lines) in starts.windows(SUBS + 1).step_by(SUBS).enumerate() {
        let inside = &runs[lines[0] as usize..lines[SUBS] as usize];
        if inside.is_empty() {
            continue;
        }
        for &[start, end] in inside {
            let last = (end.ceil() as usize).min(w as usize);
            for (px, cell) in row
                .iter_mut()
                .enumerate()
                .take(last)
                .skip(start.floor() as usize)
            {
                let l = start.max(px as f32);
                let r = end.min(px as f32 + 1.0);
                if r > l {
                    *cell += (r - l) / SUBS as f32;
                }
            }
        }
        let base = (top as usize + y) * w as usize;
        for (cell, to) in row.iter_mut().zip(&mut into[base..]) {
            let c = std::mem::take(cell).clamp(0.0, 1.0) * opacity;
            if c > 0.0 {
                *to += c * (1.0 - *to);
            }
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum Edge {
    #[default]
    None,
    Picture,
    Cover(Vec<(f32, Runs)>),
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pass {
    pub shift: [f32; 2],
    pub operation: Option<u32>,
    pub edge: Edge,
    pub cut: Edge,
    pub mix: f32,
}

impl CloneDeformer {
    #[must_use]
    pub fn as_pass(
        self,
        (w, h): (u32, u32),
        k: f32,
        grow: [f32; 2],
        other: bool,
        reads: &Reads<'_>,
    ) -> Option<Pass> {
        let vector = self.mode == MODE_VECTOR;
        let copies = reads.copies.filter(|_| vector);
        if copies.is_some_and(|c| c.len() > COPIES_ON_CARD) {
            return None;
        }
        let result = reads
            .result
            .filter(|_| vector)
            .map(|result| Edge::Cover(vec![(1.0, runs(result, k, grow, w, h))]));
        let drawn = |offset: [f32; 2]| match copies {
            Some(copies) => Edge::Cover(
                copies
                    .iter()
                    .map(|c| (c.opacity, runs(&c.contours, k, offset, w, h)))
                    .collect(),
            ),
            None if vector => Edge::Picture,
            None => Edge::None,
        };
        let mut pass = Pass {
            mix: self.mix,
            ..Pass::default()
        };
        match self.deformer {
            DEFORM_ALIGN => {
                let bounds = outline_bounds(copies?.iter().flat_map(|c| &c.contours), k);
                if let Some(b) = bounds {
                    pass.shift = self.align_shift(
                        [
                            b[0] + grow[0],
                            b[1] + grow[1],
                            b[2] + grow[0],
                            b[3] + grow[1],
                        ],
                        grow,
                    );
                }
                pass.edge = result
                    .unwrap_or_else(|| drawn([pass.shift[0] + grow[0], pass.shift[1] + grow[1]]));
            }
            DEFORM_ROUND => pass.edge = result?,
            _ if !other => pass.edge = drawn(grow),
            _ => {
                pass.operation = Some(self.operation);
                let Some(result) = result else {
                    pass.edge = drawn(grow);
                    if vector {
                        let frame = [
                            (w as f32 - 2.0 * grow[0]) / k.max(1e-6),
                            (h as f32 - 2.0 * grow[1]) / k.max(1e-6),
                        ];
                        let outline = reads
                            .boolean
                            .map(|shape| placed(shape, self.boolean_layer_placement, frame))
                            .filter(|outline| !outline.is_empty());
                        pass.cut = outline.map_or(Edge::Picture, |outline| {
                            Edge::Cover(vec![(1.0, runs(&outline, k, grow, w, h))])
                        });
                    }
                    return Some(pass);
                };
                pass.edge = result;
            }
        }
        Some(pass)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn plain_cover(
        into: &mut [f32],
        w: u32,
        h: u32,
        contours: &[Vec<[f32; 2]>],
        k: f32,
        offset: [f32; 2],
        opacity: f32,
    ) {
        let edges: Vec<[[f32; 2]; 2]> = contours
            .iter()
            .filter(|c| c.len() >= 3)
            .flat_map(|c| {
                (0..c.len()).map(move |i| {
                    let at = |p: [f32; 2]| [p[0] * k + offset[0], p[1] * k + offset[1]];
                    [at(c[i]), at(c[(i + 1) % c.len()])]
                })
            })
            .filter(|[a, b]| a[1] != b[1] && a.iter().chain(b).all(|v| v.is_finite()))
            .collect();
        if edges.is_empty() || w == 0 || h == 0 {
            return;
        }
        let lo_y = edges
            .iter()
            .map(|e| e[0][1].min(e[1][1]))
            .fold(f32::MAX, f32::min);
        let hi_y = edges
            .iter()
            .map(|e| e[0][1].max(e[1][1]))
            .fold(f32::MIN, f32::max);
        let (y0, y1) = (
            (lo_y.floor().max(0.0) as u32).min(h),
            (hi_y.ceil().max(0.0) as u32).min(h),
        );
        const SUBS: usize = 4;
        let mut row = vec![0.0f32; w as usize];
        let mut xs: Vec<(f32, i32)> = Vec::new();
        for y in y0..y1 {
            let mut touched = false;
            for sub in 0..SUBS {
                let sy = y as f32 + (sub as f32 + 0.5) / SUBS as f32;
                xs.clear();
                for [a, b] in &edges {
                    let (top, bottom) = (a[1].min(b[1]), a[1].max(b[1]));
                    if sy < top || sy >= bottom {
                        continue;
                    }
                    let x = a[0] + (sy - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    xs.push((x, if b[1] > a[1] { 1 } else { -1 }));
                }
                if xs.len() < 2 {
                    continue;
                }
                touched = true;
                xs.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                for pair in xs.windows(2) {
                    winding += pair[0].1;
                    if winding == 0 {
                        continue;
                    }
                    let (start, end) = (pair[0].0.max(0.0), pair[1].0.min(w as f32));
                    if end <= start {
                        continue;
                    }
                    let last = (end.ceil() as usize).min(w as usize);
                    for (px, cell) in row
                        .iter_mut()
                        .enumerate()
                        .take(last)
                        .skip(start.floor() as usize)
                    {
                        let l = start.max(px as f32);
                        let r = end.min(px as f32 + 1.0);
                        if r > l {
                            *cell += (r - l) / SUBS as f32;
                        }
                    }
                }
            }
            if !touched {
                continue;
            }
            let base = (y * w) as usize;
            for (px, c) in row.iter_mut().enumerate() {
                let c = std::mem::take(c).clamp(0.0, 1.0) * opacity;
                if c > 0.0 {
                    let to = &mut into[base + px];
                    *to += c * (1.0 - *to);
                }
            }
        }
    }

    #[test]
    fn runs_cover_every_pixel_as_testing_each_edge_does() {
        let mut seed = 7u32;
        let mut next = |span: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed >> 8) as f32 / (1 << 24) as f32 * span
        };
        let (w, h) = (61u32, 43u32);
        for case in 0..60 {
            let contours: Vec<Vec<[f32; 2]>> = (0..1 + case % 4)
                .map(|_| {
                    (0..3 + case % 9)
                        .map(|i| {
                            let p = [next(90.0) - 15.0, next(70.0) - 14.0];
                            if (case + i) % 3 == 0 {
                                p.map(f32::round)
                            } else {
                                p
                            }
                        })
                        .collect()
                })
                .collect();
            let (k, offset) = (0.5 + next(1.0), [next(6.0), next(6.0)]);
            let mut want = vec![0.25f32; (w * h) as usize];
            let mut got = want.clone();
            plain_cover(&mut want, w, h, &contours, k, offset, 0.8);
            cover(&mut got, w, h, &contours, k, offset, 0.8);
            assert!(want == got, "case {case}");
        }
        assert_eq!(runs(&[], 1.0, [0.0; 2], w, h), Runs::default());
    }
}

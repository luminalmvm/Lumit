use rayon::prelude::*;
use std::borrow::Cow;

pub struct Laid<'a> {
    pub contours: Cow<'a, [Vec<[f32; 2]>]>,
    pub offset: [f32; 2],
    pub opacity: f32,
}

#[must_use]
pub fn bits(laid: &[Laid<'_>], w: u32, h: u32, k: f32) -> Vec<u32> {
    let points: usize = laid.iter().flat_map(|l| &*l.contours).map(Vec::len).sum();
    let mut out = Vec::with_capacity(4 + laid.len() * 5 + points * 2);
    out.extend([w, h, k.to_bits()]);
    for one in laid {
        out.push(one.contours.len() as u32);
        out.extend(one.offset.map(f32::to_bits));
        out.push(one.opacity.to_bits());
        for c in &*one.contours {
            out.push(c.len() as u32);
            out.extend(c.iter().flatten().map(|v| v.to_bits()));
        }
    }
    out
}

struct Edge {
    from: [f32; 2],
    to: [f32; 2],
    laid: u32,
}

const SUBS: usize = 4;

struct Scratch {
    row: Vec<f32>,
    xs: Vec<(f32, i32)>,
}

pub fn lay(into: &mut [f32], w: u32, h: u32, laid: &[Laid<'_>], k: f32) {
    if w == 0 || h == 0 {
        return;
    }
    let mut edges: Vec<Edge> = Vec::new();
    for (n, one) in laid.iter().enumerate() {
        let at = |p: [f32; 2]| [p[0] * k + one.offset[0], p[1] * k + one.offset[1]];
        for c in one.contours.iter().filter(|c| c.len() >= 3) {
            for (a, b) in c.iter().zip(c.iter().cycle().skip(1)) {
                let (from, to) = (at(*a), at(*b));
                if from[1] != to[1] && from.iter().chain(&to).all(|v| v.is_finite()) {
                    let laid = n as u32;
                    edges.push(Edge { from, to, laid });
                }
            }
        }
    }
    let rows_of = |e: &Edge| {
        let (top, bottom) = (e.from[1].min(e.to[1]), e.from[1].max(e.to[1]));
        let first = (top.floor().max(0.0) as u32).min(h);
        first..(bottom.ceil().max(0.0) as u32).min(h)
    };
    let mut starts = vec![0u32; h as usize + 1];
    for e in &edges {
        for y in rows_of(e) {
            starts[y as usize + 1] += 1;
        }
    }
    for y in 0..h as usize {
        starts[y + 1] += starts[y];
    }
    let mut next = starts.clone();
    let mut by_row = vec![0u32; starts[h as usize] as usize];
    for (n, e) in edges.iter().enumerate() {
        for y in rows_of(e) {
            let slot = &mut next[y as usize];
            by_row[*slot as usize] = n as u32;
            *slot += 1;
        }
    }
    into.par_chunks_mut(w as usize)
        .with_min_len(8)
        .zip(starts.par_windows(2))
        .enumerate()
        .for_each_init(
            || Scratch {
                row: vec![0.0; w as usize],
                xs: Vec::new(),
            },
            |scratch, (y, (into, run))| {
                let mut mine = &by_row[run[0] as usize..run[1] as usize];
                while let Some(first) = mine.first() {
                    let n = edges[*first as usize].laid;
                    let end = mine.partition_point(|e| edges[*e as usize].laid == n);
                    let (own, rest) = mine.split_at(end);
                    let opacity = laid.get(n as usize).map_or(0.0, |l| l.opacity);
                    lay_row(into, y as f32, &edges, own, opacity, scratch);
                    mine = rest;
                }
            },
        );
}

fn lay_row(
    into: &mut [f32],
    y: f32,
    edges: &[Edge],
    own: &[u32],
    opacity: f32,
    scratch: &mut Scratch,
) {
    let Scratch { row, xs } = scratch;
    let (mut low, mut high) = (row.len(), 0usize);
    for sub in 0..SUBS {
        let sy = y + (sub as f32 + 0.5) / SUBS as f32;
        xs.clear();
        for e in own {
            let Edge { from, to, .. } = &edges[*e as usize];
            let (top, bottom) = (from[1].min(to[1]), from[1].max(to[1]));
            if sy < top || sy >= bottom {
                continue;
            }
            let x = from[0] + (sy - from[1]) / (to[1] - from[1]) * (to[0] - from[0]);
            xs.push((x, if to[1] > from[1] { 1 } else { -1 }));
        }
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut winding = 0;
        for pair in xs.windows(2) {
            winding += pair[0].1;
            if winding == 0 {
                continue;
            }
            let (start, end) = (pair[0].0.max(0.0), pair[1].0.min(into.len() as f32));
            if end <= start {
                continue;
            }
            let first = start.floor() as usize;
            let last = (end.ceil() as usize).min(into.len());
            (low, high) = (low.min(first), high.max(last));
            for (px, cell) in row.iter_mut().enumerate().take(last).skip(first) {
                let l = start.max(px as f32);
                let r = end.min(px as f32 + 1.0);
                if r > l {
                    *cell += (r - l) / SUBS as f32;
                }
            }
        }
    }
    if low >= high {
        return;
    }
    for (to, c) in into[low..high].iter_mut().zip(&mut row[low..high]) {
        let c = std::mem::take(c).clamp(0.0, 1.0) * opacity;
        if c > 0.0 {
            *to += c * (1.0 - *to);
        }
    }
}

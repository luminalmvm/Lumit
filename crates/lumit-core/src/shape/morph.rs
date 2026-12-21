use std::borrow::Cow;

use super::geometry::{dist, flatten_path};
use super::modifier::{ModifierKind, Morph, ShapeEntry, ShapeModifier};
use super::{colour, ShapeItem};
use crate::anim::Property;
use crate::mask::{BezierPath, Vertex};
use crate::model::LinearColour;

const POINTS: usize = 64;

fn is_morph(entry: &ShapeEntry) -> bool {
    matches!(entry, ShapeEntry::Modifier(m) if !m.hidden && matches!(m.kind, ModifierKind::Morph(_)))
}

fn has_morph(entries: &[ShapeEntry]) -> bool {
    entries.iter().any(|e| match e {
        ShapeEntry::Group(g) => !g.hidden && has_morph(&g.entries),
        _ => is_morph(e),
    })
}

#[must_use]
pub(super) fn resolved(entries: &[ShapeEntry], t: f64) -> Cow<'_, [ShapeEntry]> {
    if !has_morph(entries) {
        return Cow::Borrowed(entries);
    }
    let mut out = entries.to_vec();
    resolve(&mut out, t);
    Cow::Owned(out)
}

fn resolve(entries: &mut Vec<ShapeEntry>, t: f64) {
    for entry in entries.iter_mut() {
        if let ShapeEntry::Group(g) = entry {
            resolve(&mut g.entries, t);
        }
    }
    while let Some(at) = entries.iter().position(is_morph) {
        let ShapeEntry::Modifier(modifier) = entries.remove(at) else {
            return;
        };
        let ModifierKind::Morph(morph) = modifier.kind else {
            return;
        };
        let mut shapes: Vec<Vec<ShapeItem>> = Vec::new();
        let mut kept: Vec<ShapeEntry> = Vec::new();
        let mut first = None;
        let mut joinable = false;
        for entry in entries.drain(..at) {
            match entry {
                ShapeEntry::Item(item) if !item.hidden => {
                    first.get_or_insert(kept.len());
                    match shapes.last_mut() {
                        Some(run) if joinable && item.combine != 0 => run.push(item),
                        _ => shapes.push(vec![item]),
                    }
                    joinable = true;
                }
                other => {
                    joinable = false;
                    kept.push(other);
                }
            }
        }
        if let Some(first) = first {
            let art = morphed(&morph, shapes, t);
            kept.splice(first..first, art.into_iter().map(ShapeEntry::Item));
        }
        entries.splice(0..0, kept);
    }
}

pub struct Found<'a> {
    pub morph: &'a ShapeModifier,
    pub shapes: Vec<Vec<&'a ShapeItem>>,
    pub first: bool,
}

#[must_use]
pub fn found(entries: &[ShapeEntry]) -> Vec<Found<'_>> {
    let mut out = Vec::new();
    let mut shapes: Vec<Vec<&ShapeItem>> = Vec::new();
    let mut joinable = false;
    let mut first = true;
    for entry in entries {
        match entry {
            ShapeEntry::Item(item) if !item.hidden => {
                match shapes.last_mut() {
                    Some(run) if joinable && item.combine != 0 => run.push(item),
                    _ => shapes.push(vec![item]),
                }
                joinable = true;
            }
            ShapeEntry::Modifier(m) if is_morph(entry) => {
                out.push(Found {
                    morph: m,
                    shapes: std::mem::take(&mut shapes),
                    first,
                });
                first = false;
                joinable = false;
            }
            ShapeEntry::Group(g) if !g.hidden => {
                out.extend(found(&g.entries));
                joinable = false;
            }
            _ => joinable = false,
        }
    }
    out
}

#[must_use]
pub fn stage(mix: f64, count: usize) -> (usize, f64) {
    let last = count.saturating_sub(1);
    let mix = if mix.is_finite() {
        mix.clamp(0.0, last as f64)
    } else {
        0.0
    };
    let k = (mix.floor() as usize).min(last);
    (k, mix - k as f64)
}

#[must_use]
pub fn contours(
    a: &[&ShapeItem],
    b: &[&ShapeItem],
    t: f64,
    turn: f64,
) -> Vec<(BezierPath, BezierPath)> {
    (0..a.len().max(b.len()))
        .filter_map(|i| {
            let pa = a.get(i).map(|x| x.path_at(t).into_owned());
            let pb = b.get(i).map(|x| x.path_at(t).into_owned());
            let (pa, pb) = match (pa, pb) {
                (Some(pa), Some(pb)) => (pa, pb),
                (Some(pa), None) => {
                    let point = point_of(&pa);
                    (pa, point)
                }
                (None, Some(pb)) => (point_of(&pb), pb),
                (None, None) => return None,
            };
            Some(aligned(&pa, &pb, turn))
        })
        .collect()
}

#[must_use]
pub fn turn_at(morph: &Morph, t: f64) -> f64 {
    let turn = morph.offset.value_at(t) / 360.0;
    if turn.is_finite() {
        turn
    } else {
        0.0
    }
}

fn morphed(morph: &Morph, shapes: Vec<Vec<ShapeItem>>, t: f64) -> Vec<ShapeItem> {
    let first = shapes.first().and_then(|s| s.first());
    let ends = first.and_then(|i| i.stroke_ends.clone());
    let mut items = blended(morph, shapes, t);
    for item in &mut items {
        item.stroke_ends.clone_from(&ends);
    }
    items
}

fn blended(morph: &Morph, shapes: Vec<Vec<ShapeItem>>, t: f64) -> Vec<ShapeItem> {
    let (k, u) = stage(morph.mix.value_at(t), shapes.len());
    let mut rest = shapes.into_iter().skip(k);
    let a = rest.next().unwrap_or_default();
    let Some(b) = rest.next().filter(|_| u > 0.0) else {
        return a;
    };
    let (ra, rb): (Vec<&ShapeItem>, Vec<&ShapeItem>) = (a.iter().collect(), b.iter().collect());
    contours(&ra, &rb, t, turn_at(morph, t))
        .into_iter()
        .enumerate()
        .filter_map(|(i, (pa, pb))| {
            let (ia, ib) = (a.get(i), b.get(i));
            let near = if u < 0.5 { ia.or(ib) } else { ib.or(ia) };
            let mut item = near?.clone();
            item.path = lerped(&pa, &pb, u);
            item.path_keys.clear();
            item.primitive = None;
            if i == 0 {
                item.combine = 0;
                if let (Some(ia), Some(ib)) = (ia, ib) {
                    paint(&mut item, ia, ib, u, t);
                }
            }
            Some(item)
        })
        .collect()
}

#[must_use]
pub fn painted(a: &ShapeItem, b: &ShapeItem, u: f64, t: f64) -> ShapeItem {
    let mut item = if u < 0.5 { a.clone() } else { b.clone() };
    paint(&mut item, a, b, u, t);
    item
}

fn paint(item: &mut ShapeItem, a: &ShapeItem, b: &ShapeItem, u: f64, t: f64) {
    let lerp = |x: f64, y: f64| x + (y - x) * u;
    let pair = |x: Option<&[Property; 4]>, y: Option<&[Property; 4]>| {
        let (x, y) = (x.map(|c| colour::at(c, t)), y.map(|c| colour::at(c, t)));
        let clear = |c: LinearColour| LinearColour([c.0[0], c.0[1], c.0[2], 0.0]);
        let (x, y) = match (x, y) {
            (Some(x), Some(y)) => (x, y),
            (Some(x), None) => (x, clear(x)),
            (None, Some(y)) => (clear(y), y),
            (None, None) => return None,
        };
        let rgb = crate::oklab::mix(
            [x.0[0], x.0[1], x.0[2]],
            [y.0[0], y.0[1], y.0[2]],
            u as f32,
            crate::oklab::OKLAB,
        );
        let alpha = lerp(f64::from(x.0[3]), f64::from(y.0[3])) as f32;
        Some(colour::still(LinearColour([rgb[0], rgb[1], rgb[2], alpha])))
    };
    item.fill = pair(a.fill_shown(), b.fill_shown());
    item.stroke = pair(a.stroke_shown(), b.stroke_shown());
    let width = |x: &ShapeItem| match x.stroke_shown() {
        Some(_) => x.stroke_width.value_at(t).max(0.0),
        None => 0.0,
    };
    item.stroke_width = Property::fixed(lerp(width(a), width(b)));
    item.opacity = Property::fixed(lerp(a.opacity.value_at(t), b.opacity.value_at(t)));
    item.fill_hidden = false;
    item.stroke_hidden = false;
}

fn point_of(path: &BezierPath) -> BezierPath {
    let n = path.vertices.len().max(1) as f64;
    let (x, y) = path
        .vertices
        .iter()
        .fold((0.0, 0.0), |(x, y), v| (x + v.pos.0 / n, y + v.pos.1 / n));
    let still = Vertex {
        pos: (x, y),
        tan_in: (0.0, 0.0),
        tan_out: (0.0, 0.0),
    };
    BezierPath {
        vertices: vec![still; 2],
        closed: path.closed,
    }
}

fn segments(path: &BezierPath) -> usize {
    let n = path.vertices.len();
    if path.closed {
        n
    } else {
        n.saturating_sub(1)
    }
}

fn even(path: &BezierPath, pieces: usize) -> BezierPath {
    let segs = segments(path);
    if segs == 0 || pieces < segs {
        return path.clone();
    }
    let line = flatten_path(path);
    let lengths: Vec<f64> = line
        .windows(2)
        .collect::<Vec<_>>()
        .chunks(16)
        .map(|steps| steps.iter().map(|w| dist(w[0], w[1])).sum())
        .collect();
    let mut counts = vec![1usize; segs];
    for _ in segs..pieces {
        let mut longest = 0;
        let mut most = f64::MIN;
        for (i, (&length, &count)) in lengths.iter().zip(&counts).enumerate() {
            let piece = length / count as f64;
            if piece > most {
                most = piece;
                longest = i;
            }
        }
        if let Some(count) = counts.get_mut(longest) {
            *count += 1;
        }
    }
    crate::mask::split_segments(path, &counts)
}

fn reversed(path: &BezierPath) -> BezierPath {
    BezierPath {
        vertices: path
            .vertices
            .iter()
            .rev()
            .map(|v| Vertex {
                pos: v.pos,
                tan_in: v.tan_out,
                tan_out: v.tan_in,
            })
            .collect(),
        closed: path.closed,
    }
}

fn centre(vertices: &[Vertex]) -> (f64, f64) {
    let n = vertices.len().max(1) as f64;
    vertices
        .iter()
        .fold((0.0, 0.0), |(x, y), v| (x + v.pos.0 / n, y + v.pos.1 / n))
}

fn area(vertices: &[Vertex]) -> f64 {
    (0..vertices.len())
        .map(|i| {
            let (a, b) = (vertices[i].pos, vertices[(i + 1) % vertices.len()].pos);
            a.0 * b.1 - b.0 * a.1
        })
        .sum()
}

fn travel(a: &[Vertex], b: &[Vertex], shift: usize) -> f64 {
    let (ca, cb) = (centre(a), centre(b));
    let n = b.len().max(1);
    a.iter()
        .enumerate()
        .map(|(i, p)| {
            let q = b[(i + shift) % n].pos;
            let (dx, dy) = (
                (p.pos.0 - ca.0) - (q.0 - cb.0),
                (p.pos.1 - ca.1) - (q.1 - cb.1),
            );
            dx * dx + dy * dy
        })
        .sum()
}

fn mixed(p: &Vertex, q: &Vertex, f: f64) -> Vertex {
    let mix = |a: (f64, f64), b: (f64, f64)| (a.0 + (b.0 - a.0) * f, a.1 + (b.1 - a.1) * f);
    Vertex {
        pos: mix(p.pos, q.pos),
        tan_in: mix(p.tan_in, q.tan_in),
        tan_out: mix(p.tan_out, q.tan_out),
    }
}

fn turned(vertices: &[Vertex], by: f64) -> Vec<Vertex> {
    let n = vertices.len();
    if n == 0 {
        return Vec::new();
    }
    let by = by.rem_euclid(n as f64);
    let (k, f) = (by.floor() as usize, by.fract());
    (0..n)
        .map(|i| mixed(&vertices[(i + k) % n], &vertices[(i + k + 1) % n], f))
        .collect()
}

#[must_use]
pub fn lerped(a: &BezierPath, b: &BezierPath, u: f64) -> BezierPath {
    BezierPath {
        vertices: a
            .vertices
            .iter()
            .zip(&b.vertices)
            .map(|(p, q)| mixed(p, q, u))
            .collect(),
        closed: a.closed,
    }
}

#[must_use]
pub fn aligned(a: &BezierPath, b: &BezierPath, turn: f64) -> (BezierPath, BezierPath) {
    if a.closed && !b.closed {
        let (pb, pa) = aligned(b, a, -turn);
        return (pa, pb);
    }
    if a.vertices.is_empty() || b.vertices.is_empty() {
        return (a.clone(), b.clone());
    }
    let pieces = segments(a).max(segments(b)).max(POINTS);
    let pa = even(a, pieces);
    let mut pb = even(b, pieces);
    if b.closed {
        if a.closed && area(&pa.vertices) * area(&pb.vertices) < 0.0 {
            pb = reversed(&pb);
        }
        let ways = if a.closed {
            vec![pb]
        } else {
            vec![pb.clone(), reversed(&pb)]
        };
        let mut best = (f64::MAX, 0, 0);
        for (w, way) in ways.iter().enumerate() {
            for shift in 0..way.vertices.len() {
                let cost = travel(&pa.vertices, &way.vertices, shift);
                if cost < best.0 {
                    best = (cost, w, shift);
                }
            }
        }
        let way = ways.get(best.1).map_or(&[][..], |w| &w.vertices[..]);
        let mut vertices = turned(way, best.2 as f64 + turn * way.len() as f64);
        if !a.closed {
            if let Some(&seam) = vertices.first() {
                vertices.push(seam);
            }
        }
        pb = BezierPath {
            vertices,
            closed: true,
        };
    } else if travel(&pa.vertices, &reversed(&pb).vertices, 0)
        < travel(&pa.vertices, &pb.vertices, 0)
    {
        pb = reversed(&pb);
    }
    let closed = a.closed && b.closed;
    (
        BezierPath {
            vertices: pa.vertices,
            closed,
        },
        BezierPath {
            vertices: pb.vertices,
            closed,
        },
    )
}

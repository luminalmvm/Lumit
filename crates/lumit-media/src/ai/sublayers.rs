//! A top-level layer cut along its sublayers.
//!
//! # In plain terms
//!
//! The PDF's drawing of a top-level layer is one stretch of instructions, with
//! nothing in it to say where one sublayer ends and the next begins.
//! Illustrator's own copy (see `private`) does say, but it is not what is
//! drawn. So the two are laid side by side: each painted object of the
//! private copy, with where its outline starts, against each painting
//! instruction of the PDF, with where the path it paints starts. Both run
//! bottom to top in the same order, so the longest chain of pairs that start
//! at the same point, in order on both sides, is the same objects found twice
//! ([`align`]). A group drawn as a picture of its own (a form, in PDF terms,
//! which a group with an opacity or a blend mode becomes) is looked into, and
//! its paths count.
//!
//! What the chain leaves unpaired lies between two sure pairs: an
//! instruction there goes with the sublayer the objects around it are in.
//! When that is not plain, because the unpaired objects on the other side are
//! from two sublayers, the layer is not cut and comes in whole. So does a
//! layer where too little pairs up.
//!
//! Each instruction then belongs to a sublayer, or to the innermost layer
//! holding all of a form's objects. Consecutive instructions of one sublayer
//! in one blend mode are a piece, and a piece is drawn as a run of one blend
//! mode is: the page drawn again with every other piece's painting taken out.

use hayro::hayro_syntax::object::{Array, Dict, Name, Stream};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Affine, Point};

use super::private::{Leaf, Tree};
use super::runs::{self, Op, Paint};

/// How near two points must be to be the same, in points. The PDF writes
/// three decimals and the private copy many more.
const NEAR: f64 = 0.02;

/// The most candidates a point is paired with. A drawing of many copies of one
/// shape has many objects starting at one point, and only the nearest few in
/// order matter.
const MOST_CANDIDATES: usize = 48;

/// How deep forms are looked into.
const MOST_DEPTH: usize = 8;

/// The most painting instructions looked at, forms included.
const MOST_LEAVES: usize = 1 << 21;

/// Where each of a list of painted things starts, `None` for one with no path.
pub(super) type Starts = Vec<Option<Point>>;

/// A pair of an object of Illustrator's copy and a point of the PDF's.
type Pair = (usize, usize);

/// The share of objects that must pair up, on the side that has fewer, for a
/// layer to be cut.
const ENOUGH: f64 = 0.5;

/// Where each painting instruction of the page paints, by its index through
/// [`runs::ops`]: the start of each path, forms looked into, and `None` for
/// what has no path, a picture, a shading or text.
pub(super) fn painted_points(
    page: &Page<'_>,
    data: &[u8],
    ops: &[Op],
) -> std::collections::HashMap<usize, Vec<Option<Point>>> {
    let mut out = std::collections::HashMap::new();
    let mut budget = MOST_LEAVES;
    walk(
        data,
        ops,
        &page.resources().x_objects,
        Affine::IDENTITY,
        0,
        &mut budget,
        &mut |index, points| {
            out.entry(index).or_insert_with(Vec::new).extend(points);
        },
    );
    out
}

/// Walk `ops`, telling `found` each painting instruction's index and where it
/// paints.
fn walk(
    data: &[u8],
    ops: &[Op],
    x_objects: &Dict<'_>,
    start: Affine,
    depth: usize,
    budget: &mut usize,
    found: &mut dyn FnMut(usize, Vec<Option<Point>>),
) {
    let mut ctm = start;
    let mut saved: Vec<Affine> = Vec::new();
    let mut first: Option<Point> = None;
    for (index, op) in ops.iter().enumerate() {
        if *budget == 0 {
            return;
        }
        let name = op.name(data);
        match name {
            b"q" => saved.push(ctm),
            b"Q" => ctm = saved.pop().unwrap_or(start),
            b"cm" => {
                if let [a, b, c, d, e, f] = op.numbers(data).as_slice() {
                    ctm *= Affine::new([*a, *b, *c, *d, *e, *f]);
                }
            }
            b"m" | b"re" => {
                if first.is_none() {
                    if let [x, y, ..] = op.numbers(data).as_slice() {
                        first = Some(ctm * Point::new(*x, *y));
                    }
                }
            }
            b"n" => first = None,
            b"f" | b"F" | b"f*" | b"S" | b"s" | b"B" | b"B*" | b"b" | b"b*" => {
                *budget -= 1;
                found(index, vec![first.take()]);
            }
            b"Do" => {
                *budget -= 1;
                let inside = op
                    .last_name
                    .and_then(|(from, to)| data.get(from..to))
                    .and_then(|key| x_objects.get::<Stream<'_>>(key))
                    .filter(|_| depth < MOST_DEPTH)
                    .and_then(|form| form_points(&form, ctm, depth, budget));
                found(index, inside.unwrap_or_else(|| vec![None]));
            }
            _ if runs::paints(name) => {
                *budget -= 1;
                found(index, vec![None]);
            }
            _ => {}
        }
    }
}

/// Where the paths inside a form start, or `None` for a picture.
fn form_points(
    form: &Stream<'_>,
    ctm: Affine,
    depth: usize,
    budget: &mut usize,
) -> Option<Vec<Option<Point>>> {
    let dict = form.dict();
    if dict.get::<Name<'_>>("Subtype")?.as_str() != "Form" {
        return None;
    }
    let matrix = dict
        .get::<Array<'_>>("Matrix")
        .map(|m| m.iter::<f64>().collect::<Vec<f64>>())
        .and_then(|m| <[f64; 6]>::try_from(m).ok())
        .map_or(Affine::IDENTITY, Affine::new);
    let data = form.decoded().ok()?;
    let ops = runs::ops(&data)?;
    let x_objects = dict
        .get::<Dict<'_>>("Resources")
        .and_then(|r| r.get::<Dict<'_>>("XObject"))
        .unwrap_or_default();
    let mut points = Vec::new();
    walk(
        &data,
        &ops,
        &x_objects,
        ctm * matrix,
        depth + 1,
        budget,
        &mut |_, found| points.extend(found),
    );
    if points.is_empty() {
        points.push(None);
    }
    Some(points)
}

/// The longest chain of pairs `(i, j)`, rising on both sides, where `a[i]`
/// and `b[j]` start at the same point, as Hunt and Szymanski find it.
pub(super) fn align(a: &[Option<Point>], b: &[Option<Point>]) -> Vec<(usize, usize)> {
    let cell = |p: Point| ((p.x / NEAR).floor() as i64, (p.y / NEAR).floor() as i64);
    let mut grid: std::collections::HashMap<(i64, i64), Vec<usize>> =
        std::collections::HashMap::new();
    for (j, point) in b.iter().enumerate() {
        if let Some(p) = point {
            grid.entry(cell(*p)).or_default().push(j);
        }
    }
    // `tails[k]` is the pair ending the best chain of k + 1 pairs found so
    // far, held as an index into `pairs`, and `back` leads down each chain.
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    let mut back: Vec<Option<usize>> = Vec::new();
    let mut tails: Vec<usize> = Vec::new();
    for (i, point) in a.iter().enumerate() {
        let Some(p) = point else {
            continue;
        };
        let (cx, cy) = cell(*p);
        let mut candidates: Vec<usize> = Vec::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if let Some(list) = grid.get(&(cx + dx, cy + dy)) {
                    candidates.extend(list.iter().copied().filter(|&j| {
                        b.get(j)
                            .copied()
                            .flatten()
                            .is_some_and(|q| (q - *p).hypot() <= NEAR)
                    }));
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        // Past where the chain has got to, the nearest first.
        let reached = tails
            .last()
            .and_then(|t| pairs.get(*t))
            .map_or(0, |(_, j)| *j);
        let from = candidates.partition_point(|&j| j < reached);
        let mut chosen: Vec<usize> = candidates
            .iter()
            .skip(from.saturating_sub(MOST_CANDIDATES / 2))
            .take(MOST_CANDIDATES)
            .copied()
            .collect();
        // Highest first, so one object never pairs twice.
        chosen.reverse();
        for j in chosen {
            let k = tails.partition_point(|&t| pairs.get(t).is_some_and(|(_, tj)| *tj < j));
            let below = k.checked_sub(1).and_then(|k| tails.get(k).copied());
            pairs.push((i, j));
            back.push(below);
            let new = pairs.len() - 1;
            match tails.get_mut(k) {
                Some(tail) => *tail = new,
                None => tails.push(new),
            }
        }
    }
    let mut chain = Vec::new();
    let mut at = tails.last().copied();
    while let Some(index) = at {
        if let Some(pair) = pairs.get(index) {
            chain.push(*pair);
        }
        at = back.get(index).copied().flatten();
    }
    chain.reverse();
    chain
}

/// A piece of a top-level layer: the layer it belongs to, counted through
/// [`Tree::nodes`], and its blend mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Piece {
    pub node: usize,
    pub blend: String,
}

/// The PDF's side of `paints`, flattened: where each of their paths starts,
/// forms looked into, and which of `paints` each is from.
pub(super) fn flattened(
    paints: &[Paint],
    points: &std::collections::HashMap<usize, Vec<Option<Point>>>,
) -> (Starts, Vec<usize>) {
    let mut b: Starts = Vec::new();
    let mut of: Vec<usize> = Vec::new();
    for (at, paint) in paints.iter().enumerate() {
        let list = points.get(&paint.op).map_or(&[None][..], Vec::as_slice);
        for point in list {
            b.push(*point);
            of.push(at);
        }
    }
    (b, of)
}

/// What holds each of `b`, the PDF's side of top-level layer `top`: `by` of
/// the object it pairs with, and for one left unpaired, of the objects left
/// unpaired beside it when they agree. When they don't, `strict` gives up,
/// and otherwise it goes with the object below. `None` when too little pairs.
pub(super) fn owners(
    tree: &Tree,
    top: usize,
    b: &[Option<Point>],
    shift: (f64, f64),
    by: impl Fn(&Leaf) -> usize,
    strict: bool,
) -> Option<Vec<Option<usize>>> {
    let leaves: Vec<_> = tree
        .leaves
        .iter()
        .filter(|leaf| tree.top(leaf.node) == top)
        .collect();
    let a: Vec<Option<Point>> = leaves
        .iter()
        .map(|leaf| leaf.at.map(|[x, y]| Point::new(x + shift.0, y + shift.1)))
        .collect();
    let chain = align(&a, b);
    let sure = |side: &[Option<Point>]| side.iter().filter(|p| p.is_some()).count();
    let fewer = sure(&a).min(sure(b));
    if fewer == 0 || (chain.len() as f64) < ENOUGH * fewer as f64 {
        return None;
    }

    let node_of = |i: usize| leaves.get(i).map(|leaf| by(leaf));
    let mut owner: Vec<Option<usize>> = vec![None; b.len()];
    for (i, j) in &chain {
        *owner.get_mut(*j)? = node_of(*i);
    }
    let mut anchors: Vec<(Option<Pair>, Option<Pair>)> = Vec::new();
    anchors.push((None, chain.first().copied()));
    for pair in chain.windows(2) {
        anchors.push((pair.first().copied(), pair.get(1).copied()));
    }
    anchors.push((chain.last().copied(), None));
    for (below, above) in anchors {
        let (a_from, b_from) = below.map_or((0, 0), |(i, j)| (i + 1, j + 1));
        let (a_to, b_to) = above.unwrap_or((a.len(), b.len()));
        if b_from >= b_to {
            continue;
        }
        // What holds the objects left unpaired here, leaving out those
        // switched off, which the PDF may not draw at all.
        let mut between: Vec<usize> = (a_from..a_to)
            .filter(|i| leaves.get(*i).is_some_and(|leaf| tree.shown(leaf.node)))
            .filter_map(node_of)
            .collect();
        between.sort_unstable();
        between.dedup();
        let left = below.and_then(|(i, _)| node_of(i));
        let right = above.and_then(|(i, _)| node_of(i));
        let side = match between.as_slice() {
            [] => left.or(right),
            [one] => Some(*one),
            _ if strict => None,
            _ => left.or(right),
        };
        if strict && side.is_none() {
            return None;
        }
        for slot in owner.get_mut(b_from..b_to)? {
            *slot = side;
        }
    }
    Some(owner)
}

/// The pieces of top-level layer `top`, bottom first, and which piece each of
/// `paints` is in. `None` when the layer can't be cut with certainty.
///
/// `points` is where each painting instruction paints, from
/// [`painted_points`], and `shift` takes the private copy's points to the
/// page's.
pub(super) fn pieces(
    tree: &Tree,
    top: usize,
    paints: &[Paint],
    points: &std::collections::HashMap<usize, Vec<Option<Point>>>,
    shift: (f64, f64),
) -> Option<(Vec<Piece>, Vec<usize>)> {
    let (b, of) = flattened(paints, points);
    let owner = owners(tree, top, &b, shift, |leaf| leaf.node, true)?;

    // Each instruction's layer: the one holding all its points.
    let mut layer_of: Vec<Option<usize>> = vec![None; paints.len()];
    for (j, node) in owner.iter().enumerate() {
        let node = (*node)?;
        let slot = layer_of.get_mut(*of.get(j)?)?;
        *slot = Some(slot.map_or(node, |held| tree.common(held, node)));
    }
    let mut list: Vec<Piece> = Vec::new();
    let mut which = Vec::with_capacity(paints.len());
    for (paint, node) in paints.iter().zip(layer_of) {
        let piece = Piece {
            node: node?,
            blend: paint.blend.clone(),
        };
        if list.last() != Some(&piece) {
            list.push(piece);
        }
        which.push(list.len() - 1);
    }
    Some((list, which))
}

/// How far the private copy's points sit from the page's: the shift that most
/// of the first objects of each top-level layer agree on. Illustrator measures
/// both from the same corner, so this is nearly always nothing.
pub(super) fn shift(pairs: &[(Starts, Starts)]) -> Option<(f64, f64)> {
    const FIRST: usize = 64;
    let mut votes: std::collections::HashMap<(i64, i64), usize> = std::collections::HashMap::new();
    for (a, b) in pairs {
        for p in a.iter().flatten().take(FIRST) {
            for q in b.iter().flatten().take(FIRST) {
                let key = (
                    ((q.x - p.x) * 10.0).round() as i64,
                    ((q.y - p.y) * 10.0).round() as i64,
                );
                *votes.entry(key).or_default() += 1;
            }
        }
    }
    let none = votes.get(&(0, 0)).copied().unwrap_or(0);
    let ((x, y), count) = votes
        .into_iter()
        .max_by_key(|(key, count)| (*count, -key.0.abs() - key.1.abs()))?;
    // No shift wins any close call: a small drawing has few starts to vote.
    if none > 0 && none * 2 >= count {
        return Some((0.0, 0.0));
    }
    (count >= 3).then(|| (x as f64 / 10.0, y as f64 / 10.0))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::private::{Kind, Leaf, Node};
    use super::*;

    fn p(x: f64, y: f64) -> Option<Point> {
        Some(Point::new(x, y))
    }

    #[test]
    fn the_chain_pairs_the_same_starts_in_order() {
        let a = [p(0.0, 0.0), p(1.0, 1.0), None, p(2.0, 2.0), p(3.0, 3.0)];
        let b = [
            p(0.0, 0.001),
            p(9.0, 9.0),
            p(2.0, 2.0),
            p(1.0, 1.0),
            p(3.0, 3.0),
        ];
        let chain = align(&a, &b);
        assert_eq!(chain.len(), 3);
        assert_eq!(chain.first(), Some(&(0, 0)));
        assert_eq!(chain.last(), Some(&(4, 4)));
        assert!(chain.windows(2).all(|w| w[0].0 < w[1].0 && w[0].1 < w[1].1));
    }

    #[test]
    fn repeated_starts_pair_one_to_one() {
        let a = vec![p(5.0, 5.0); 4];
        let b = vec![p(5.0, 5.0); 6];
        assert_eq!(align(&a, &b).len(), 4);
    }

    fn tree() -> Tree {
        let node = |name: &str, parent| Node {
            name: name.to_owned(),
            visible: true,
            parent,
            kind: Kind::Layer,
        };
        let leaf = |node, x: f64| Leaf {
            node,
            object: node,
            at: Some([x, 0.0]),
        };
        Tree {
            nodes: vec![node("Top", None), node("A", Some(0)), node("B", Some(0))],
            leaves: vec![leaf(1, 1.0), leaf(1, 2.0), leaf(2, 3.0), leaf(2, 4.0)],
        }
    }

    fn paint(op: usize, blend: &str) -> Paint {
        Paint {
            op,
            blend: blend.to_owned(),
        }
    }

    #[test]
    fn instructions_go_with_their_sublayer_and_extras_with_the_object_below() {
        let paints = [
            paint(0, "Normal"),
            paint(1, "Normal"),
            paint(2, "Normal"),
            paint(3, "Screen"),
            paint(4, "Screen"),
            paint(5, "Screen"),
        ];
        let points = [
            (0, vec![p(1.0, 0.0)]),
            (1, vec![p(2.0, 0.0)]),
            // A second fill of the same object, as an appearance gives.
            (2, vec![p(2.0, 0.0)]),
            (3, vec![p(3.0, 0.0)]),
            // A form holding both of B's objects... and one of A's.
            (4, vec![p(4.0, 0.0)]),
            (5, vec![None]),
        ]
        .into_iter()
        .collect();
        let (list, which) = pieces(&tree(), 0, &paints, &points, (0.0, 0.0)).unwrap();
        assert_eq!(
            list,
            [
                Piece {
                    node: 1,
                    blend: "Normal".to_owned()
                },
                Piece {
                    node: 2,
                    blend: "Screen".to_owned()
                }
            ]
        );
        assert_eq!(which, [0, 0, 0, 1, 1, 1]);
    }

    #[test]
    fn a_form_across_sublayers_goes_with_the_layer_holding_both() {
        let paints = [paint(0, "Normal"), paint(1, "Normal")];
        let points = [
            (0, vec![p(1.0, 0.0), p(2.0, 0.0), p(3.0, 0.0)]),
            (1, vec![p(4.0, 0.0)]),
        ]
        .into_iter()
        .collect();
        let (list, which) = pieces(&tree(), 0, &paints, &points, (0.0, 0.0)).unwrap();
        assert_eq!(list.iter().map(|p| p.node).collect::<Vec<_>>(), [0, 2]);
        assert_eq!(which, [0, 1]);
    }

    #[test]
    fn a_layer_that_hardly_pairs_is_not_cut() {
        let paints = [paint(0, "Normal"), paint(1, "Normal")];
        let points = [(0, vec![p(7.0, 7.0)]), (1, vec![p(8.0, 8.0)])]
            .into_iter()
            .collect();
        assert!(pieces(&tree(), 0, &paints, &points, (0.0, 0.0)).is_none());
    }

    #[test]
    fn unpaired_objects_of_two_sublayers_leave_the_layer_whole() {
        let paints = [paint(0, "Normal"), paint(1, "Normal"), paint(2, "Normal")];
        // Only the first and last pair: between them, objects of A and B and
        // an instruction that could be either.
        let points = [
            (0, vec![p(1.0, 0.0)]),
            (1, vec![None]),
            (2, vec![p(4.0, 0.0)]),
        ]
        .into_iter()
        .collect();
        assert!(pieces(&tree(), 0, &paints, &points, (0.0, 0.0)).is_none());
    }

    #[test]
    fn the_shift_is_what_most_starts_agree_on() {
        let a = vec![p(0.0, 0.0), p(10.0, 0.0), p(20.0, 5.0), p(1.0, 1.0)];
        let b: Vec<_> = a
            .iter()
            .map(|q| q.map(|q| q + hayro::kurbo::Vec2::new(3.0, -2.0)))
            .collect();
        assert_eq!(shift(&[(a, b)]), Some((3.0, -2.0)));
    }
}

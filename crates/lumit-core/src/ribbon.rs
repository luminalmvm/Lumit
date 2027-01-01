use crate::motion_path::{add, dist, dot, lerp, scale, sub, Point};

const FACE: f64 = 0.17;
const TURN: f64 = 0.22;
const HOLD: f64 = 8.0;
const UP: Point = [0.03, -1.0, 0.0];
const EDGE: f64 = 0.66;
const ROWS_ACROSS: f64 = 13.0;
const FEWEST: usize = 24;
const MOST: usize = 840;
const ROUNDS: usize = 9;
const PASSES: usize = 26;
const FULL: f64 = std::f64::consts::TAU;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Way {
    pub points: Vec<Point>,
    pub along: Vec<f64>,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Lay {
    pub width: f64,
    pub twist: f64,
    pub curl: f64,
    pub spare: f64,
    pub turned: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Row {
    pub at: Point,
    pub ahead: Point,
    pub across: Point,
    pub along: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ribbon {
    pub rows: Vec<Row>,
    pub length: f64,
    pub closed: bool,
    pub front: f64,
    marks: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Default)]
struct Even {
    points: Vec<Point>,
    along: Vec<f64>,
    held: Vec<Point>,
    length: f64,
}

impl Ribbon {
    #[must_use]
    pub fn of(way: &Way, lay: &Lay, roll: &dyn Fn(f64) -> f64) -> Option<Self> {
        let sound = |p: &Point| p.iter().all(|v| v.is_finite());
        let width = lay.width;
        if way.points.len() < 2
            || way.points.len() != way.along.len()
            || !way.points.iter().all(sound)
            || !(width.is_finite() && width > 0.0)
        {
            return None;
        }
        let closed = way.closed;
        let twist = if closed { lay.twist.round() } else { lay.twist };
        let laid = settled(way, width, twist, roll)?;
        let last = laid.points.len() - 1;
        let step = laid.length / last as f64;
        let (ahead, up) = stood(&laid, (closed, width, 0.0), roll);
        let front = faces(&laid.points, &ahead, &up) * if lay.turned { -1.0 } else { 1.0 };
        let (ahead, across) = stood(&laid, (closed, width, twist), roll);
        let marks = (0..=last)
            .map(|i| [laid.along[i], i as f64 * step])
            .collect();
        let points = waved(&laid, (&ahead, &across), (closed, width, lay.curl));
        let mut rows: Vec<Row> = (0..=last)
            .map(|i| Row {
                at: points[i],
                ahead: ahead[i],
                across: across[i],
                along: i as f64 * step,
            })
            .collect();
        if !closed && lay.spare > 0.0 {
            carry_on(&mut rows, lay.spare, (step * 3.0).max(width / 5.0));
        }
        let points: Vec<Point> = rows.iter().map(|r| r.at).collect();
        for (row, ahead) in rows.iter_mut().zip(tangents(&points, closed)) {
            row.ahead = ahead;
            row.across = norm(sub(row.across, scale(ahead, dot(row.across, ahead))));
        }
        Some(Self {
            rows,
            length: laid.length,
            closed,
            front,
            marks,
        })
    }

    #[must_use]
    pub fn reached(&self, along: f64) -> f64 {
        between(&self.marks, along)
    }

    #[must_use]
    pub fn row(&self, at: f64) -> Row {
        let k = self.rows.partition_point(|r| r.along < at);
        let last = self.rows.len().saturating_sub(1);
        let (Some(a), Some(b)) = (
            self.rows.get(k.saturating_sub(1)),
            self.rows.get(k.min(last)),
        ) else {
            return Row::default();
        };
        let span = b.along - a.along;
        let u = if span > 0.0 {
            (at - a.along) / span
        } else {
            0.0
        };
        let mix = |a: Point, b: Point| lerp(a, b, u);
        Row {
            at: mix(a.at, b.at),
            ahead: norm(mix(a.ahead, b.ahead)),
            across: norm(mix(a.across, b.across)),
            along: at,
        }
    }
}

#[must_use]
pub(crate) fn between(marks: &[[f64; 2]], at: f64) -> f64 {
    let k = marks.partition_point(|m| m[0] < at);
    let (a, b) = (marks.get(k.saturating_sub(1)), marks.get(k));
    let (Some(a), Some(b)) = (a, b) else {
        return marks.last().map_or(0.0, |m| m[1]);
    };
    let span = b[0] - a[0];
    if span <= 0.0 {
        return b[1];
    }
    a[1] + (b[1] - a[1]) * ((at - a[0]) / span).clamp(0.0, 1.0)
}

fn even(from: &Even, pieces: usize) -> Even {
    let Even { points, along, .. } = from;
    let mut lengths = Vec::with_capacity(points.len());
    let mut length = 0.0;
    for (i, p) in points.iter().enumerate() {
        if i > 0 {
            length += dist(points[i - 1], *p);
        }
        lengths.push(length);
    }
    let mut out = Even {
        length,
        ..Even::default()
    };
    let mut k = 0;
    for i in 0..=pieces {
        let want = length * i as f64 / pieces as f64;
        while k + 2 < points.len() && lengths[k + 1] < want {
            k += 1;
        }
        let span = lengths[k + 1] - lengths[k];
        let u = if span > 0.0 {
            (want - lengths[k]) / span
        } else {
            0.0
        };
        out.points.push(lerp(points[k], points[k + 1], u));
        out.along.push(along[k] + (along[k + 1] - along[k]) * u);
        out.held.push(lerp(from.held[k], from.held[k + 1], u));
    }
    out
}

fn tangents(points: &[Point], closed: bool) -> Vec<Point> {
    let last = points.len() - 1;
    (0..=last)
        .map(|i| {
            let (before, after) = if closed {
                ((i + last - 1) % last, (i + 1) % last)
            } else {
                (i.saturating_sub(1), (i + 1).min(last))
            };
            let (span, on) = (
                sub(points[after], points[before]),
                sub(points[after], points[i]),
            );
            let straight_back = dot(span, span) < 1e-6 * dot(on, on);
            norm(if straight_back { on } else { span })
        })
        .collect()
}

fn carried(points: &[Point], ahead: &[Point]) -> Vec<Point> {
    let first = ahead[0];
    let up = if first[1].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let mut out = vec![norm(cross(first, up))];
    for i in 0..points.len() - 1 {
        let v = sub(points[i + 1], points[i]);
        let long = dot(v, v);
        let long = if long > 0.0 { long } else { 1.0 };
        let mirrored = |a: Point| sub(a, scale(v, 2.0 / long * dot(v, a)));
        let (left, was) = (mirrored(out[i]), mirrored(ahead[i]));
        let w = sub(ahead[i + 1], was);
        let turned = dot(w, w);
        out.push(norm(if turned < 1e-12 {
            left
        } else {
            sub(left, scale(w, 2.0 / turned * dot(w, left)))
        }));
    }
    out
}

fn softened(values: &[f64], closed: bool, reach: usize) -> Vec<f64> {
    let last = values.len() as i64 - 1;
    let reach = reach as i64;
    (0..=last)
        .map(|i| {
            let near = |j: i64| match closed {
                true => (i + j).rem_euclid(last),
                false => (i + j).clamp(0, last),
            };
            let sum: f64 = (-reach..=reach).map(|j| values[near(j) as usize]).sum();
            sum / (2 * reach + 1) as f64
        })
        .collect()
}

fn longest_free(held: &[Point]) -> (f64, f64) {
    let last = held.len() - 1;
    let mut spans = vec![];
    let mut from = None;
    for i in 0..2 * last {
        if dot(held[i % last], held[i % last]) > 0.0 {
            spans.extend(from.map(|from| (i - from, from)));
            from = Some(i);
        }
    }
    let (long, from) = spans.into_iter().max().unwrap_or((last, 0));
    let from = if from >= last { from - last } else { from };
    (from as f64, (from + long) as f64)
}

fn upright(
    points: &[Point],
    (ahead, held): (&[Point], &[Point]),
    closed: bool,
    width: f64,
) -> Vec<Point> {
    let last = points.len() - 1;
    let step = dist(points[1], points[0]);
    let step = if step > 0.0 { step } else { 1.0 };
    let mut frame = carried(points, ahead);
    if closed {
        let side = cross(ahead[0], frame[0]);
        let gap = dot(frame[last], side).atan2(dot(frame[last], frame[0]));
        for (i, (a, t)) in frame.iter_mut().zip(ahead).enumerate() {
            *a = spin(*a, *t, -gap * i as f64 / last as f64);
        }
    }
    let (mut re, mut im): (Vec<f64>, Vec<f64>) = (frame.iter().zip(ahead).zip(held))
        .map(|((a, t), held)| {
            let side = cross(*t, *a);
            let ways = [
                ([0.0, -1.0, 0.0], 1.0),
                ([1.0, 0.0, 0.0], 0.03),
                (*held, HOLD),
            ];
            ways.iter().fold((0.0, 0.0), |(x, y), (up, k)| {
                let (p, q) = (dot(*up, *a), dot(*up, side));
                (x + k * (p * p - q * q), y + k * 2.0 * p * q)
            })
        })
        .unzip();
    let reach = ((width * 0.9 / step).round() as usize).min(last / 3).max(1);
    for _ in 0..2 {
        re = softened(&re, closed, reach);
        im = softened(&im, closed, reach);
    }
    let mut was = im[0].atan2(re[0]);
    let mut turns: Vec<f64> = (re.iter().zip(&im))
        .map(|(x, y)| {
            let f = y.atan2(*x);
            was = f + ((was - f) / FULL).round() * FULL;
            was / 2.0
        })
        .collect();
    let over = if closed { turns[last] - turns[0] } else { 0.0 };
    let (from, to) = longest_free(held);
    let far = |i: usize| ((i as f64 - from) / (to - from)).clamp(0.0, 1.0);
    let share = |i: usize| far(i) + far(i + last) - 1.0;
    for (i, turn) in turns.iter_mut().enumerate() {
        *turn -= over * share(i);
    }
    turns = softened(&turns, closed, reach);
    let whole = FULL * (over / FULL).round();
    for (i, turn) in turns.iter_mut().enumerate() {
        *turn += whole * share(i);
    }
    let mut out: Vec<Point> = (frame.iter().zip(ahead).zip(&turns))
        .map(|((a, t), turn)| spin(*a, *t, *turn))
        .collect();
    if out.iter().map(|w| w[0] * 0.03 - w[1]).sum::<f64>() < 0.0 {
        out.iter_mut().for_each(|w| *w = scale(*w, -1.0));
    }
    out
}

fn stood(
    laid: &Even,
    (closed, width, twist): (bool, f64, f64),
    roll: &dyn Fn(f64) -> f64,
) -> (Vec<Point>, Vec<Point>) {
    let last = laid.points.len() - 1;
    let ahead = tangents(&laid.points, closed);
    let rolls: Vec<f64> = laid.along.iter().map(|along| roll(*along)).collect();
    let held: Vec<Point> = (0..=last)
        .map(|i| spin(laid.held[i], ahead[i], -rolls[i]))
        .collect();
    let up = upright(&laid.points, (&ahead, &held), closed, width);
    let turn = |i: usize| rolls[i] + twist * FULL * i as f64 / last as f64;
    let across = (0..=last).map(|i| spin(up[i], ahead[i], turn(i))).collect();
    (ahead, across)
}

fn settled(way: &Way, width: f64, twist: f64, roll: &dyn Fn(f64) -> f64) -> Option<Even> {
    let closed = way.closed;
    let drawn = Even {
        points: way.points.clone(),
        along: way.along.clone(),
        held: vec![[0.0; 3]; way.points.len()],
        length: 0.0,
    };
    let length = even(&drawn, 1).length;
    if !(length.is_finite() && length > 1e-6) {
        return None;
    }
    let pieces = ((length / (width / ROWS_ACROSS)).round() as usize).clamp(FEWEST, MOST);
    let mut laid = even(&drawn, pieces);
    make_room(&mut laid, closed, width, roll);
    for _ in 0..ROUNDS {
        if !rounded(&mut laid, (closed, width, twist), roll) {
            break;
        }
        let next = even(&laid, pieces);
        if next.length < length.min(width) * 0.5 {
            break;
        }
        laid = next;
    }
    (laid.length.is_finite() && laid.length > 1e-6).then_some(laid)
}

struct Turn {
    at: usize,
    stands: Point,
    aside: Point,
}

fn make_room(laid: &mut Even, closed: bool, width: f64, roll: &dyn Fn(f64) -> f64) {
    let last = laid.points.len() - 1;
    let way = |i: usize| norm(sub(laid.points[i + 1], laid.points[i]));
    let near = (width * TURN * last as f64 / laid.length).round().max(1.0) as usize;
    let near = near.min(last / 4);
    let legs = |i: usize| match closed {
        true => (way((i + last - near) % last), way((i + near) % last)),
        false => (way(i.saturating_sub(near)), way((i + near).min(last - 1))),
    };
    let back = |i: usize| {
        let (before, after) = legs(i);
        (closed || i > 0) && dot(before, after) < -0.5
    };
    let from = (0..last).find(|i| !back(*i)).unwrap_or(0);
    let mut turns: Vec<Turn> = Vec::new();
    let mut run = 0;
    for i in from..=from + last {
        if i < from + last && back(i % last) {
            run += 1;
            continue;
        }
        if run > 0 {
            let at = (i - run + (run - 1) / 2) % last;
            let (before, after) = legs(at);
            let up = sub(UP, scale(before, dot(UP, before)));
            let stands = spin(norm(up), before, roll(laid.along[at]));
            let aside = norm(cross(before, stands));
            let aside = scale(aside, dot(aside, after).signum());
            turns.push(Turn { at, stands, aside });
        }
        run = 0;
    }
    if turns.is_empty() {
        return;
    }
    turns.sort_unstable_by_key(|turn| turn.at);
    let mut points = laid.points.clone();
    let mut shift = 0;
    if closed {
        let next = turns.iter().skip(1).map(|turn| turn.at);
        let gaps = turns.iter().zip(next.chain([turns[0].at + last]));
        let gaps = gaps.map(|(a, b)| (b - a.at, a.at));
        let (gap, from) = gaps.max().unwrap_or_default();
        shift = (from + gap / 2) % last;
        for turn in &mut turns {
            turn.at = (turn.at + last - shift) % last;
        }
        turns.sort_unstable_by_key(|turn| turn.at);
        points.truncate(last);
        points.rotate_left(shift);
        points.push(points[0]);
    }
    let mut held = turn_round(&mut points, &turns, (closed, width, laid.length));
    if closed {
        for ring in [&mut points, &mut held] {
            ring.truncate(last);
            ring.rotate_right(shift);
            ring.push(ring[0]);
        }
    }
    (laid.points, laid.held) = (points, held);
    *laid = even(laid, last);
}

fn turn_round(
    points: &mut [Point],
    turns: &[Turn],
    (closed, width, length): (bool, f64, f64),
) -> Vec<Point> {
    let last = points.len() - 1;
    let ways: Vec<Point> = (points.windows(2))
        .map(|pair| norm(sub(pair[1], pair[0])))
        .collect();
    let step = length / last as f64;
    let quarter = width * TURN * FULL / 4.0;
    let reach = quarter + width * 0.9;
    let short = (width / step) as usize;
    let turn = |k: usize| turns.get(k).map_or(last, |turn| turn.at);
    let mut next = 0;
    let mut held = vec![[0.0; 3]; last + 1];
    for (k, bend) in turns.iter().enumerate() {
        let (i, to) = (bend.at, turn(k + 1));
        let from = if k > 0 { turn(k - 1) } else { 0 };
        if k < next {
            continue;
        }
        if !closed && from == 0 && i < short {
            let (after, way) = (points[i + 1], ways[(i + 1).min(last - 1)]);
            for (j, p) in points[..=i].iter_mut().enumerate() {
                *p = sub(after, scale(way, (i + 1 - j) as f64 * step));
            }
            continue;
        }
        if !closed && to == last && last - i < short {
            let tip = points[i];
            for (j, p) in points[i..].iter_mut().enumerate() {
                *p = add(tip, scale(ways[i - 1], j as f64 * step));
            }
            continue;
        }
        let room = (to - i).min(i - from).min(turn(k + 2) - to);
        let (a, b) = (i - room, to + room);
        let whole_ring = closed && a == 0 && b == last;
        if to < last && to - i < short * 2 && !whole_ring {
            let ends = (points[a], points[b]);
            for (j, p) in points[a..=b].iter_mut().enumerate() {
                *p = lerp(ends.0, ends.1, j as f64 / (b - a) as f64);
            }
            next = k + 2;
            continue;
        }
        let half = |leg: usize, end: bool| if end { leg } else { leg / 2 };
        let leg = half(i - from, from == 0).min(half(to - i, to == last));
        let small = (leg as f64 * step / reach).min(1.0);
        let many = ((reach * small / step) as usize).max(1);
        let aside = scale(bend.aside, small);
        let old = points[i - many..=i + many].to_vec();
        for (j, p) in points[i - many..=i + many].iter_mut().enumerate() {
            let far = j.abs_diff(many) as f64 * step / small;
            let (along, off) = turned(far, width * TURN, (quarter, reach));
            let along = (along * small / step).min(many as f64);
            let k = (along as usize).min(many.saturating_sub(1));
            let leg = |k: usize| old[if j < many { many - k } else { many + k }];
            let at = lerp(leg(k), leg(k + 1), along - k as f64);
            *p = add(at, scale(aside, if j < many { -off } else { off }));
            let hold = if far < quarter {
                1.0
            } else {
                off / (width * TURN)
            };
            held[i - many + j] = scale(bend.stands, hold);
        }
    }
    held
}

fn turned(far: f64, bend: f64, (quarter, reach): (f64, f64)) -> (f64, f64) {
    if far < quarter {
        let (aside, ahead) = (far / bend).sin_cos();
        return (bend * (1.0 - ahead), bend * aside);
    }
    let u = ((far - quarter) / (reach - quarter)).min(1.0);
    let left = 1.0 - u * u * (3.0 - 2.0 * u);
    (far - (quarter - bend) * left, bend * left)
}

fn rounded(
    laid: &mut Even,
    (closed, width, twist): (bool, f64, f64),
    roll: &dyn Fn(f64) -> f64,
) -> bool {
    let last = laid.points.len() - 1;
    let step = laid.length / last as f64;
    let (ahead, across) = stood(laid, (closed, width, twist), roll);
    let mut any = false;
    for _ in 0..PASSES {
        let mut worst: f64 = 0.0;
        let old = laid.points.clone();
        for i in usize::from(!closed)..last {
            let before = old[if closed { (i + last - 1) % last } else { i - 1 }];
            let after = old[if closed { (i + 1) % last } else { i + 1 }];
            let bend = add(add(before, after), scale(old[i], -2.0));
            let bend = scale(bend, 1.0 / (step * step));
            let facing = cross(ahead[i], across[i]);
            let edgeways = dot(bend, across[i]).abs() * width * EDGE;
            let over = edgeways.max(dot(bend, facing).abs() * width * FACE);
            worst = worst.max(over);
            if over > 1.0 {
                let give = 0.5 * step * step * ((over - 1.0) / over * 1.6).min(1.0);
                laid.points[i] = add(old[i], scale(bend, give));
            }
        }
        if closed {
            laid.points[last] = laid.points[0];
        }
        if worst <= 1.02 {
            break;
        }
        any = true;
    }
    any
}

fn waved(
    laid: &Even,
    (ahead, across): (&[Point], &[Point]),
    (closed, width, curl): (bool, f64, f64),
) -> Vec<Point> {
    if curl <= 0.0 {
        return laid.points.clone();
    }
    let last = laid.points.len() - 1;
    let step = laid.length / last as f64;
    let mut wave = width * 3.1;
    if closed {
        wave = laid.length / (laid.length / wave).round().max(1.0);
    }
    (laid.points.iter().enumerate())
        .map(|(i, p)| {
            let along = i as f64 * step;
            let from_end = (along / width).min((laid.length - along) / width);
            let held = if closed {
                1.0
            } else {
                from_end.clamp(0.0, 1.0)
            };
            let off = width * 0.085 * curl * (FULL * along / wave + 0.65).sin() * held;
            add(*p, scale(cross(ahead[i], across[i]), off))
        })
        .collect()
}

fn carry_on(rows: &mut Vec<Row>, spare: f64, step: f64) {
    let (Some(first), Some(last)) = (rows.first().copied(), rows.last().copied()) else {
        return;
    };
    let count = (spare / step).ceil().clamp(1.0, MOST as f64) as usize;
    let past = |from: Row, far: f64| Row {
        at: add(from.at, scale(from.ahead, far)),
        along: from.along + far,
        ..from
    };
    let before = (1..=count).rev().map(|k| past(first, k as f64 * -step));
    let after = (1..=count).map(|k| past(last, k as f64 * step));
    let mut all: Vec<Row> = before.collect();
    all.append(rows);
    all.extend(after);
    *rows = all;
}

fn faces(points: &[Point], ahead: &[Point], across: &[Point]) -> f64 {
    let sum = points.iter().fold([0.0; 3], |sum, p| add(sum, *p));
    let middle = scale(sum, 1.0 / points.len() as f64);
    let seen: f64 = (points.iter().zip(ahead).zip(across))
        .step_by(2)
        .map(|((at, ahead), across)| {
            let facing = cross(*ahead, *across);
            0.6 * dot(facing, norm(sub(*at, middle))) - facing[2]
        })
        .sum();
    if seen < 0.0 {
        -1.0
    } else {
        1.0
    }
}

#[must_use]
pub fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: Point) -> Point {
    let long = dot(a, a).sqrt();
    if long > 0.0 {
        scale(a, 1.0 / long)
    } else {
        a
    }
}

fn spin(w: Point, about: Point, turn: f64) -> Point {
    add(scale(w, turn.cos()), scale(cross(about, w), turn.sin()))
}

#[cfg(test)]
mod tests;

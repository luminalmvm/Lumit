use serde::{Deserialize, Serialize};

use super::raster::Pressed;
use crate::anim::{Animation, Property};
use crate::paint::{is_static_full, is_static_zero};

type Point = (f64, f64);

pub const ROUND: u32 = 0;
pub const BUTT: u32 = 1;
pub const SQUARE: u32 = 2;
pub const MITRE: u32 = 1;
pub const BEVEL: u32 = 2;
pub const MITRE_LIMIT: f64 = 4.0;

const ARC_TOLERANCE_PX: f64 = 0.1;
const THINNEST_PX: f64 = 0.5;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StrokeEnds {
    #[serde(
        default,
        deserialize_with = "known_choice",
        skip_serializing_if = "super::is_flat"
    )]
    pub cap: u32,
    #[serde(
        default,
        deserialize_with = "known_choice",
        skip_serializing_if = "super::is_flat"
    )]
    pub join: u32,
    #[serde(
        default = "Property::zero",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "crate::paint::is_static_zero"
    )]
    pub cap_roundness: Property,
    #[serde(
        default = "default_mitre_limit",
        with = "crate::mask::still_or_keyed",
        skip_serializing_if = "is_default_mitre_limit"
    )]
    pub mitre_limit: Property,
}

impl StrokeEnds {
    #[must_use]
    pub fn new(cap: u32, join: u32) -> Self {
        Self {
            cap,
            join,
            cap_roundness: Property::zero(),
            mitre_limit: default_mitre_limit(),
        }
    }

    #[must_use]
    pub fn is_round(&self) -> bool {
        self.cap == ROUND && self.join == ROUND
    }

    #[must_use]
    pub fn is_unchosen(&self) -> bool {
        self.is_round()
            && is_static_zero(&self.cap_roundness)
            && is_default_mitre_limit(&self.mitre_limit)
    }

    #[must_use]
    pub fn mitre_limit_at(&self, t: f64) -> f64 {
        let limit = self.mitre_limit.value_at(t);
        if limit.is_finite() {
            limit.max(1.0)
        } else {
            MITRE_LIMIT
        }
    }

    fn roundness_at(&self, t: f64) -> f64 {
        let share = self.cap_roundness.value_at(t) / 100.0;
        if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn reach(&self, t: f64) -> f64 {
        let cap = if self.cap == SQUARE {
            std::f64::consts::SQRT_2
        } else {
            1.0
        };
        let join = if self.join == MITRE {
            self.mitre_limit_at(t)
        } else {
            1.0
        };
        cap.max(join)
    }

    pub(super) fn outlined(
        &self,
        (pieces, width, t): (&[Pressed], f64, f64),
        (sx, sy): (f64, f64),
        clip: [f64; 4],
    ) -> Vec<Vec<Point>> {
        let radius = width / 2.0 * sx.min(sy);
        let mut out = Vec::new();
        if !(radius.is_finite() && radius > 0.0) {
            return out;
        }
        let pen = self.pen(radius, t, clip);
        for (points, pressures) in pieces {
            pen.outline(points, pressures, (sx, sy), &mut out);
        }
        out
    }

    fn pen(&self, radius: f64, t: f64, [x0, y0, x1, y1]: [f64; 4]) -> Pen {
        let reach = radius * self.reach(t);
        Pen {
            cap: self.cap,
            join: self.join,
            radius,
            roundness: self.roundness_at(t),
            limit: self.mitre_limit_at(t),
            clip: [x0 - reach, y0 - reach, x1 + reach, y1 + reach],
        }
    }

    #[must_use]
    pub fn rounds_corners(&self) -> bool {
        self.cap != ROUND && !is_static_zero(&self.cap_roundness) && self.written_cap() == self.cap
    }

    fn written_cap(&self) -> u32 {
        if self.cap == SQUARE && is_static_full(&self.cap_roundness) {
            ROUND
        } else {
            self.cap
        }
    }

    #[must_use]
    pub fn lottie(&self) -> (u32, u32) {
        let cap = match self.written_cap() {
            BUTT => 1,
            SQUARE => 3,
            _ => 2,
        };
        let join = match self.join {
            MITRE => 1,
            BEVEL => 3,
            _ => 2,
        };
        (cap, join)
    }

    #[must_use]
    pub fn from_lottie(cap: u32, join: u32, mitre_limit: Property) -> Option<Self> {
        let join = match join {
            1 => MITRE,
            3 => BEVEL,
            _ => ROUND,
        };
        let cap = match cap {
            1 => BUTT,
            3 => SQUARE,
            _ => ROUND,
        };
        let mut ends = Self::new(cap, join);
        if join == MITRE {
            ends.mitre_limit = mitre_limit;
        }
        (!ends.is_unchosen()).then_some(ends)
    }

    #[must_use]
    pub fn svg(&self) -> (&'static str, &'static str) {
        let cap = match self.written_cap() {
            BUTT => "butt",
            SQUARE => "square",
            _ => "round",
        };
        let join = match self.join {
            MITRE => "miter",
            BEVEL => "bevel",
            _ => "round",
        };
        (cap, join)
    }
}

fn default_mitre_limit() -> Property {
    Property::fixed(MITRE_LIMIT)
}

#[must_use]
pub fn is_default_mitre_limit(limit: &Property) -> bool {
    matches!(limit.animation, Animation::Static(v) if v == MITRE_LIMIT) && limit.extra.is_empty()
}

fn known_choice<'de, D: serde::Deserializer<'de>>(from: D) -> Result<u32, D::Error> {
    let choice = u32::deserialize(from)?;
    Ok(if choice <= SQUARE { choice } else { ROUND })
}

pub(super) fn outline_polygons(
    line: &[[f64; 2]],
    pressures: &[f64],
    width: f64,
    ends: &StrokeEnds,
    t: f64,
) -> Vec<Vec<[f64; 2]>> {
    let everywhere = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
    let pen = ends.pen((width / 2.0).max(THINNEST_PX), t, everywhere);
    let points: Vec<Point> = line.iter().map(|&[x, y]| (x, y)).collect();
    let mut polygons = Vec::new();
    pen.outline(&points, pressures, (1.0, 1.0), &mut polygons);
    polygons
        .into_iter()
        .map(|polygon| polygon.into_iter().map(|(x, y)| [x, y]).collect())
        .collect()
}

struct Pen {
    cap: u32,
    join: u32,
    radius: f64,
    roundness: f64,
    limit: f64,
    clip: [f64; 4],
}

impl Pen {
    fn at(&self, pressure: f64) -> f64 {
        self.radius * pressure
    }

    fn sees(&self, a: Point, b: Point) -> bool {
        let [x0, y0, x1, y1] = self.clip;
        a.0.min(b.0) <= x1 && a.0.max(b.0) >= x0 && a.1.min(b.1) <= y1 && a.1.max(b.1) >= y0
    }

    fn outline(
        &self,
        points: &[Point],
        pressures: &[f64],
        (sx, sy): (f64, f64),
        out: &mut Vec<Vec<Point>>,
    ) {
        let mut line: Vec<(Point, f64)> = Vec::with_capacity(points.len());
        for (i, &(x, y)) in points.iter().enumerate() {
            let p = (x * sx, y * sy);
            if line.last().is_none_or(|&(q, _)| distance(p, q) > 1e-9) {
                line.push((p, pressures.get(i).copied().unwrap_or(1.0).max(0.0)));
            }
        }
        let ring = line.len() >= 4 && distance(line[0].0, line[line.len() - 1].0) <= 1e-6;
        if ring {
            line.pop();
        }
        if pressures.is_empty() {
            line = straightened(line, ring);
        }
        if let &[(p, pressure)] = line.as_slice() {
            self.dot(p, self.at(pressure), out);
        } else if ring {
            self.body(&line, true, out);
        } else if line.len() > 1 {
            self.open(line, out);
        }
    }

    fn dot(&self, p: Point, r: f64, out: &mut Vec<Vec<Point>>) {
        match self.cap {
            ROUND => out.push(arc(p, r, 0.0, std::f64::consts::TAU)),
            SQUARE => {
                for u in [(1.0, 0.0), (-1.0, 0.0)] {
                    out.push(end_piece(p, u, r, r, r * self.roundness));
                }
            }
            _ => {}
        }
    }

    fn open(&self, mut line: Vec<(Point, f64)>, out: &mut Vec<Vec<Point>>) {
        let n = line.len();
        let (Some(start), Some(finish)) = (
            unit(line[1].0, line[0].0),
            unit(line[n - 2].0, line[n - 1].0),
        ) else {
            return;
        };
        let (mut cut_start, mut cut_end) = (0.0, 0.0);
        if self.cap == BUTT && self.roundness > 0.0 {
            let length: f64 = line.windows(2).map(|w| distance(w[0].0, w[1].0)).sum();
            let cut = |pressure: f64| (self.at(pressure) * self.roundness).min(length / 2.0);
            (cut_start, cut_end) = (cut(line[0].1), cut(line[n - 1].1));
            if cut_start + cut_end >= length - 1e-9 {
                cut_front(&mut line, length / 2.0);
                let (middle, pressure) = line[0];
                let r = self.at(pressure);
                for (u, cut) in [(start, cut_start), (finish, cut_end)] {
                    out.push(end_piece(middle, u, r, cut, (r * self.roundness).min(cut)));
                }
                return;
            }
            cut_front(&mut line, cut_start);
            line.reverse();
            cut_front(&mut line, cut_end);
            line.reverse();
            line.dedup_by(|later, earlier| distance(later.0, earlier.0) <= 1e-9);
        }
        let n = line.len();
        if n < 2 {
            return;
        }
        self.body(&line, false, out);
        let start = unit(line[1].0, line[0].0).unwrap_or(start);
        let finish = unit(line[n - 2].0, line[n - 1].0).unwrap_or(finish);
        for ((at, pressure), u, cut) in
            [(line[0], start, cut_start), (line[n - 1], finish, cut_end)]
        {
            self.end(at, u, self.at(pressure), cut, out);
        }
    }

    fn end(&self, at: Point, u: Point, r: f64, cut: f64, out: &mut Vec<Vec<Point>>) {
        use std::f64::consts::FRAC_PI_2;
        match self.cap {
            ROUND => {
                let angle = u.1.atan2(u.0);
                out.push(arc(at, r, angle - FRAC_PI_2, angle + FRAC_PI_2));
            }
            SQUARE => out.push(end_piece(at, u, r, r, r * self.roundness)),
            _ if cut > 0.0 => out.push(end_piece(at, u, r, cut, (r * self.roundness).min(cut))),
            _ => {}
        }
    }

    fn body(&self, line: &[(Point, f64)], ring: bool, out: &mut Vec<Vec<Point>>) {
        let n = line.len();
        let segments = if ring { n } else { n - 1 };
        for i in 0..segments {
            let (a, pa) = line[i];
            let (b, pb) = line[(i + 1) % n];
            let Some(u) = unit(a, b).filter(|_| self.sees(a, b)) else {
                continue;
            };
            let side = (-u.1, u.0);
            let (ra, rb) = (self.at(pa), self.at(pb));
            out.push(wound(vec![
                add(a, side, ra),
                add(b, side, rb),
                add(b, side, -rb),
                add(a, side, -ra),
            ]));
        }
        let corners = if ring { 0..n } else { 1..n - 1 };
        for i in corners {
            let (p, pressure) = line[i];
            if !self.sees(p, p) {
                continue;
            }
            let before = line[(i + n - 1) % n].0;
            let after = line[(i + 1) % n].0;
            if let (Some(d0), Some(d1)) = (unit(before, p), unit(p, after)) {
                self.corner(p, d0, d1, self.at(pressure), out);
            }
        }
    }

    fn corner(&self, p: Point, d0: Point, d1: Point, r: f64, out: &mut Vec<Vec<Point>>) {
        use std::f64::consts::{PI, TAU};
        let cross = d0.0 * d1.1 - d0.1 * d1.0;
        let dot = d0.0 * d1.0 + d0.1 * d1.1;
        if cross.abs() <= 1e-12 && dot > 0.0 {
            return;
        }
        let side = if cross > 0.0 { -1.0 } else { 1.0 };
        let n0 = (-d0.1 * side, d0.0 * side);
        let n1 = (-d1.1 * side, d1.0 * side);
        let (a, b) = (add(p, n0, r), add(p, n1, r));
        match self.join {
            MITRE => {
                let bisector = (n0.0 + n1.0, n0.1 + n1.1);
                let length = (bisector.0 * bisector.0 + bisector.1 * bisector.1).sqrt();
                let cos_half = length / 2.0;
                if length > 1e-12 && cos_half * self.limit > 1.0 {
                    let tip = add(p, (bisector.0 / length, bisector.1 / length), r / cos_half);
                    out.push(wound(vec![p, a, tip, b]));
                } else {
                    out.push(wound(vec![p, a, b]));
                }
            }
            BEVEL => out.push(wound(vec![p, a, b])),
            _ => {
                let from = n0.1.atan2(n0.0);
                let mut sweep = n1.1.atan2(n1.0) - from;
                if sweep > PI {
                    sweep -= TAU;
                } else if sweep < -PI {
                    sweep += TAU;
                }
                let to = from + sweep;
                out.push(arc(p, r, from.min(to), from.max(to)));
            }
        }
    }
}

fn straightened(line: Vec<(Point, f64)>, ring: bool) -> Vec<(Point, f64)> {
    let n = line.len();
    if n < 3 {
        return line;
    }
    let along_the_line = |i: usize| {
        let (a, p, b) = (line[(i + n - 1) % n].0, line[i].0, line[(i + 1) % n].0);
        match (unit(a, p), unit(p, b)) {
            (Some(d0), Some(d1)) => {
                (d0.0 * d1.1 - d0.1 * d1.0).abs() <= 1e-9 && d0.0 * d1.0 + d0.1 * d1.1 > 0.0
            }
            _ => false,
        }
    };
    (0..n)
        .filter(|&i| (!ring && (i == 0 || i == n - 1)) || !along_the_line(i))
        .map(|i| line[i])
        .collect()
}

fn cut_front(line: &mut Vec<(Point, f64)>, by: f64) {
    if by <= 0.0 || line.len() < 2 {
        return;
    }
    let mut left = by;
    let mut drop = 0;
    for i in 0..line.len() - 1 {
        let ((a, pa), (b, pb)) = (line[i], line[i + 1]);
        let d = distance(a, b);
        if d >= left {
            let t = if d > 0.0 { left / d } else { 0.0 };
            line[i] = (
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t),
                pa + (pb - pa) * t,
            );
            break;
        }
        left -= d;
        drop = i + 1;
    }
    if drop > 0 {
        line.drain(..drop.min(line.len() - 1));
    }
}

fn end_piece(at: Point, u: Point, r: f64, reach: f64, corner: f64) -> Vec<Point> {
    use std::f64::consts::FRAC_PI_2;
    let n = (-u.1, u.0);
    let corner = corner.min(r).min(reach).max(0.0);
    let mut out = vec![add(at, n, -r)];
    let along = add(at, u, reach - corner);
    if corner > 0.0 {
        let angle = u.1.atan2(u.0);
        let steps = arc_steps(corner, FRAC_PI_2);
        let centres = [
            (add(along, n, -(r - corner)), angle - FRAC_PI_2),
            (add(along, n, r - corner), angle),
        ];
        for (centre, from) in centres {
            for k in 0..=steps {
                let a = from + FRAC_PI_2 * k as f64 / steps as f64;
                out.push((centre.0 + corner * a.cos(), centre.1 + corner * a.sin()));
            }
        }
    } else {
        out.push(add(along, n, -r));
        out.push(add(along, n, r));
    }
    out.push(add(at, n, r));
    wound(out)
}

fn arc(c: Point, r: f64, from: f64, to: f64) -> Vec<Point> {
    let steps = arc_steps(r, to - from);
    let full = (to - from) >= std::f64::consts::TAU - 1e-9;
    let mut out = Vec::with_capacity(steps + 2);
    if !full {
        out.push(c);
    }
    let last = if full { steps - 1 } else { steps };
    for k in 0..=last {
        let a = from + (to - from) * k as f64 / steps as f64;
        out.push((c.0 + r * a.cos(), c.1 + r * a.sin()));
    }
    wound(out)
}

fn arc_steps(r: f64, sweep: f64) -> usize {
    let step = if r <= ARC_TOLERANCE_PX {
        std::f64::consts::FRAC_PI_2
    } else {
        2.0 * (1.0 - ARC_TOLERANCE_PX / r).acos()
    };
    ((sweep.abs() / step.max(1e-3)).ceil() as usize).clamp(2, 256)
}

fn wound(mut polygon: Vec<Point>) -> Vec<Point> {
    let mut area = 0.0;
    for i in 0..polygon.len() {
        let (a, b) = (polygon[i], polygon[(i + 1) % polygon.len()]);
        area += a.0 * b.1 - b.0 * a.1;
    }
    if area < 0.0 {
        polygon.reverse();
    }
    polygon
}

fn unit(a: Point, b: Point) -> Option<Point> {
    let d = distance(a, b);
    (d > 1e-9).then(|| ((b.0 - a.0) / d, (b.1 - a.1) / d))
}

fn add(p: Point, d: Point, by: f64) -> Point {
    (p.0 + d.0 * by, p.1 + d.1 * by)
}

fn distance(a: Point, b: Point) -> f64 {
    ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;

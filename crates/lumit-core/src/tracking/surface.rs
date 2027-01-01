use crate::camera::{mul, projection, Mat3, Place, UPRIGHT};
use crate::model::{layer_parent_chain, layer_space, Composition, Layer, Placement, Read, Solves};

use super::{shows, Mark, TrackPoint};

pub type Quad = [[f64; 2]; 4];

#[must_use]
pub fn over([a, b, c, d]: &Quad) -> Option<Mat3> {
    let less = |p: &[f64; 2], q: &[f64; 2]| [p[0] - q[0], p[1] - q[1]];
    let cross = |p: [f64; 2], q: [f64; 2]| p[0] * q[1] - p[1] * q[0];
    let (right, down) = (less(b, c), less(d, c));
    let (top, bottom) = (less(a, b), less(c, d));
    let bent = [top[0] + bottom[0], top[1] + bottom[1]];
    let all = cross(right, down);
    let (g, h) = (cross(bent, down) / all, cross(right, bent) / all);
    let front = [1.0 + g, 1.0 + h, 1.0 + g + h];
    if !front.iter().all(|w| *w > 1e-6 && w.is_finite()) {
        return None;
    }
    let row = |i: usize| [b[i] - a[i] + g * b[i], d[i] - a[i] + h * d[i], a[i]];
    Some([row(0), row(1), [g, h, 1.0]])
}

#[must_use]
pub fn sides([a, b, c, d]: &Quad) -> (f64, f64) {
    let far = |p: &[f64; 2], q: &[f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    ((far(a, b) + far(d, c)) / 2.0, (far(a, d) + far(b, c)) / 2.0)
}

impl Mark {
    #[must_use]
    pub fn on(quad: Quad, half: f64, last: f64) -> Self {
        let [a, b, c, d] = quad;
        let mean = |i: usize| (a[i] + b[i] + c[i] + d[i]) / 4.0;
        let along = [0, 1].map(|i| b[i] - a[i] + c[i] - d[i]);
        let turn = along[1].atan2(along[0]).to_degrees();
        let area = (c[0] - a[0]) * (d[1] - b[1]) - (c[1] - a[1]) * (d[0] - b[0]);
        Mark {
            at: [mean(0), mean(1)],
            turn: turn + 360.0 * ((last - turn) / 360.0).round(),
            size: (area.abs() / 2.0).sqrt() / (2.0 * half.max(1e-9)),
            quad: Some(quad),
        }
    }
}

#[must_use]
pub fn half(quad: &Quad) -> f64 {
    Mark::on(*quad, 0.5, 0.0).size / 2.0
}

impl TrackPoint {
    #[must_use]
    pub fn is_surface(&self) -> bool {
        let first = self.path.iter().next();
        first.is_some_and(|(_, seen)| seen.mark.quad.is_some())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Picture {
    pub rect: [f64; 4],
    pub fill: bool,
}

#[must_use]
pub fn fit(own: &Place, picture: Picture, quad: &Quad) -> Option<[f64; 6]> {
    let [x, y, w, h] = picture.rect;
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let (across, down) = sides(quad);
    let wide = (w / h) / (across / down.max(1e-9)).max(1e-9);
    let (u, v) = match picture.fill {
        true => (1.0, 1.0),
        false => (wide.min(1.0), (1.0 / wide).min(1.0)),
    };
    let square = Place {
        m: [[u / w, 0.0, 0.0], [0.0, v / h, 0.0], [0.0, 0.0, 1.0]],
        t: (0.5 - u * (x / w + 0.5), 0.5 - v * (y / h + 0.5), 0.0),
        lean: UPRIGHT,
    };
    let to = own.invert()?.within(&square);
    let out = [
        to.m[0][0], to.m[0][1], to.t.0, to.m[1][0], to.m[1][1], to.t.1,
    ];
    out.iter().all(|v| v.is_finite()).then_some(out)
}

fn onto(quad: &Quad, [a, b, c, d, e, f]: [f64; 6]) -> Option<Mat3> {
    Some(mul(&over(quad)?, &[[a, b, c], [d, e, f], [0.0, 0.0, 1.0]]))
}

impl Layer {
    #[must_use]
    pub fn pin_fit(&self) -> Option<[f64; 6]> {
        let fit = self.tracking.follows.as_ref()?.fit;
        fit.filter(|_| !self.is_3d())
    }
}

pub fn pin(
    comp: &Composition,
    parent: &Layer,
    child: &Layer,
    t: f64,
    read: &Read<'_>,
    solves: Solves<'_>,
) -> Option<Placement> {
    let fit = child.pin_fit()?;
    let follow = child.tracking.follows.as_ref()?;
    let point = parent.tracking.point(*follow.points.first()?)?;
    let (quad, lens) = sight(comp, (parent, point), child, t, read, solves)?;
    let [_, _, middle] = mul(&lens, &over(&quad)?);
    let middle = (middle[0] + middle[1]) / 2.0 + middle[2];
    let near = if middle > 1e-9 { middle } else { 1.0 };
    let warp = mul(&lens, &onto(&quad, fit)?).map(|row| row.map(|v| v / near));
    Some(Placement {
        position: (0.0, 0.0, 0.0),
        anchor: (0.0, 0.0, 0.0),
        scale: (100.0, 100.0, 100.0),
        rotation_deg: (0.0, 0.0, 0.0),
        warp: Some(warp),
    })
}

pub fn on_screen(
    comp: &Composition,
    on: (&Layer, &TrackPoint),
    child: &Layer,
    t: f64,
    read: &Read<'_>,
    solves: Solves<'_>,
) -> Option<Quad> {
    let (mut quad, [x, y, z]) = sight(comp, on, child, t, read, solves)?;
    for p in &mut quad {
        let at = |row: [f64; 3]| row[0] * p[0] + row[1] * p[1] + row[2];
        let w = at(z);
        *p = (w > 1e-6).then(|| [at(x) / w, at(y) / w])?;
    }
    Some(quad)
}

fn sight(
    comp: &Composition,
    (layer, point): (&Layer, &TrackPoint),
    child: &Layer,
    t: f64,
    read: &Read<'_>,
    solves: Solves<'_>,
) -> Option<(Quad, Mat3)> {
    let shown = shows(comp, layer, point, t);
    let quad = point
        .path
        .at(shown.frame(t))
        .filter(|_| shown.found)?
        .quad?;
    let space = layer_space(comp, layer, t, read, solves);
    let space = match shown.placed(t, read) {
        Some(clip) => clip.place().within(&space),
        None => space,
    };
    let (w, h) = (f64::from(comp.width), f64::from(comp.height));
    let frame = crate::expression::frame_near(comp, t);
    let carried = |eye: &Layer| layer_parent_chain(comp, eye.id).contains(&child.id);
    let lens = match comp.active_camera(frame) {
        _ if !layer.is_3d() => FLAT,
        Some(eye) if carried(eye) => projection(&crate::camera::default_pose(w, h), w, h),
        _ => projection(&crate::orient::seeing(comp, frame, t, solves), w, h),
    };
    let ([a, b, c], k) = (space.m, space.lean);
    let columns = [
        [a[0], b[0], c[0], k[0]],
        [a[1], b[1], c[1], k[1]],
        [space.t.0, space.t.1, space.t.2, k[3]],
    ];
    let dot = |a: [f64; 4], b: [f64; 4]| (0..4).map(|i| a[i] * b[i]).sum::<f64>();
    Some((quad, lens.map(|row| columns.map(|column| dot(row, column)))))
}

const FLAT: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

pub(super) fn largest(fit: [f64; 6], point: &TrackPoint) -> Option<f64> {
    let back = Place::warped(&[
        [fit[0], fit[1], fit[2]],
        [fit[3], fit[4], fit[5]],
        [0.0, 0.0, 1.0],
    ])
    .invert()?;
    let grown = |quad: &Quad| {
        let h = Place::warped(&onto(quad, fit)?);
        let at = |x: f64, y: f64| {
            let p = h.point((x, y, 0.0));
            [p.0, p.1]
        };
        let near = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v)| {
            let (x, y, _) = back.point((u, v, 0.0));
            let (o, a, b) = (at(x, y), at(x + 1e-3, y), at(x, y + 1e-3));
            let far = |p: [f64; 2]| (p[0] - o[0]).hypot(p[1] - o[1]) * 1e3;
            far(a).max(far(b))
        });
        Some(near.into_iter().fold(0.0, f64::max))
    };
    let quads = point.path.iter().filter_map(|(_, s)| s.mark.quad);
    quads.filter_map(|quad| grown(&quad)).reduce(f64::max)
}

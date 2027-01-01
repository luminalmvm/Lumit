use lumit_core::camera::Mat3;
use lumit_track::solve::SolvedPose;
use lumit_track::surface::{cross, dot, length, sub, surface_at, unit, Seen};
use uuid::Uuid;

const DISC: f64 = 0.055;
const WIDEST: f64 = 5.0;
const RIM: usize = 48;
const CROSS: f64 = 0.22;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lying {
    pub middle: [f64; 3],
    pub turn: Mat3,
    pub radius: f64,
    pub unit: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disc {
    pub rim: Vec<[f64; 2]>,
    pub cross: Vec<[f64; 2]>,
}

fn into_view(pose: &SolvedPose, p: [f64; 3]) -> [f64; 3] {
    let d = sub(p, pose.position);
    pose.rotation.map(|row| dot(row, d))
}

pub(super) fn onto_picture(pose: &SolvedPose, p: [f64; 3]) -> Option<[f64; 2]> {
    let v = into_view(pose, p);
    (v[2] > 1e-6 && v[2].is_finite()).then(|| [0, 1].map(|k| pose.focal_px * v[k] / v[2]))
}

fn scaled(a: [f64; 3], k: f64) -> [f64; 3] {
    a.map(|v| v * k)
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn columns(x: [f64; 3], y: [f64; 3], z: [f64; 3]) -> Mat3 {
    [0, 1, 2].map(|k| [x[k], y[k], z[k]])
}

fn column(m: &Mat3, k: usize) -> [f64; 3] {
    [m[0][k], m[1][k], m[2][k]]
}

fn upright(normal: [f64; 3], pose: &SolvedPose, middle: [f64; 3]) -> Option<Mat3> {
    let [right, down, _] = pose.rotation;
    let ray = unit(sub(middle, pose.position))?;
    let seen_down = sub(down, scaled(ray, dot(down, ray)));
    let level = cross(normal, right);
    let sure = ((length(level) - 0.1) / 0.2).clamp(0.0, 1.0);
    let level = unit(level).map(|v| {
        if dot(v, seen_down) < 0.0 {
            scaled(v, -1.0)
        } else {
            v
        }
    });
    let flat = unit(sub(down, scaled(normal, dot(down, normal))));
    let y = match (level, flat) {
        (Some(a), Some(b)) => unit(add(scaled(a, sure), scaled(b, 1.0 - sure))),
        (a, b) => a.or(b),
    }?;
    let z = scaled(normal, -1.0);
    Some(columns(unit(cross(y, z))?, y, z))
}

#[must_use]
pub fn lying(media: Uuid, frame: i64, tracks: &[u32], short_edge: f64) -> Option<Lying> {
    let solved = super::solved(media, frame)?;
    let pose = super::poses::pose_near(&solved.solve, frame)?;
    let mut picked = Vec::new();
    let mut seen = Vec::new();
    for point in &solved.solve.points {
        let Some(at) = onto_picture(pose, point.position) else {
            continue;
        };
        let found = Seen {
            id: point.track,
            position: point.position,
            at,
        };
        if tracks.contains(&point.track) {
            picked.push(found);
        }
        if (point.frames[0]..=point.frames[1]).contains(&pose.frame) {
            seen.push(found);
        }
    }
    let [right, down, forward] = pose.rotation;
    let found = surface_at(&picked, &seen, pose.position, forward)?;
    let depth = into_view(pose, found.middle)[2];
    let unit = depth / pose.focal_px;
    if !unit.is_finite() || unit <= 0.0 {
        return None;
    }
    let turn = found
        .normal
        .and_then(|n| upright(n, pose, found.middle))
        .unwrap_or_else(|| columns(right, down, forward));
    let least = DISC * short_edge * unit;
    Some(Lying {
        middle: found.middle,
        turn,
        radius: (found.reach * 1.2).clamp(least, WIDEST * least),
        unit,
    })
}

#[must_use]
pub fn disc(media: Uuid, frame: i64, tracks: &[u32], short_edge: f64) -> Option<Disc> {
    let lying = lying(media, frame, tracks, short_edge)?;
    let solved = super::solved(media, frame)?;
    let pose = super::poses::pose_near(&solved.solve, frame)?;
    let (x, y) = (column(&lying.turn, 0), column(&lying.turn, 1));
    let at = |u: f64, v: f64| {
        let along = add(scaled(x, u * lying.radius), scaled(y, v * lying.radius));
        onto_picture(pose, add(lying.middle, along))
    };
    let rim = (0..RIM)
        .map(|k| (k as f64 / RIM as f64 * std::f64::consts::TAU).sin_cos())
        .map(|(s, c)| at(c, s))
        .collect::<Option<Vec<_>>>()?;
    let arms = [(-CROSS, 0.0), (CROSS, 0.0), (0.0, -CROSS), (0.0, CROSS)];
    let cross = arms
        .iter()
        .map(|(u, v)| at(*u, *v))
        .collect::<Option<_>>()?;
    Some(Disc { rim, cross })
}

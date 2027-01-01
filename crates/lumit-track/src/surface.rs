use crate::geom::eigen_ascending;

const NEIGHBOURS: usize = 16;
const EDGE_ON: f64 = 0.06;
const COLLINEAR: f64 = 0.015;
const TRIED: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub id: u32,
    pub position: [f64; 3],
    pub at: [f64; 2],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Surface {
    pub middle: [f64; 3],
    pub normal: Option<[f64; 3]>,
    pub reach: f64,
}

#[must_use]
pub fn surface_at(
    picked: &[Seen],
    seen: &[Seen],
    eye: [f64; 3],
    forward: [f64; 3],
) -> Option<Surface> {
    let middle = mean(picked.iter().map(|p| p.position))?;
    let reach = rms(picked.iter().map(|p| length(sub(p.position, middle))));
    let towards = unit(sub(eye, middle)).unwrap_or_else(|| forward.map(|v| -v));
    let fitted = through(picked);
    let normal = fitted
        .map(|(_, n)| n)
        .or_else(|| around(picked, seen, middle, eye, towards))
        .map(|n| {
            if dot(n, towards) < 0.0 {
                n.map(|v| -v)
            } else {
                n
            }
        })
        .filter(|n| dot(*n, towards) > EDGE_ON);
    let off = match (fitted, normal) {
        (Some((at, _)), Some(n)) => n.map(|v| v * dot(sub(at, middle), n)),
        _ => [0.0; 3],
    };
    let middle = [0, 1, 2].map(|k| middle[k] + off[k]);
    Some(Surface {
        middle,
        normal,
        reach,
    })
}

fn through(picked: &[Seen]) -> Option<([f64; 3], [f64; 3])> {
    let all: Vec<([f64; 3], f64)> = picked.iter().map(|p| (p.position, 1.0)).collect();
    let whole = plane(&all)?;
    if picked.len() < 5 {
        return Some(whole);
    }
    let offs = |(at, n): ([f64; 3], [f64; 3])| {
        let mut offs: Vec<f64> = all.iter().map(|(p, _)| dot(sub(*p, at), n).abs()).collect();
        offs.sort_by(f64::total_cmp);
        offs[offs.len() / 2]
    };
    let few: Vec<[f64; 3]> = (0..TRIED.min(all.len()))
        .map(|k| all[k * all.len() / TRIED.min(all.len())].0)
        .collect();
    let mut best = (offs(whole), whole);
    for (i, a) in few.iter().enumerate() {
        for (j, b) in few.iter().enumerate().skip(i + 1) {
            for c in few.iter().skip(j + 1) {
                let (ab, ac) = (sub(*b, *a), sub(*c, *a));
                let n = cross(ab, ac);
                if length(n) < 0.1 * length(ab) * length(ac) {
                    continue;
                }
                let Some(n) = unit(n) else { continue };
                let off = offs((*a, n));
                if off < best.0 {
                    best = (off, (*a, n));
                }
            }
        }
    }
    let (off, (at, n)) = best;
    let held: Vec<_> = all
        .iter()
        .filter(|(p, _)| dot(sub(*p, at), n).abs() <= 4.0 * off)
        .copied()
        .collect();
    Some(plane(&held).unwrap_or((at, n)))
}

fn around(
    picked: &[Seen],
    seen: &[Seen],
    middle: [f64; 3],
    eye: [f64; 3],
    towards: [f64; 3],
) -> Option<[f64; 3]> {
    let at = [0, 1].map(|k| picked.iter().map(|p| p.at[k]).sum::<f64>() / picked.len() as f64);
    let mut near: Vec<(f64, &Seen)> = seen
        .iter()
        .map(|p| ((p.at[0] - at[0]).hypot(p.at[1] - at[1]), p))
        .filter(|(d, _)| d.is_finite())
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.id.cmp(&b.1.id)));
    near.truncate(NEIGHBOURS);
    let typical = near.get(near.len() / 2)?.0.max(1e-9);
    let depth = length(sub(middle, eye));
    let across = rms(near.iter().map(|(_, p)| {
        let d = sub(p.position, middle);
        let along = dot(d, towards);
        (dot(d, d) - along * along).max(0.0).sqrt()
    }));
    let limit = (0.12 * across).max(0.004 * depth);
    if limit <= 0.0 || !limit.is_finite() {
        return None;
    }
    let weigh = |d: f64| 1.0 / (1.0 + (d / typical).powi(2));
    let others: Vec<([f64; 3], f64)> = near
        .iter()
        .map(|(d, p)| (sub(p.position, middle), weigh(*d)))
        .filter(|(p, _)| length(*p) > 1e-9 * depth)
        .collect();
    let mut best: Option<(f64, [f64; 3])> = None;
    for (i, (a, _)) in others.iter().enumerate() {
        for (b, _) in others.iter().skip(i + 1) {
            let wide = length(*a) * length(*b);
            let n = cross(*a, *b);
            if length(n) < 0.1 * wide {
                continue;
            }
            let Some(n) = unit(n).filter(|n| dot(*n, towards).abs() > EDGE_ON) else {
                continue;
            };
            let cost: f64 = others
                .iter()
                .map(|(p, w)| w * (dot(*p, n) / limit).powi(2).min(1.0))
                .sum();
            if best.is_none_or(|(c, _)| cost < c) {
                best = Some((cost, n));
            }
        }
    }
    let (_, rough) = best?;
    let held: Vec<([f64; 3], f64)> = others
        .iter()
        .filter(|(p, _)| dot(*p, rough).abs() <= limit)
        .copied()
        .collect();
    if held.len() < 3 {
        return None;
    }
    let refined = plane(&held).map_or(rough, |(_, n)| n);
    Some(if dot(refined, rough).abs() > 0.9 {
        refined
    } else {
        rough
    })
}

fn plane(points: &[([f64; 3], f64)]) -> Option<([f64; 3], [f64; 3])> {
    let total: f64 = points.iter().map(|(_, w)| w).sum();
    if points.len() < 3 || total <= 0.0 {
        return None;
    }
    let middle = [0, 1, 2].map(|k| points.iter().map(|(p, w)| p[k] * w).sum::<f64>() / total);
    let mut spread = [[0.0; 3]; 3];
    for (p, w) in points {
        let d = sub(*p, middle);
        for (row, a) in spread.iter_mut().zip(d) {
            for (cell, b) in row.iter_mut().zip(d) {
                *cell += w * a * b;
            }
        }
    }
    let (size, axes) = eigen_ascending(&spread);
    if !size[2].is_finite() || size[1] <= COLLINEAR * size[2] {
        return None;
    }
    unit([axes[0][0], axes[1][0], axes[2][0]]).map(|n| (middle, n))
}

fn mean(points: impl Iterator<Item = [f64; 3]>) -> Option<[f64; 3]> {
    let (mut sum, mut n) = ([0.0; 3], 0usize);
    for p in points {
        for (s, v) in sum.iter_mut().zip(p) {
            *s += v;
        }
        n += 1;
    }
    (n > 0).then(|| sum.map(|s| s / n as f64))
}

fn rms(values: impl Iterator<Item = f64>) -> f64 {
    let (mut sum, mut n) = (0.0, 0usize);
    for v in values {
        sum += v * v;
        n += 1;
    }
    if n == 0 {
        0.0
    } else {
        (sum / n as f64).sqrt()
    }
}

#[must_use]
pub fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[must_use]
pub fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[must_use]
pub fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[must_use]
pub fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

#[must_use]
pub fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let n = length(a);
    (n.is_finite() && n > 1e-12).then(|| a.map(|v| v / n))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const EYE: [f64; 3] = [0.0, 0.0, 0.0];
    const AHEAD: [f64; 3] = [0.0, 0.0, 1.0];

    fn seen(id: u32, position: [f64; 3]) -> Seen {
        let at = [0, 1].map(|k| 1000.0 * position[k] / position[2]);
        Seen { id, position, at }
    }

    fn room() -> Vec<Seen> {
        let mut out = Vec::new();
        for i in 0..8 {
            for j in 0..8 {
                let (u, v) = (f64::from(i) * 0.25 - 1.0, f64::from(j) * 0.4);
                let wobble = 0.004 * f64::from((i * 7 + j * 3) % 5 - 2);
                out.push(seen(out.len() as u32, [u, 1.0 + wobble, 3.0 + v]));
                out.push(seen(out.len() as u32, [u, 1.0 - v, 6.2 + wobble]));
            }
        }
        out
    }

    fn turned_from(n: [f64; 3], want: [f64; 3]) -> f64 {
        dot(n, want).clamp(-1.0, 1.0).acos().to_degrees()
    }

    #[test]
    fn a_point_lies_on_the_surface_around_it() {
        let room = room();
        let floor = *room
            .iter()
            .find(|p| p.at[1] > 220.0 && p.at[0].abs() < 90.0)
            .unwrap();
        let n = surface_at(&[floor], &room, EYE, AHEAD)
            .unwrap()
            .normal
            .unwrap();
        assert!(turned_from(n, [0.0, -1.0, 0.0]) < 4.0, "{n:?}");
        let wall = *room
            .iter()
            .find(|p| p.at[1] < -80.0 && p.at[0].abs() < 90.0)
            .unwrap();
        let n = surface_at(&[wall], &room, EYE, AHEAD)
            .unwrap()
            .normal
            .unwrap();
        assert!(turned_from(n, [0.0, 0.0, -1.0]) < 4.0, "{n:?}");
    }

    #[test]
    fn a_stray_point_in_a_selection_does_not_tip_its_plane() {
        let mut picked: Vec<Seen> = room().into_iter().filter(|p| p.at[1] > 180.0).collect();
        picked.truncate(9);
        picked.push(seen(900, [0.1, 0.6, 3.6]));
        let n = surface_at(&picked, &picked, EYE, AHEAD)
            .unwrap()
            .normal
            .unwrap();
        assert!(turned_from(n, [0.0, -1.0, 0.0]) < 6.0, "{n:?}");
    }

    #[test]
    fn two_points_alone_have_no_plane() {
        let two = [seen(1, [0.0, 0.0, 4.0]), seen(2, [0.5, 0.0, 4.0])];
        let flat = surface_at(&two, &two, EYE, AHEAD).unwrap();
        assert_eq!(flat.normal, None);
        assert_eq!(flat.middle, [0.25, 0.0, 4.0]);
    }
}

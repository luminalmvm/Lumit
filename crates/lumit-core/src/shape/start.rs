use super::geometry::cubic_point;

fn nearest_on(ring: &[[f64; 2]], to: [f64; 2]) -> Option<(usize, [f64; 2])> {
    const LEVEL: f64 = 1e-3;
    let nearest: Vec<[f64; 2]> = ring
        .iter()
        .zip(ring.iter().cycle().skip(1))
        .map(|(a, b)| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let along = (to[0] - a[0]) * dx + (to[1] - a[1]) * dy;
            let u = (along / (dx * dx + dy * dy).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
            [a[0] + dx * u, a[1] + dy * u]
        })
        .collect();
    let least = nearest
        .iter()
        .map(|&p| apart(p, to))
        .fold(f64::INFINITY, f64::min);
    let place = |p: [f64; 2]| p[1] + p[0] * 0.37;
    (0..nearest.len())
        .filter(|&i| apart(nearest[i], to) <= least + LEVEL)
        .min_by(|&a, &b| place(nearest[a]).total_cmp(&place(nearest[b])))
        .map(|i| (i, nearest[i]))
}

fn apart(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn along_curve(curves: &[[(f64, f64); 4]], near: [f64; 2], to: [f64; 2]) -> Option<[f64; 2]> {
    const STEPS: usize = 64;
    let at = |c: &[(f64, f64); 4], u: f64| {
        let (x, y) = cubic_point(*c, u);
        [x, y]
    };
    let (_, curve, u) = curves
        .iter()
        .flat_map(|c| (0..=STEPS).map(move |k| (c, k as f64 / STEPS as f64)))
        .map(|(c, u)| (apart(at(c, u), near), c, u))
        .min_by(|a, b| a.0.total_cmp(&b.0))?;
    let window = 2.0 / STEPS as f64;
    let (mut low, mut high) = ((u - window).max(0.0), (u + window).min(1.0));
    for _ in 0..40 {
        let (a, b) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
        if apart(at(curve, a), to) <= apart(at(curve, b), to) {
            high = b;
        } else {
            low = a;
        }
    }
    Some(at(curve, (low + high) / 2.0))
}

pub(super) fn start_near(ring: &mut Vec<[f64; 2]>, from: [f64; 2], curves: &[[(f64, f64); 4]]) {
    const SAME: f64 = 1e-6;
    const BULGE: f64 = 0.05;
    let Some((mut edge, mut point)) = nearest_on(ring, from) else {
        return;
    };
    if apart(point, from) > SAME {
        if let Some(exact) = along_curve(curves, point, from) {
            if let Some((i, on)) = nearest_on(ring, exact) {
                let long = apart(ring[i], ring[(i + 1) % ring.len()]);
                if apart(on, exact) <= long * BULGE && apart(exact, point) <= long {
                    (edge, point) = (i, exact);
                }
            }
        }
    }
    ring.rotate_left(edge);
    if apart(ring[0], point) > SAME {
        ring.rotate_left(1);
        if apart(ring[0], point) > SAME {
            ring.insert(0, point);
        }
    }
}

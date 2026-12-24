use uuid::Uuid;

use super::retime::GroupClocks;
use crate::anim::{Animation, Property};

const NUDGE: f64 = 1e-7;
const DEEPEST: u32 = 14;

#[must_use]
pub fn clock_table(clocks: &GroupClocks, layer: Uuid, end: f64, step: f64) -> Vec<[f64; 2]> {
    let end = end.max(step);
    let curves = clocks
        .groups(layer)
        .iter()
        .filter_map(|group| group.retime.as_ref());
    curves.fold(vec![[0.0, 0.0], [end, end]], |table, curve| {
        through(&table, curve, step / 2000.0)
    })
}

fn through(table: &[[f64; 2]], curve: &Property, near: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    for pair in table.windows(2) {
        let (Some(&[c0, o0]), Some(&[c1, o1])) = (pair.first(), pair.last()) else {
            continue;
        };
        if c1 <= c0 {
            continue;
        }
        let own = |c: f64| o0 + (o1 - o0) * ((c - c0) / (c1 - c0));
        let at = |c: f64| curve.value_at(own(c));
        let mut cuts = vec![c0, c1];
        if let Animation::Keyframed(keys) = &curve.animation {
            let (low, high) = (o0.min(o1), o0.max(o1));
            let times = keys.iter().map(|key| key.time.to_f64());
            let inside = times.filter(|t| low < *t && *t < high);
            cuts.extend(inside.map(|t| c0 + (c1 - c0) * ((t - o0) / (o1 - o0))));
        }
        cuts.sort_by(f64::total_cmp);
        for cut in cuts.windows(2) {
            let (Some(&a), Some(&b)) = (cut.first(), cut.last()) else {
                continue;
            };
            if b - a < NUDGE * 4.0 {
                continue;
            }
            let side = |at_end: f64, inside: f64| {
                let (exact, limit) = (at(at_end), at(inside));
                if (exact - limit).abs() < NUDGE * 1000.0 {
                    exact
                } else {
                    limit
                }
            };
            let (from, to) = ([a, side(a, a + NUDGE)], [b, side(b, b - NUDGE)]);
            out.push(from);
            bend(&at, from, to, near, DEEPEST, &mut out);
            out.push(to);
        }
    }
    straightened(&out, near)
}

fn bend(
    at: &impl Fn(f64) -> f64,
    from: [f64; 2],
    to: [f64; 2],
    near: f64,
    deeper: u32,
    out: &mut Vec<[f64; 2]>,
) {
    let along = |part: f64| from[0] + (to[0] - from[0]) * part;
    let straight = |part: f64| from[1] + (to[1] - from[1]) * part;
    let off = |part: f64| (at(along(part)) - straight(part)).abs();
    if deeper == 0 || [0.25, 0.5, 0.75].into_iter().all(|part| off(part) <= near) {
        return;
    }
    let middle = [along(0.5), at(along(0.5))];
    bend(at, from, middle, near, deeper - 1, out);
    out.push(middle);
    bend(at, middle, to, near, deeper - 1, out);
}

fn straightened(points: &[[f64; 2]], near: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(points.len());
    for &next in points {
        if out.last() == Some(&next) {
            continue;
        }
        if let [.., before, last] = out.as_mut_slice() {
            let (run, rise) = (next[0] - before[0], next[1] - before[1]);
            if last[0] > before[0] && next[0] > last[0] {
                let line = before[1] + rise * ((last[0] - before[0]) / run);
                if (line - last[1]).abs() < near / 1000.0 {
                    *last = next;
                    continue;
                }
            }
        }
        out.push(next);
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::anim::{Keyframe, SideInterp};
    use crate::group::LayerGroup;
    use crate::time::Rational;

    fn curve(interp: SideInterp, keys: &[(i64, f64)]) -> LayerGroup {
        let keys = keys.iter().map(|&(second, value)| Keyframe {
            time: Rational::new(second, 1).unwrap(),
            value,
            interp_in: interp,
            interp_out: interp,
        });
        LayerGroup {
            id: Uuid::now_v7(),
            name: String::new(),
            label: 0,
            position: None,
            pass_through: true,
            retime: Some(Property {
                animation: Animation::Keyframed(keys.collect::<Vec<_>>().into()),
                ..Property::zero()
            }),
            members: Vec::new(),
            effects: Vec::new(),
        }
    }

    fn table(groups: &[&LayerGroup]) -> Vec<[f64; 2]> {
        let layer = Uuid::now_v7();
        let clocks = GroupClocks::of(layer, groups.to_vec());
        clock_table(&clocks, layer, 10.0, 0.04)
    }

    #[test]
    fn a_table_is_as_short_as_its_curve_allows() {
        let half = curve(SideInterp::Linear, &[(0, 0.0), (10, 5.0)]);
        let back = curve(SideInterp::Linear, &[(0, 0.0), (4, 4.0), (10, 1.0)]);
        let cut = curve(SideInterp::Hold, &[(0, 2.0), (3, 7.0)]);
        assert_eq!(table(&[&half]), [[0.0, 0.0], [10.0, 5.0]]);
        assert_eq!(table(&[&back]), [[0.0, 0.0], [4.0, 4.0], [10.0, 1.0]]);
        assert_eq!(
            table(&[&cut]),
            [[0.0, 2.0], [3.0, 2.0], [3.0, 7.0], [10.0, 7.0]]
        );
        assert_eq!(
            table(&[&half, &cut]),
            [[0.0, 2.0], [6.0, 2.0], [6.0, 7.0], [10.0, 7.0]],
            "a jump in a group inside a slowed one"
        );
    }

    #[test]
    fn a_table_follows_an_eased_curve() {
        let ease = SideInterp::Bezier {
            speed: 0.0,
            influence: 0.5,
        };
        let eased = curve(ease, &[(0, 0.0), (10, 5.0)]);
        let half = curve(SideInterp::Linear, &[(0, 0.0), (10, 5.0)]);
        let made = table(&[&half, &eased]);
        assert!(made.len() < 400, "{}", made.len());
        for i in 0..=1000 {
            let c = f64::from(i) / 100.0;
            let next = made.iter().position(|p| p[0] >= c).unwrap().max(1);
            let ([c0, o0], [c1, o1]) = (made[next - 1], made[next]);
            let own = o0 + (o1 - o0) * ((c - c0) / (c1 - c0));
            let want = eased.retime.as_ref().unwrap().value_at(c / 2.0);
            assert!((own - want).abs() < 1e-4, "{c}: {own} for {want}");
        }
    }
}

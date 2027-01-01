use std::borrow::Cow;

use i_overlay::core::fill_rule::FillRule;
use i_overlay::core::overlay_rule::OverlayRule;
use i_overlay::float::single::SingleFloatOverlay;

type Ring = Vec<[f64; 2]>;

const FARTHEST: f64 = 1e100;
const NARROWEST: f64 = 1e-100;

pub(super) fn in_reach(p: &[f64; 2]) -> bool {
    p.iter().all(|v| v.abs() <= FARTHEST)
}

pub(super) fn drawn_width(width: f64) -> bool {
    (NARROWEST..=FARTHEST).contains(&width)
}

pub(crate) fn joined(a: &[Ring], b: &[Ring], rule: OverlayRule) -> Vec<Ring> {
    let (a, b) = (reachable(a), reachable(b));
    if across(a.iter().chain(b.iter()).flatten()) < NARROWEST {
        return Vec::new();
    }
    let shapes = a.as_ref().overlay(&b.as_ref(), rule, FillRule::NonZero);
    shapes.into_iter().flatten().collect()
}

fn reachable(rings: &[Ring]) -> Cow<'_, [Ring]> {
    if rings.iter().flatten().all(in_reach) {
        return Cow::Borrowed(rings);
    }
    let kept = rings.iter().map(|ring| {
        let points = ring.iter().copied();
        points.filter(in_reach).collect()
    });
    Cow::Owned(kept.collect())
}

fn across<'a>(points: impl Iterator<Item = &'a [f64; 2]>) -> f64 {
    let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in points {
        for axis in 0..2 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    (high[0] - low[0]).max(high[1] - low[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(size: f64) -> Vec<Ring> {
        vec![vec![[0.0, 0.0], [size, 0.0], [size, size], [0.0, size]]]
    }

    fn area(rings: &[Ring]) -> f64 {
        let ring = |r: &Ring| -> f64 {
            let pairs = r.iter().zip(r.iter().cycle().skip(1));
            pairs.map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
        };
        rings.iter().map(ring).sum::<f64>().abs()
    }

    #[test]
    fn points_that_are_nowhere_are_left_out_of_a_join() {
        for lost in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::MAX, -1e200] {
            for at in 0..5 {
                let mut a = square(10.0);
                a[0].insert(at, [lost, 3.0]);
                let made = joined(&a, &square(4.0), OverlayRule::Difference);
                assert!(
                    (area(&made) - 84.0).abs() < 1e-3,
                    "{lost} at {at}: {made:?}"
                );
            }
        }
        let nothing = vec![vec![[f64::NAN; 2]; 4]];
        assert!(joined(&nothing, &nothing, OverlayRule::Union).is_empty());
        let made = joined(&nothing, &square(4.0), OverlayRule::Union);
        assert!((area(&made) - 16.0).abs() < 1e-3);
    }

    #[test]
    fn shapes_of_no_size_join_to_nothing_and_small_ones_still_join() {
        for size in [0.0, f64::from_bits(9), 1e-310, 1e-240, 1e-120] {
            let made = joined(&square(size), &square(size / 2.0), OverlayRule::Union);
            assert!(made.is_empty(), "{size:e}");
        }
        for size in [1e-90_f64, 1e-6, 1.0, 1e6, 1e60] {
            let made = joined(&square(size), &square(size / 2.0), OverlayRule::Difference);
            assert!(
                (area(&made) / (size * size) - 0.75).abs() < 1e-3,
                "{size:e}"
            );
        }
    }
}

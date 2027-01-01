use lumit_core::time::Rational;

use super::Conv;

const MOST_POINTS: u64 = 2_000_000;
const ALWAYS_POINTS: u64 = 150_000;

pub(super) fn frames(
    conv: &mut Conv<'_>,
    (mut first, mut last): (Rational, Rational),
    points: usize,
) -> Vec<Rational> {
    let frame = conv.tb.rate().frame_duration();
    let mut step = frame.map_or(Rational::ONE, |d| d.0);
    let points = (points as u64).max(1);
    let left = MOST_POINTS.saturating_sub(conv.report.shape_points);
    let most = left.max(ALWAYS_POINTS) / points;
    if keys_between(first, last, step) > most as f64 {
        conv.report.shape_keys_apart = true;
        let (from, to) = (first.max(conv.span.0), last.min(conv.span.1));
        if from < to {
            (first, last) = (from, to);
        }
        let count = keys_between(first, last, step);
        if count > most as f64 {
            let share = (left / 2).max(ALWAYS_POINTS) / points;
            let apart = (count / share.max(1) as f64).ceil() as i64;
            let wider = Rational::new(apart, 1).and_then(|n| step.checked_mul(n));
            let Ok(wider) = wider else {
                return vec![first, last];
            };
            step = wider;
        }
    }
    let mut out = vec![first];
    let mut t = first;
    while t < last {
        let Ok(next) = t.checked_add(step) else { break };
        t = next.min(last);
        out.push(t);
    }
    let made = (out.len() as u64).saturating_mul(points);
    conv.report.shape_points = conv.report.shape_points.saturating_add(made);
    out
}

fn keys_between(first: Rational, last: Rational, step: Rational) -> f64 {
    let frames = (last.to_f64() - first.to_f64()) / step.to_f64();
    frames.max(0.0).ceil() + 1.0
}

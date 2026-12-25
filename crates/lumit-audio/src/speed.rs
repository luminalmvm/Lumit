//! Sound played at a speed other than its source's, read through a retime.
//!
//! Two ways to play it. [`tape`] reads the source faster or slower, so the
//! pitch rises and falls with the speed. [`keep_pitch`] lays short overlapping
//! grains of the source end to end at the speed the retime asks for, each one
//! nudged to line up with the last, so the pitch stays where it was.
//!
//! Both take a position table: where in the source (in frames, from the start
//! of the slice handed in) each output frame reads, one entry every [`STEP`]
//! output frames and straight lines between. A speed ramp, a freeze or a run
//! backwards are all just a table.

use std::sync::atomic::{AtomicBool, Ordering};

pub const STEP: usize = 64;

fn position(table: &[f64], i: usize) -> f64 {
    let c = i / STEP;
    let along = (i % STEP) as f64 / STEP as f64;
    let a = table.get(c).copied().unwrap_or(f64::NAN);
    if along == 0.0 {
        return a;
    }
    let b = table.get(c + 1).copied().unwrap_or(a);
    a + (b - a) * along
}

/// One stereo frame of interleaved `src`, silent outside it.
fn frame_at(src: &[f32], at: i64) -> (f32, f32) {
    let Ok(i) = usize::try_from(at) else {
        return (0.0, 0.0);
    };
    match (src.get(i * 2), src.get(i * 2 + 1)) {
        (Some(l), Some(r)) => (*l, *r),
        _ => (0.0, 0.0),
    }
}

/// The source read at the table's positions, between samples by a straight
/// line: faster is higher, slower is lower, the way tape plays.
#[must_use]
pub fn tape(src: &[f32], table: &[f64], frames: usize, stop: &AtomicBool) -> Option<Vec<f32>> {
    let mut out = vec![0.0f32; frames * 2];
    let reach = (src.len() / 2) as f64 + 1.0;
    for (i, pair) in out.chunks_exact_mut(2).enumerate() {
        if i % 65_536 == 0 && stop.load(Ordering::Relaxed) {
            return None;
        }
        let p = position(table, i);
        if !(p > -1.0 && p < reach) {
            continue;
        }
        let at = p.floor();
        let f = (p - at) as f32;
        let at = at as i64;
        let (l0, r0) = frame_at(src, at);
        let (l1, r1) = frame_at(src, at + 1);
        pair[0] = l0 + (l1 - l0) * f;
        pair[1] = r0 + (r1 - r0) * f;
    }
    Some(out)
}

/// The source played at the table's speed with its pitch kept.
///
/// Grains 40 ms long overlap by half under a Hann window, which sums to one,
/// so at 100% the source comes back as it was. The middle of each grain is near
/// where the table says, moved by up to 10 ms to where it best matches what the
/// last grain would have carried on into, so the joins don't beat. The last one
/// sits on the end and is never moved, so a clip that carries on from there
/// joins without a step. Where the table runs backwards so do the grains.
#[must_use]
pub fn keep_pitch(
    src: &[f32],
    table: &[f64],
    frames: usize,
    rate: u32,
    stop: &AtomicBool,
) -> Option<Vec<f32>> {
    let grain = ((rate as usize / 25) & !1).max(64);
    let hop = grain / 2;
    let seek = (rate as i64 / 100).max(1);
    let mono = |at: i64| {
        let (l, r) = frame_at(src, at);
        l + r
    };

    let mut out = vec![0.0f32; frames * 2];
    let mut lay = |at: usize, (middle, way): (i64, i64), rise: usize, fall: usize| {
        for j in -(rise as i64)..fall as i64 {
            let Ok(k) = usize::try_from(at as i64 + j) else {
                continue;
            };
            let Some(pair) = out.get_mut(k * 2..k * 2 + 2) else {
                break;
            };
            let span = if j < 0 { rise } else { fall };
            let w = 0.5 + 0.5 * (std::f32::consts::PI * j as f32 / span as f32).cos();
            let (l, r) = frame_at(src, middle + way * j);
            pair[0] += l * w;
            pair[1] += r * w;
        }
    };

    let way = |k: usize| {
        let ahead = position(table, (k + hop / 2).min(frames));
        let back = position(table, k.saturating_sub(hop / 2));
        if ahead < back {
            -1
        } else {
            1
        }
    };
    let end = position(table, frames);
    let steady = if end.is_finite() {
        frames.saturating_sub(hop / 2) / hop
    } else {
        frames.div_ceil(hop)
    };
    let closing = frames - (steady * hop).min(frames);
    let mut last: Option<(i64, i64)> = None;
    for g in 0..=steady {
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let want = position(table, g * hop);
        if want.is_finite() {
            let (want, way) = (want.round() as i64, way(g * hop));
            let middle = match last {
                None => want,
                Some((prev, was)) => {
                    // The place near `want` whose first half sounds most like
                    // what the last grain carries on into. `want` itself
                    // unless another is clearly better, so a steady speed is
                    // never shuffled by a cycle.
                    let score = |d: i64| {
                        let (mut dot, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
                        for j in (0..hop as i64).step_by(4) {
                            let (x, y) = (mono(prev + was * j), mono(d + way * (j - hop as i64)));
                            dot += x * y;
                            a += x * x;
                            b += y * y;
                        }
                        if a > 0.0 && b > 0.0 {
                            dot / (a * b).sqrt()
                        } else {
                            0.0
                        }
                    };
                    let mut best = want;
                    let mut best_score = score(want) + 1e-3;
                    let mut d = want - seek;
                    while d <= want + seek {
                        let s = score(d);
                        if s > best_score {
                            best_score = s;
                            best = d;
                        }
                        d += 2;
                    }
                    best
                }
            };
            let fall = if g == steady && end.is_finite() {
                closing
            } else {
                hop
            };
            lay(g * hop, (middle, way), hop, fall);
            last = Some((middle, way));
        } else {
            last = None;
        }
    }
    if end.is_finite() {
        lay(frames, (end.round() as i64, way(frames)), closing, 0);
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn sine(hz: f32, frames: usize, rate: u32) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin();
                [v, v]
            })
            .collect()
    }

    /// Zero crossings a second, which is twice the pitch.
    fn crossings(s: &[f32], rate: u32) -> f32 {
        let left: Vec<f32> = s.iter().step_by(2).copied().collect();
        let n = left
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        n as f32 * rate as f32 / left.len() as f32
    }

    #[test]
    fn half_speed_tape_drops_an_octave_and_keep_pitch_holds() {
        let rate = 48_000;
        let src = sine(440.0, rate as usize, rate);
        let frames = rate as usize * 2;
        let table: Vec<f64> = (0..=frames / STEP + 1)
            .map(|c| (c * STEP) as f64 * 0.5)
            .collect();
        let never = AtomicBool::new(false);
        let tape = tape(&src, &table, frames, &never).unwrap();
        let kept = keep_pitch(&src, &table, frames, rate, &never).unwrap();
        let body = |s: &[f32]| s[rate as usize / 2..rate as usize * 3].to_vec();
        assert!((crossings(&body(&tape), rate) - 220.0).abs() < 5.0);
        assert!((crossings(&body(&kept), rate) - 440.0).abs() < 10.0);
    }

    #[test]
    fn keep_pitch_at_full_speed_is_the_source() {
        let rate = 48_000;
        let src = sine(440.0, rate as usize, rate);
        let frames = rate as usize / 2;
        let table: Vec<f64> = (0..=frames / STEP + 1).map(|c| (c * STEP) as f64).collect();
        let kept = keep_pitch(&src, &table, frames, rate, &AtomicBool::new(false)).unwrap();
        let worst = kept
            .iter()
            .zip(&src)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn a_clip_run_backwards_is_heard_backwards() {
        let rate = 48_000;
        let src: Vec<f32> = (0..rate as usize)
            .flat_map(|i| {
                let t = i as f32 / rate as f32;
                [(std::f32::consts::TAU * (200.0 + 600.0 * t) * t).sin(); 2]
            })
            .collect();
        let frames = 30_000;
        let table: Vec<f64> = (0..=frames / STEP + 1)
            .map(|c| 40_000.0 - (c * STEP) as f64)
            .collect();
        let kept = keep_pitch(&src, &table, frames, rate, &AtomicBool::new(false)).unwrap();
        let worst = (0..frames)
            .map(|i| (kept[i * 2] - src[(40_000 - i) * 2]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn a_piece_that_carries_on_joins_without_a_step() {
        let rate = 48_000;
        let src: Vec<f32> = sine(310.0, rate as usize * 3, rate)
            .iter()
            .zip(sine(733.0, rate as usize * 3, rate))
            .map(|(a, b)| (a + b) * 0.5)
            .collect();
        let steepest = |s: &[f32]| {
            let steps = s.windows(3).map(|w| (w[2] - w[0]).abs());
            steps.fold(0.0f32, f32::max)
        };
        for speed in [0.5, 2.0, 1.37, -1.0] {
            let from = if speed < 0.0 { 100_000.0 } else { 9_000.0 };
            let piece = |first: usize, frames: usize| {
                let table: Vec<f64> = (0..=frames / STEP + 1)
                    .map(|c| from + (first + c * STEP) as f64 * speed)
                    .collect();
                keep_pitch(&src, &table, frames, rate, &AtomicBool::new(false)).unwrap()
            };
            for cut in [300, 700, 11_200, 14_013] {
                let mut joined = piece(0, cut);
                joined.extend(piece(cut, 9_000));
                let step = steepest(&joined[(cut - 40) * 2..(cut + 40) * 2]);
                assert!(
                    step < steepest(&src) * 1.2,
                    "{step} at {cut}, {speed} times"
                );
            }
        }
    }

    #[test]
    fn a_click_is_heard_when_its_picture_is_shown() {
        let rate = 48_000;
        let mut src = vec![0.0f32; 96_000 * 2];
        for v in &mut src[48_000 * 2..48_040 * 2] {
            *v = 1.0;
        }
        for (speed, from) in [(2.0, 0.0), (0.5, 30_000.0), (-1.0, 90_000.0)] {
            let frames = 60_000;
            let table: Vec<f64> = (0..=frames / STEP + 1)
                .map(|c| from + (c * STEP) as f64 * speed)
                .collect();
            let out = keep_pitch(&src, &table, frames, rate, &AtomicBool::new(false)).unwrap();
            let (sum, at) = out
                .chunks_exact(2)
                .enumerate()
                .fold((0.0, 0.0), |(sum, at), (i, p)| {
                    (sum + f64::from(p[0]), at + i as f64 * f64::from(p[0]))
                });
            let off = at / sum - (48_020.0 - from) / speed;
            assert!(off.abs() < 240.0, "{off} frames out at {speed} times");
        }
    }
}

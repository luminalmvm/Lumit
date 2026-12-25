//! Sound played at a speed other than its source's, read through a retime.
//!
//! Two ways to play it. A [`Grid::tape`] reads the source faster or slower, so
//! the pitch rises and falls with the speed. A [`Grid::keep_pitch`] lays short
//! overlapping grains of the source end to end at the speed the retime asks
//! for, each one nudged to line up with the last, so the pitch stays where it
//! was.
//!
//! Both take a position table: where in the source (in frames) an output frame
//! reads, one entry every [`STEP`] output frames and straight lines between. A
//! speed ramp or a run backwards is just a table. Where the table stands still
//! both are silent.
//!
//! The table and the grains sit on the timeline's own frames rather than the
//! clip's, so a clip cut in two, or read a window at a time, sounds as it did
//! whole.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};

pub const STEP: usize = 64;

const STILL: f64 = 1e-3;

/// How many grains follow one another before one is laid exactly where the
/// table says: the furthest back a window has to start to match the whole.
const ANCHOR_HOPS: i64 = 24;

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

/// The source as the table reads it. `src` starts at source frame `first`.
#[derive(Clone, Copy)]
pub struct Reading<'a> {
    pub src: &'a [f32],
    pub first: usize,
    pub table: &'a [f64],
}

/// The output frames a stretch of sound covers, and the ones its position
/// table is asked for.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    start: i64,
    frames: usize,
    from: i64,
    entries: usize,
    hop: Option<usize>,
}

impl Grid {
    #[must_use]
    pub fn tape(start: i64, frames: usize) -> Self {
        let step = STEP as i64;
        Self::over(
            start,
            frames,
            start - step..start + frames as i64 + step,
            None,
        )
    }

    #[must_use]
    pub fn keep_pitch(start: i64, frames: usize, rate: u32) -> Self {
        let hop = ((rate as usize / 25) & !1).max(64) / 2;
        let h = hop as i64;
        let first = start.div_euclid(h).div_euclid(ANCHOR_HOPS) * ANCHOR_HOPS;
        let last = -(-(start + frames as i64)).div_euclid(h);
        Self::over(
            start,
            frames,
            first * h - h / 2..last * h + h / 2,
            Some(hop),
        )
    }

    fn over(start: i64, frames: usize, reach: Range<i64>, hop: Option<usize>) -> Self {
        let step = STEP as i64;
        let from = reach.start.div_euclid(step) * step;
        let entries = (reach.end - from).div_euclid(step) + 2;
        Self {
            start,
            frames,
            from,
            entries: entries.max(0) as usize,
            hop,
        }
    }

    /// The output frames the table wants a position for, in order.
    pub fn stops(&self) -> impl Iterator<Item = i64> {
        let from = self.from;
        (0..self.entries).map(move |c| from + (c * STEP) as i64)
    }

    /// The stretch played, or `None` once `stop` is set.
    #[must_use]
    pub fn play(&self, reading: Reading<'_>, stop: &AtomicBool) -> Option<Vec<f32>> {
        match self.hop {
            None => self.play_tape(reading, stop),
            Some(hop) => self.play_grains(hop, reading, stop),
        }
    }

    fn position(&self, reading: Reading<'_>, frame: i64) -> f64 {
        let i = usize::try_from(frame - self.from).unwrap_or(0);
        let along = (i % STEP) as f64 / STEP as f64;
        let entry = |c: usize| reading.table.get(c).copied().unwrap_or(f64::NAN);
        let a = entry(i / STEP);
        if along == 0.0 {
            return a - reading.first as f64;
        }
        a + (entry(i / STEP + 1) - a) * along - reading.first as f64
    }

    /// Between samples by a straight line: faster is higher, slower is lower,
    /// the way tape plays.
    fn play_tape(&self, reading: Reading<'_>, stop: &AtomicBool) -> Option<Vec<f32>> {
        let Reading { src, table, .. } = reading;
        let mut out = vec![0.0f32; self.frames * 2];
        let reach = (src.len() / 2) as f64 + 1.0;
        let moves = |c: usize| match (table.get(c), table.get(c + 1)) {
            (Some(a), Some(b)) => (b - a).abs() > STILL * STEP as f64,
            _ => false,
        };
        let gain = |c: usize| f32::from(u8::from(moves(c) || (c > 0 && moves(c - 1))));
        for (i, pair) in out.chunks_exact_mut(2).enumerate() {
            if i % 65_536 == 0 && stop.load(Ordering::Relaxed) {
                return None;
            }
            let frame = self.start + i as i64;
            let p = self.position(reading, frame);
            if !(p > -1.0 && p < reach) {
                continue;
            }
            let at = p.floor();
            let f = (p - at) as f32;
            let k = (frame - self.from).max(0) as usize;
            let (from, to) = (gain(k / STEP), gain(k / STEP + 1));
            let g = from + (to - from) * (k % STEP) as f32 / STEP as f32;
            let at = at as i64;
            let (l0, r0) = frame_at(src, at);
            let (l1, r1) = frame_at(src, at + 1);
            pair[0] = (l0 + (l1 - l0) * f) * g;
            pair[1] = (r0 + (r1 - r0) * f) * g;
        }
        Some(out)
    }

    /// Grains 40 ms long overlap by half under a Hann window, which sums to
    /// one, so at 100% the source comes back as it was. The middle of each
    /// grain is near where the table says, moved by up to 10 ms to where it
    /// best matches what the last grain would have carried on into, so the
    /// joins don't beat. Where the table runs backwards so do the grains.
    fn play_grains(&self, hop: usize, reading: Reading<'_>, stop: &AtomicBool) -> Option<Vec<f32>> {
        let src = reading.src;
        let h = hop as i64;
        // A grain moves by up to 10 ms.
        let seek = (h / 2).max(1);
        let mono = |at: i64| {
            let (l, r) = frame_at(src, at);
            l + r
        };
        let mut out = vec![0.0f32; self.frames * 2];
        let mut lay = |at: i64, middle: i64, way: i64| {
            for j in -h..h {
                let Ok(k) = usize::try_from(at + j - self.start) else {
                    continue;
                };
                let Some(pair) = out.get_mut(k * 2..k * 2 + 2) else {
                    break;
                };
                let w = 0.5 + 0.5 * (std::f32::consts::PI * j as f32 / hop as f32).cos();
                let (l, r) = frame_at(src, middle + way * j);
                pair[0] += l * w;
                pair[1] += r * w;
            }
        };
        let at = |frame: i64| self.position(reading, frame);
        let way = |frame: i64| {
            let (ahead, back, here) = (at(frame + h / 2), at(frame - h / 2), at(frame));
            let still = |other: f64| (other - here).abs() <= STILL * hop as f64;
            if still(ahead) && still(back) {
                0
            } else if ahead < back {
                -1
            } else {
                1
            }
        };
        let first = self.start.div_euclid(h).div_euclid(ANCHOR_HOPS) * ANCHOR_HOPS;
        let end = -(-(self.start + self.frames as i64)).div_euclid(h);
        let mut last: Option<(i64, i64)> = None;
        for g in first..=end {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            if g.rem_euclid(ANCHOR_HOPS) == 0 {
                last = None;
            }
            let (want, way) = (at(g * h), way(g * h));
            if !want.is_finite() || way == 0 {
                last = None;
                continue;
            }
            let want = want.round() as i64;
            let middle = match last {
                None => want,
                Some((prev, was)) => {
                    // The place near `want` whose first half sounds most like
                    // what the last grain carries on into. `want` itself
                    // unless another is clearly better, so a steady speed is
                    // never shuffled by a cycle.
                    let score = |d: i64| {
                        let (mut dot, mut a, mut b) = (0.0f32, 0.0f32, 0.0f32);
                        for j in (0..h).step_by(4) {
                            let (x, y) = (mono(prev + was * j), mono(d + way * (j - h)));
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
                    for d in (want - seek..=want + seek).step_by(2) {
                        let s = score(d);
                        if s > best_score {
                            best_score = s;
                            best = d;
                        }
                    }
                    best
                }
            };
            lay(g * h, middle, way);
            last = Some((middle, way));
        }
        Some(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn sine(hz: f32, frames: usize) -> Vec<f32> {
        (0..frames)
            .flat_map(|i| {
                let v = (std::f32::consts::TAU * hz * i as f32 / RATE as f32).sin();
                [v, v]
            })
            .collect()
    }

    fn play(grid: Grid, src: &[f32], at: impl Fn(f64) -> f64) -> Vec<f32> {
        let table: Vec<f64> = grid.stops().map(|f| at(f as f64)).collect();
        let reading = Reading {
            src,
            first: 0,
            table: &table,
        };
        grid.play(reading, &AtomicBool::new(false)).unwrap()
    }

    fn kept(src: &[f32], out: Range<i64>, at: impl Fn(f64) -> f64) -> Vec<f32> {
        let frames = (out.end - out.start) as usize;
        play(Grid::keep_pitch(out.start, frames, RATE), src, at)
    }

    fn tape(src: &[f32], out: Range<i64>, at: impl Fn(f64) -> f64) -> Vec<f32> {
        play(
            Grid::tape(out.start, (out.end - out.start) as usize),
            src,
            at,
        )
    }

    /// Zero crossings a second, which is twice the pitch.
    fn crossings(s: &[f32]) -> f32 {
        let left: Vec<f32> = s.iter().step_by(2).copied().collect();
        let n = left
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        n as f32 * RATE as f32 / left.len() as f32
    }

    fn apart(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn half_speed_tape_drops_an_octave_and_keep_pitch_holds() {
        let src = sine(440.0, RATE as usize);
        let out = 0..i64::from(RATE) * 2;
        let body = |s: &[f32]| s[RATE as usize / 2..RATE as usize * 3].to_vec();
        let low = tape(&src, out.clone(), |f| f * 0.5);
        assert!((crossings(&body(&low)) - 220.0).abs() < 5.0);
        let same = kept(&src, out, |f| f * 0.5);
        assert!((crossings(&body(&same)) - 440.0).abs() < 10.0);
    }

    #[test]
    fn keep_pitch_at_full_speed_is_the_source() {
        let src = sine(440.0, RATE as usize);
        let worst = apart(&kept(&src, 0..24_000, |f| f), &src);
        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn a_frozen_stretch_is_silent() {
        let src = sine(440.0, RATE as usize * 2);
        let at = |f: f64| f.min(9_600.0) + (f - 24_000.0).max(0.0);
        for out in [tape(&src, 0..30_000, at), kept(&src, 0..30_000, at)] {
            let loudest = |part: Range<usize>| {
                let part = &out[part.start * 2..part.end * 2];
                part.iter().fold(0.0f32, |top, s| top.max(s.abs()))
            };
            assert!(loudest(2_000..8_000) > 0.9 && loudest(25_500..29_000) > 0.9);
            assert_eq!(loudest(11_100..22_500), 0.0);
        }
    }

    #[test]
    fn a_clip_that_turns_round_plays_through_the_turn() {
        let src = sine(440.0, RATE as usize);
        let out = kept(&src, 0..19_200, |f| 9_600.0 - (f - 9_600.0).abs());
        for part in out[8_000 * 2..11_200 * 2].chunks(400) {
            assert!(part.iter().fold(0.0f32, |top, s| top.max(s.abs())) > 0.5);
        }
    }

    #[test]
    fn a_clip_run_backwards_is_heard_backwards() {
        let src: Vec<f32> = (0..RATE as usize)
            .flat_map(|i| {
                let t = i as f32 / RATE as f32;
                [(std::f32::consts::TAU * (200.0 + 600.0 * t) * t).sin(); 2]
            })
            .collect();
        let out = kept(&src, 0..30_000, |f| 40_000.0 - f);
        let worst = (0..30_000)
            .map(|i| (out[i * 2] - src[(40_000 - i) * 2]).abs())
            .fold(0.0f32, f32::max);
        assert!(worst < 1e-3, "{worst}");
    }

    #[test]
    fn a_clip_cut_in_two_sounds_as_it_did_whole() {
        let src: Vec<f32> = sine(310.0, RATE as usize * 3)
            .iter()
            .zip(sine(733.0, RATE as usize * 3))
            .map(|(a, b)| (a + b) * 0.5)
            .collect();
        for speed in [0.5, 2.0, 1.37, -1.0] {
            let from = if speed < 0.0 { 100_000.0 } else { 9_000.0 };
            let at = |f: f64| from + f * speed;
            for keep_pitch in [false, true] {
                let read = |out: Range<i64>| match keep_pitch {
                    true => kept(&src, out, at),
                    false => tape(&src, out, at),
                };
                let whole = read(0..23_013);
                for cut in [300, 700, 11_200, 14_013] {
                    let mut joined = read(0..cut);
                    joined.extend(read(cut..23_013));
                    let apart = apart(&whole, &joined);
                    assert!(apart < 1e-6, "{apart} at {cut}, {speed} times");
                }
            }
        }
    }

    #[test]
    fn a_steady_note_stays_steady() {
        let src = sine(440.0, RATE as usize * 3);
        let out = kept(&src, 0..96_000, |f| 9_000.0 + f * 0.73);
        let quiet = out[4_000 * 2..92_000 * 2]
            .chunks(480)
            .filter(|part| part.iter().fold(0.0f32, |top, s| top.max(s.abs())) < 0.9)
            .count();
        assert!(quiet < 30, "{quiet} of 366");
    }

    #[test]
    fn a_click_is_heard_when_its_picture_is_shown() {
        let mut src = vec![0.0f32; 96_000 * 2];
        src[48_000 * 2..48_040 * 2].fill(1.0);
        for (speed, from) in [(2.0, 0.0), (0.5, 30_000.0), (-1.0, 90_000.0)] {
            let out = kept(&src, 0..60_000, |f| from + f * speed);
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

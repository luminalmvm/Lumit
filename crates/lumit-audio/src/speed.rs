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

/// Every this many grains one is laid exactly where the table says, and the
/// ones between are fitted to both: the furthest a window has to read past
/// either end to match the whole.
const ANCHOR_HOPS: i64 = 48;

fn anchors(hop: i64, start: i64, end: i64) -> (i64, i64) {
    let first = start.div_euclid(hop).div_euclid(ANCHOR_HOPS) * ANCHOR_HOPS;
    let last = -(-end).div_euclid(hop * ANCHOR_HOPS) * ANCHOR_HOPS;
    (first, last)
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
        let (first, last) = anchors(h, start, start + frames as i64);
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
    /// grain is near where the table says, moved by up to 10 ms. Between two
    /// anchors the grains take the places whose joins match best together, so
    /// the joins don't beat. Where the table runs backwards so do the grains.
    fn play_grains(&self, hop: usize, reading: Reading<'_>, stop: &AtomicBool) -> Option<Vec<f32>> {
        let src = reading.src;
        let h = hop as i64;
        let mut out = vec![0.0f32; self.frames * 2];
        let window: Vec<f32> = (-h..h)
            .map(|j| 0.5 + 0.5 * (std::f32::consts::PI * j as f32 / hop as f32).cos())
            .collect();
        let mut lay = |g: i64, (middle, way): Place| {
            for (j, w) in (-h..h).zip(&window) {
                let Ok(k) = usize::try_from(g * h + j - self.start) else {
                    continue;
                };
                let Some(pair) = out.get_mut(k * 2..k * 2 + 2) else {
                    break;
                };
                let (l, r) = frame_at(src, middle + way * j);
                pair[0] += l * w;
                pair[1] += r * w;
            }
        };
        let at = |frame: i64| self.position(reading, frame);
        let wanted = |g: i64| -> Place {
            let (ahead, back, here) = (at(g * h + h / 2), at(g * h - h / 2), at(g * h));
            let still = |other: f64| (other - here).abs() <= STILL * hop as f64;
            if !here.is_finite() || (still(ahead) && still(back)) {
                (0, 0)
            } else if ahead < back {
                (here.round() as i64, -1)
            } else {
                (here.round() as i64, 1)
            }
        };
        let (first, last) = anchors(h, self.start, self.start + self.frames as i64);
        let mut joins = Joins::new(src, hop);
        for anchor in (first..last).step_by(ANCHOR_HOPS as usize) {
            let mut places: Vec<Place> = (anchor..=anchor + ANCHOR_HOPS).map(wanted).collect();
            joins.fit(&mut places, stop)?;
            for (g, place) in (anchor..anchor + ANCHOR_HOPS).zip(places) {
                if place.1 != 0 {
                    lay(g, place);
                }
            }
        }
        let closing = wanted(last);
        if closing.1 != 0 {
            lay(last, closing);
        }
        Some(out)
    }
}

type Place = (i64, i64);

const MOVED: f32 = 1e-3;

const APART: i64 = 4;

const NEAR: usize = 3;

const LANES: usize = 8;

struct Joins<'a> {
    src: &'a [f32],
    hop: i64,
    points: usize,
    tail: Half,
    head: Half,
    products: [Vec<f64>; 2],
    score: Vec<f32>,
    next: Vec<f32>,
    line: Vec<f32>,
}

impl<'a> Joins<'a> {
    fn new(src: &'a [f32], hop: usize) -> Self {
        Self {
            src,
            hop: hop as i64,
            points: hop.div_ceil(APART as usize),
            tail: Half::default(),
            head: Half::default(),
            products: Default::default(),
            score: Vec::new(),
            next: Vec::new(),
            line: Vec::new(),
        }
    }

    fn fit(&mut self, places: &mut [Place], stop: &AtomicBool) -> Option<()> {
        let total = places.len();
        let mut at = 0;
        for run in places.chunk_by_mut(|a, b| (a.1 == 0) == (b.1 == 0)) {
            at += run.len();
            let carries_on = |w: &[Place]| w[1].1 == w[0].1 && w[1].0 == w[0].0 + w[0].1 * self.hop;
            if run.windows(2).all(carries_on) {
                continue;
            }
            let reach = (self.hop / 2 / APART).max(1) as usize;
            self.best_line(run, (APART, reach), at == total, stop)?;
            self.best_line(run, (1, NEAR), at == total, stop)?;
        }
        Some(())
    }

    fn best_line(
        &mut self,
        run: &mut [Place],
        (step, reach): (i64, usize),
        pinned: bool,
        stop: &AtomicBool,
    ) -> Option<()> {
        let places = reach * 2 + 1;
        for scores in [&mut self.score, &mut self.next, &mut self.line] {
            scores.clear();
            scores.resize(places, 0.0);
        }
        for products in &mut self.products {
            products.clear();
            products.resize(places, 0.0);
        }
        let mut from: Vec<Vec<u16>> = Vec::with_capacity(run.len());
        for (i, pair) in run.windows(2).enumerate() {
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let (src, hop, points) = (self.src, self.hop, self.points);
            let (tail, head) = (pair[0], pair[1]);
            self.tail.read(src, tail, 0, (step, reach), points);
            self.head.read(src, head, -hop, (step, reach), points);
            let mut came = vec![reach as u16; places];
            let ends = |at_end: bool| if at_end { reach..reach + 1 } else { 0..places };
            self.join(ends(i == 0), ends(pinned && i + 2 == run.len()), &mut came);
            for (b, score) in self.next.iter_mut().enumerate() {
                *score -= MOVED * (b.abs_diff(reach) as i64 * step * 2) as f32 / self.hop as f32;
            }
            std::mem::swap(&mut self.score, &mut self.next);
            from.push(came);
        }
        let mut place = if pinned { reach } else { best(&self.score).0 };
        for (grain, came) in run.iter_mut().skip(1).zip(&from).rev() {
            grain.0 += grain.1 * step * (place as i64 - reach as i64);
            place = usize::from(came[place]);
        }
        Some(())
    }

    fn join(&mut self, from: Range<usize>, to: Range<usize>, came: &mut [u16]) {
        let points = self.points;
        let first = to.start;
        for b in to {
            let head = self.head.at(b, points);
            let [before, row] = &mut self.products;
            let mut known = from.start;
            if self.head.stride == 1 && b > first && from.len() > 1 {
                let gone = f64::from(self.head.frames[b - 1]);
                let come = f64::from(self.head.frames[b - 1 + points]);
                let tails = self.tail.frames.iter().zip(&self.tail.frames[points..]);
                for ((new, old), (x, y)) in row[1..].iter_mut().zip(&*before).zip(tails) {
                    *new = old - f64::from(*x) * gone + f64::from(*y) * come;
                }
                row[0] = f64::from(product(self.tail.at(0, points), head));
                known = from.end;
            }
            for (a, value) in row.iter_mut().enumerate().take(from.end).skip(known) {
                *value = f64::from(product(self.tail.at(a, points), head));
            }
            let level = self.head.level[b];
            let so_far = self.score.iter().zip(&self.tail.level);
            let line = &mut self.line[from.clone()];
            let known = row[from.clone()].iter().zip(so_far.skip(from.start));
            for (sum, (product, (score, tail))) in line.iter_mut().zip(known) {
                *sum = score + (*product as f32 * tail * level).clamp(-1.0, 1.0);
            }
            let (a, score) = best(line);
            self.next[b] = score;
            came[b] = (from.start + a) as u16;
            self.products.swap(0, 1);
        }
    }
}

#[derive(Default)]
struct Half {
    frames: Vec<f32>,
    stride: usize,
    level: Vec<f32>,
}

impl Half {
    fn read(
        &mut self,
        src: &[f32],
        (middle, way): Place,
        begin: i64,
        (step, reach): (i64, usize),
        points: usize,
    ) {
        const SILENT: f64 = 1e-10;
        let places = reach * 2 + 1;
        let shared = step == APART;
        self.stride = if shared { 1 } else { points };
        self.frames.clear();
        for a in 0..places {
            let first = begin + (a as i64 - reach as i64) * step;
            let count = if shared && a + 1 < places { 1 } else { points };
            self.frames.extend((0..count as i64).map(|m| {
                let (l, r) = frame_at(src, middle + way * (first + m * APART));
                l + r
            }));
        }
        let square = |x: f32| f64::from(x) * f64::from(x);
        let mut sum = 0.0;
        self.level.clear();
        for a in 0..places {
            if shared && a > 0 {
                sum += square(self.frames[a - 1 + points]) - square(self.frames[a - 1]);
            } else {
                sum = self.at(a, points).iter().copied().map(square).sum();
            }
            let level = if sum > SILENT {
                sum.sqrt().recip()
            } else {
                0.0
            };
            self.level.push(level as f32);
        }
    }

    fn at(&self, place: usize, points: usize) -> &[f32] {
        &self.frames[place * self.stride..][..points]
    }
}

fn product(tail: &[f32], head: &[f32]) -> f32 {
    let (tails, heads) = (tail.chunks_exact(LANES), head.chunks_exact(LANES));
    let rest = tails.remainder().iter().zip(heads.remainder());
    let rest: f32 = rest.map(|(x, y)| x * y).sum();
    let mut lanes = [0.0f32; LANES];
    for (x, y) in tails.zip(heads) {
        for ((sum, x), y) in lanes.iter_mut().zip(x).zip(y) {
            *sum += x * y;
        }
    }
    lanes.iter().sum::<f32>() + rest
}

fn best(scores: &[f32]) -> (usize, f32) {
    let mut lanes = [f32::NEG_INFINITY; LANES];
    let chunks = scores.chunks_exact(LANES);
    let rest = chunks.remainder();
    for chunk in chunks {
        for (top, s) in lanes.iter_mut().zip(chunk) {
            *top = if *s > *top { *s } else { *top };
        }
    }
    let top = lanes
        .iter()
        .chain(rest)
        .fold(f32::NEG_INFINITY, |top, s| top.max(*s));
    (scores.iter().position(|s| *s == top).unwrap_or(0), top)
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
    fn a_steady_sound_stays_steady() {
        let chord: Vec<f32> = sine(310.0, RATE as usize * 4)
            .iter()
            .zip(sine(733.0, RATE as usize * 4))
            .map(|(a, b)| (a + b) * 0.5)
            .collect();
        for src in [sine(440.0, RATE as usize * 4), chord] {
            for speed in [0.5, 0.73, 0.8, 1.5] {
                let out = kept(&src, 0..96_000, |f| 9_000.0 + f * speed);
                let level = |s: &[f32]| (s.iter().map(|x| x * x).sum::<f32>() / 1920.0).sqrt();
                let parts: Vec<f32> = out[4_000 * 2..92_000 * 2]
                    .chunks_exact(1_920)
                    .map(level)
                    .collect();
                let mean = parts.iter().sum::<f32>() / parts.len() as f32;
                let least = parts.iter().copied().fold(f32::MAX, f32::min);
                assert!(least > mean * 0.96, "{least} of {mean}, {speed} times");
            }
        }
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

use super::stft::{hann, size_at, Fft, Framer};
use realfft::num_complex::Complex32 as C;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const FRAME_AT_48K: usize = 2048;

const ARRIVING_GAIN: f32 = 3.0;

const UNWIND_PER_HOP: f32 = PI / 24.0;

pub struct PitchShifter {
    frames: Framer,
    shift: Shift,
    queued: [f32; 2],
    dry: Vec<f32>,
    cursor: usize,
    draining: usize,
}

impl PitchShifter {
    #[must_use]
    pub fn new(rate: u32, semitones: f64) -> Self {
        let n = size_at(rate.clamp(8_000, 192_000), FRAME_AT_48K);
        let window = hann(n);
        let change = change_of(semitones);
        let synthesis = window.iter().map(|x| x * (2.0 / 3.0)).collect();
        Self {
            frames: Framer::new(n, n / 4, 2, window, synthesis),
            shift: Shift::new(n, change != 0.0),
            queued: [change; 2],
            dry: vec![0.0; 2 * (n - 1)],
            cursor: 0,
            draining: 0,
        }
    }

    #[must_use]
    pub fn latency(&self) -> usize {
        self.frames.latency()
    }

    pub fn process(&mut self, input: &[f32], output: &mut [f32], semitones: f64) {
        let change = change_of(semitones);
        let Self {
            frames,
            shift,
            queued,
            dry,
            cursor,
            draining,
        } = self;
        frames.process(input, output, |_, channels| {
            shift.run(channels, queued[0]);
            *queued = [queued[1], change];
        });
        if shift.active {
            *draining = 2 * (shift.fft.len() + frames.hop());
        }
        for (&sample, result) in input.iter().zip(output) {
            let delayed = std::mem::replace(&mut dry[*cursor], sample);
            *cursor = (*cursor + 1) % dry.len();
            if *draining == 0 {
                *result = delayed;
            } else {
                *draining -= 1;
            }
        }
    }
}

fn change_of(semitones: f64) -> f32 {
    (semitones / 12.0).exp2() as f32 - 1.0
}

struct Shift {
    fft: Fft,
    bins: [Vec<C>; 2],
    previous: [Vec<C>; 2],
    out: [Vec<C>; 2],
    power: Vec<f32>,
    last_power: Vec<f32>,
    turn: Vec<f32>,
    attack: bool,
    active: bool,
}

impl Shift {
    fn new(n: usize, active: bool) -> Self {
        let fft = Fft::new(n);
        let pair = || [fft.spectrum(), fft.spectrum()];
        let bins = fft.bins();
        Self {
            bins: pair(),
            previous: pair(),
            out: pair(),
            power: vec![0.0; bins],
            last_power: vec![0.0; bins],
            turn: vec![0.0; bins],
            attack: false,
            fft,
            active,
        }
    }

    fn run(&mut self, channels: &mut [Vec<f32>], change: f32) {
        if change == 0.0 && !self.active {
            return;
        }
        for (ch, frame) in channels.iter_mut().enumerate() {
            self.fft.forward(frame, &mut self.bins[ch]);
            self.out[ch].fill(C::default());
        }
        for ((power, l), r) in self.power.iter_mut().zip(&self.bins[0]).zip(&self.bins[1]) {
            *power = l.norm_sqr() + r.norm_sqr();
        }
        let loudest = self.power.iter().copied().fold(0.0, f32::max);
        let floor = (loudest * 1e-8).max(1e-18);

        self.attack = self.active && self.is_attack(floor);
        let end = self.power.len();
        let mut start = 0;
        let mut peak = None;
        let mut lowest = 0;
        for k in 0..end - 1 {
            let p = self.power[k];
            if p < self.power[lowest] {
                lowest = k;
            }
            let over_last = k == 0 || p > self.power[k - 1];
            if p > floor && over_last && p >= self.power[k + 1] {
                if let Some(before) = peak {
                    self.carry(start..lowest, before, change);
                    start = lowest;
                }
                peak = Some(k);
                lowest = k;
            }
        }
        match peak {
            Some(last) => self.carry(start..end, last, change),
            None => self.turn.fill(0.0),
        }
        for (out, frame) in self.out.iter_mut().zip(channels) {
            self.fft.inverse(out, frame);
        }
        std::mem::swap(&mut self.bins, &mut self.previous);
        std::mem::swap(&mut self.power, &mut self.last_power);
        self.active = change != 0.0 || self.turn.iter().any(|turn| *turn != 0.0);
        if !self.active {
            self.last_power.fill(0.0);
            for previous in &mut self.previous {
                previous.fill(C::default());
            }
        }
    }

    fn carry(&mut self, region: std::ops::Range<usize>, k: usize, change: f32) {
        let delta = if k == 0 {
            0.0
        } else {
            (k as f32 + self.off_centre(k)) * change
        };
        let late = (self.attack && k > 0 && change != 0.0)
            .then(|| self.arriving(region.clone()))
            .flatten();
        let turn = if k == 0 {
            0.0
        } else if change == 0.0 {
            let left = self.turn[k];
            left - left.clamp(-UNWIND_PER_HOP, UNWIND_PER_HOP)
        } else if let Some(late) = late {
            -TAU * delta * late
        } else {
            self.turn[k] + FRAC_PI_2 * delta
        };
        let turn = turn - TAU * (turn / TAU).round();
        self.turn[region.clone()].fill(turn);
        if let (Some(late), true) = (late, change > 0.0) {
            self.spread(region, 1.0 + change, late + 0.5);
            return;
        }
        let by = delta.round() as isize;
        let target = k as isize + by;
        let top = self.power.len() as isize - 1;
        if target < 0 || target >= top {
            return;
        }
        let half_turn = if by % 2 == 0 { 0.0 } else { PI };
        let rotation = C::cis(turn + half_turn);
        let from = region.start.max(usize::try_from(-by).unwrap_or(0));
        let until = region.end.min(usize::try_from(top - by).unwrap_or(0));
        for (out, bins) in self.out.iter_mut().zip(&self.bins) {
            for i in from..until {
                out[i.wrapping_add_signed(by)] += bins[i] * rotation;
            }
        }
    }

    fn spread(&mut self, region: std::ops::Range<usize>, ratio: f32, at: f32) {
        let last = self.power.len() - 1;
        let moved = |k: usize| ((k as f32 * ratio).ceil() as usize).min(last);
        let step = C::cis(TAU * at);
        for target in moved(region.start)..moved(region.end) {
            let from = target as f32 / ratio;
            let i = from as usize;
            let part = from - i as f32;
            let rotation = C::cis(-TAU * at * (target - i) as f32);
            for (out, bins) in self.out.iter_mut().zip(&self.bins) {
                out[target] += (bins[i] * (1.0 - part) + bins[i + 1] * step * part) * rotation;
            }
        }
    }

    fn off_centre(&self, k: usize) -> f32 {
        let cross = self.bins[0][k] * self.previous[0][k].conj()
            + self.bins[1][k] * self.previous[1][k].conj();
        if cross.norm_sqr() <= 1e-24 {
            return 0.0;
        }
        let aligned = match k % 4 {
            0 => cross,
            1 => C::new(cross.im, -cross.re),
            2 => -cross,
            _ => C::new(-cross.im, cross.re),
        };
        aligned.arg() / FRAC_PI_2
    }

    fn is_attack(&self, floor: f32) -> bool {
        let (mut heard, mut louder) = (0, 0);
        for (now, before) in self.power.iter().zip(&self.last_power) {
            heard += usize::from(*now > floor);
            louder += usize::from(*now > floor.max(ARRIVING_GAIN * before));
        }
        louder * 5 > heard * 2
    }

    fn arriving(&self, region: std::ops::Range<usize>) -> Option<f32> {
        let now: f32 = self.power[region.clone()].iter().sum();
        let before: f32 = self.last_power[region.clone()].iter().sum();
        if now <= ARRIVING_GAIN * before {
            return None;
        }
        let mut slope = C::default();
        for bins in &self.bins {
            for pair in bins[region.clone()].windows(2) {
                slope += pair[1] * pair[0].conj();
            }
        }
        Some(-(-slope).arg() / TAU)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn moved(input: &[f32], semitones: impl Fn(usize) -> f64) -> Vec<f32> {
        let mut shifter = PitchShifter::new(RATE, semitones(0));
        let late = shifter.latency() * 2;
        let mut fed = input.to_vec();
        fed.resize((input.len() + late).next_multiple_of(1024), 0.0);
        let mut out = vec![0.0; fed.len()];
        for (block, (i, o)) in fed.chunks(1024).zip(out.chunks_mut(1024)).enumerate() {
            shifter.process(i, o, semitones(block * 512));
        }
        out[late..late + input.len()].to_vec()
    }

    fn level(samples: &[f32], hz: f64) -> f64 {
        let step = std::f64::consts::TAU * hz / f64::from(RATE);
        let frames = samples.len() / 2;
        let (mut re, mut im) = (0.0, 0.0);
        for (n, frame) in samples.chunks_exact(2).enumerate() {
            let hann = 1.0 - (std::f64::consts::TAU * n as f64 / frames as f64).cos();
            re += f64::from(frame[0]) * hann * (step * n as f64).cos();
            im += f64::from(frame[0]) * hann * (step * n as f64).sin();
        }
        2.0 * re.hypot(im) / frames as f64
    }

    #[test]
    fn every_note_moves_and_a_dc_offset_does_not() {
        let input: Vec<f32> = (0..RATE as usize)
            .flat_map(|n| {
                let t = n as f64 / f64::from(RATE);
                let note: f64 = (1..=45)
                    .map(|k| {
                        (t * 220.0 * f64::from(k) * std::f64::consts::TAU).sin() / f64::from(k)
                    })
                    .sum();
                [(note * 0.2 + 0.05) as f32; 2]
            })
            .collect();
        for semitones in [-7.0, 7.0] {
            let out = moved(&input, |_| semitones);
            let heard = &out[RATE as usize / 2..RATE as usize * 3 / 2];
            let ratio = (semitones / 12.0).exp2();
            for k in [1, 7, 19, 31] {
                let hz = 220.0 * f64::from(k);
                let (new, old) = (level(heard, hz * ratio), level(heard, hz));
                assert!(
                    new > 20.0 * old,
                    "{semitones}: {hz} Hz kept {old}, moved {new}"
                );
            }
            let mean = heard.iter().map(|x| f64::from(*x)).sum::<f64>() / heard.len() as f64;
            assert!((mean - 0.05).abs() < 0.002, "{semitones}: {mean}");
        }
    }

    #[test]
    fn breath_moves_as_far_as_the_voice() {
        let mut seed = 1_u32;
        let mut last = [0.0_f64; 2];
        let input: Vec<f32> = (0..RATE as usize)
            .flat_map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let white = f64::from(seed) / f64::from(u32::MAX) - 0.5;
                let now = white + 1.7 * last[0] - 0.9 * last[1];
                last = [now, last[0]];
                [(now * 0.1) as f32; 2]
            })
            .collect();
        let crossings = |samples: &[f32]| {
            let turns = samples
                .windows(3)
                .step_by(2)
                .filter(|x| (x[0] < 0.0) != (x[2] < 0.0));
            turns.count() as f64
        };
        let before = crossings(&input);
        for semitones in [-12.0, 7.0, 12.0] {
            let by = (crossings(&moved(&input, |_| semitones)) / before).log2() * 12.0;
            assert!((by - semitones).abs() < 1.5, "{semitones} moved it {by}");
        }
    }

    #[test]
    fn a_click_an_octave_up_stays_sharp() {
        let mut input = vec![0.0; RATE as usize];
        let hits = [12_344, 30_720, 41_000];
        for hit in hits {
            input[hit..hit + 2].fill(0.8);
        }
        let out = moved(&input, |_| 12.0);
        for hit in hits {
            let energy =
                |reach: usize| -> f32 { out[hit - reach..hit + reach].iter().map(|x| x * x).sum() };
            let sharp = energy(240) / energy(4_000);
            assert!(sharp > 0.9, "{hit}: {sharp}");
        }
    }

    #[test]
    fn a_glide_back_to_nought_keeps_its_level_and_ends_untouched() {
        let input: Vec<f32> = (0..RATE as usize * 2)
            .flat_map(|n| {
                [(n as f64 * 440.0 * std::f64::consts::TAU / f64::from(RATE)).sin() as f32 * 0.4; 2]
            })
            .collect();
        let half = RATE as usize / 2;
        let out = moved(&input, |frame| {
            (1.0 - frame as f64 / half as f64).max(0.0) * 0.3
        });
        let quietest = out[half..half * 3]
            .chunks_exact(960)
            .map(|x| (x.iter().map(|s| s * s).sum::<f32>() / 960.0).sqrt())
            .fold(f32::MAX, f32::min);
        assert!(quietest > 0.25, "{quietest}");
        assert_eq!(out[half * 5..], input[half * 5..]);
    }
}

use super::stft::{hann, size_at, Fft, Framer};
use realfft::num_complex::Complex32 as C;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const FRAME_AT_48K: usize = 2048;

const ARRIVING_GAIN: f32 = 3.0;

const UNWIND_PER_HOP: f32 = PI / 24.0;

const RESONANCE_BAND: usize = 16;
const RESONANCE_BANDS: usize = 32;

const HISS_FROM_BIN: usize = 64;
const HISS_BAND: usize = 32;
const HISS_FLATNESS: (f32, f32) = (0.3, 0.5);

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
    hiss: Vec<f32>,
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
            hiss: vec![0.0; bins.saturating_sub(HISS_FROM_BIN).div_ceil(HISS_BAND)],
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
        let resonances = Resonances::new(&self.power, change);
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
                    self.carry(start..lowest, before, change, &resonances);
                    start = lowest;
                }
                peak = Some(k);
                lowest = k;
            }
        }
        match peak {
            Some(last) => self.carry(start..end, last, change, &resonances),
            None => self.turn.fill(0.0),
        }
        if resonances.amount > 0.0 {
            self.keep_hiss(resonances.amount);
        } else {
            self.hiss.fill(0.0);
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

    fn carry(
        &mut self,
        region: std::ops::Range<usize>,
        k: usize,
        change: f32,
        resonances: &Resonances,
    ) {
        let delta = if k == 0 {
            0.0
        } else {
            (k as f32 + self.off_centre(k)) * change
        };
        let turn = if k == 0 {
            0.0
        } else if change == 0.0 {
            let left = self.turn[k];
            left - left.clamp(-UNWIND_PER_HOP, UNWIND_PER_HOP)
        } else if let Some(late) = self.attack.then(|| self.arriving(region.clone())).flatten() {
            -TAU * delta * late
        } else {
            self.turn[k] + FRAC_PI_2 * delta
        };
        let turn = turn - TAU * (turn / TAU).round();
        self.turn[region.clone()].fill(turn);
        let by = delta.round() as isize;
        let target = k as isize + by;
        let top = self.power.len() as isize - 1;
        if target < 0 || target >= top {
            return;
        }
        let half_turn = if by % 2 == 0 { 0.0 } else { PI };
        let rotation = C::from_polar(resonances.gain(k, target as usize), turn + half_turn);
        let from = region.start.max(usize::try_from(-by).unwrap_or(0));
        let until = region.end.min(usize::try_from(top - by).unwrap_or(0));
        for (out, bins) in self.out.iter_mut().zip(&self.bins) {
            for i in from..until {
                out[i.wrapping_add_signed(by)] += bins[i] * rotation;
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

    fn keep_hiss(&mut self, amount: f32) {
        let (none, all) = HISS_FLATNESS;
        for (held, band) in self
            .hiss
            .iter_mut()
            .zip(self.power[HISS_FROM_BIN..].chunks(HISS_BAND))
        {
            let count = band.len() as f32;
            let mean = band.iter().sum::<f32>() / count + 1e-18;
            let logs = band.iter().map(|p| (p / mean + 1e-9).ln()).sum::<f32>() / count;
            let hiss = ((logs.exp() - none) / (all - none)).clamp(0.0, 1.0);
            *held += (hiss - *held) * 0.5;
        }
        for k in HISS_FROM_BIN..self.power.len() {
            let x = (k - HISS_FROM_BIN) as f32 / HISS_BAND as f32 - 0.5;
            let i = x.max(0.0) as usize;
            let next = (i + 1).min(self.hiss.len() - 1);
            let f = (x - i as f32).max(0.0);
            let hiss = self.hiss[i] * (1.0 - f) + self.hiss[next] * f;
            let kept = amount * hiss * ((k - HISS_FROM_BIN) as f32 / HISS_FROM_BIN as f32).min(1.0);
            let moved = 1.0 - kept;
            let level = 1.0 / (kept * kept + moved * moved).sqrt();
            for (out, bins) in self.out.iter_mut().zip(&self.bins) {
                out[k] = (out[k] * moved + bins[k] * kept) * level;
            }
        }
    }
}

struct Resonances {
    levels: [f32; RESONANCE_BANDS],
    amount: f32,
    level: f32,
}

impl Resonances {
    fn new(power: &[f32], change: f32) -> Self {
        let mut raw = [0.0_f32; RESONANCE_BANDS];
        let mut levels = raw;
        let amount = if change < 0.0 {
            (-change - 0.25) * 4.0
        } else {
            (change - 0.35) / 0.65
        };
        let mut amount = amount.clamp(0.0, 1.0);
        if amount > 0.0 {
            let mut total = 0.0;
            let mut strongest = 0.0_f32;
            let mut last = 0.0;
            for (slot, band) in raw.iter_mut().zip(power.chunks(RESONANCE_BAND)) {
                let energy = band.iter().sum::<f32>();
                total += energy;
                strongest = strongest.max(energy + last);
                last = energy;
                *slot = energy.sqrt();
            }
            amount *= ((1.0 - strongest / total.max(1e-14)) * 12.0).clamp(0.0, 1.0);
            if total < 1e-14 {
                amount = 0.0;
            }
            for (i, level) in levels.iter_mut().enumerate() {
                *level = 0.6 * raw[i]
                    + 0.2 * (raw[i.saturating_sub(1)] + raw[(i + 1).min(RESONANCE_BANDS - 1)])
                    + 0.003 * total.sqrt();
            }
        }
        let mut held = Self {
            levels,
            amount,
            level: 1.0,
        };
        if amount > 0.0 {
            let (mut came, mut goes) = (0.0, 0.0);
            for (i, energy) in raw.iter().map(|level| level * level).enumerate() {
                let k = i * RESONANCE_BAND + RESONANCE_BAND / 2;
                let to = (k as f32 * (1.0 + change)) as usize;
                if to < power.len() {
                    came += energy;
                    goes += energy * held.gain(k, to).powi(2);
                }
            }
            held.level = (came / goes.max(1e-14)).sqrt().clamp(0.5, 2.0);
        }
        held
    }

    fn at(&self, k: usize) -> f32 {
        let x = k.saturating_sub(RESONANCE_BAND / 2);
        let i = x / RESONANCE_BAND;
        let f = (x % RESONANCE_BAND) as f32 / RESONANCE_BAND as f32;
        self.levels[i] * (1.0 - f) + self.levels[i + 1] * f
    }

    fn gain(&self, k: usize, to: usize) -> f32 {
        if self.amount == 0.0 {
            return 1.0;
        }
        if k.max(to) >= RESONANCE_BAND * (RESONANCE_BANDS - 1) {
            return self.level;
        }
        let ratio = (self.at(to) / self.at(k)).clamp(0.35, 2.4);
        self.level * (1.0 + self.amount * (ratio - 1.0))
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

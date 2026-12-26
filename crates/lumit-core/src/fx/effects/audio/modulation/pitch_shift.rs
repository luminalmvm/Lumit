use super::super::dsp::stft::{hann, size_at, Fft, Framer};
use super::row;
use crate::fx::{
    audio_chain::AudioProcessor,
    params::ParamId,
    registry::{EffectDef, EffectMetadata},
    schema::EffectSchema,
};
use lumit_fx_macros::Effect;
use realfft::num_complex::Complex32 as C;
use std::{
    f32::consts::FRAC_PI_2,
    sync::{Arc, Mutex},
};

#[derive(Debug, Clone, Copy, PartialEq, Effect)]
#[effect(
    match_name = "audio_pitch_shift",
    label = "Pitch shift",
    version = 1,
    category = Audio,
    cost = Trivial,
    roi = Exact,
    matte = false,
)]
pub struct AudioPitchShift {
    #[bounded(min = -12.0, max = 12.0, default = 0.0, unit = Raw)]
    pub semitones: f32,
    #[bounded(min = -100.0, max = 100.0, default = 0.0, unit = Raw)]
    pub cents: f32,
}
pub struct AudioPitchShiftDef;
impl EffectDef for AudioPitchShiftDef {
    fn schema(&self) -> &'static EffectSchema {
        &<AudioPitchShift as EffectMetadata>::SCHEMA
    }
    fn is_image_op(&self) -> bool {
        false
    }
    fn open_audio(
        &self,
        _: Option<Vec<u8>>,
        _: &[(ParamId, f64)],
        rate: u32,
        _: bool,
    ) -> Option<Arc<dyn AudioProcessor>> {
        let n = size_at(rate.clamp(8000, 192000), 2048);
        let window = hann(n);
        let synthesis = window.iter().map(|x| x * (2.0 / 3.0)).collect();
        let frames = Framer::new(n, n / 4, 2, window, synthesis);
        Some(Arc::new(Pitch {
            delay: frames.latency() as u32,
            state: Mutex::new(PitchState {
                frames,
                shift: Shift::new(n),
                dry: vec![0.0; 2 * (n - 1)],
                cursor: 0,
                draining: 0,
            }),
        }))
    }
}

struct PitchState {
    frames: Framer,
    shift: Shift,
    dry: Vec<f32>,
    cursor: usize,
    draining: usize,
}

struct Pitch {
    delay: u32,
    state: Mutex<PitchState>,
}
impl AudioProcessor for Pitch {
    fn latency(&self) -> u32 {
        self.delay
    }
    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        values: &[(ParamId, f64)],
        _: i64,
    ) -> bool {
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        let control = |id, limit: f64| {
            let v = row(values, id, 0.0);
            if v.is_finite() {
                v.clamp(-limit, limit)
            } else {
                0.0
            }
        };
        let steps = control(AudioPitchShift::SEMITONES, 12.0)
            + control(AudioPitchShift::CENTS, 100.0) / 100.0;
        let change = (steps / 12.0).exp2() as f32 - 1.0;
        let PitchState {
            frames,
            shift,
            dry,
            cursor,
            draining,
        } = &mut *state;
        frames.process(input, output, |_, channels| shift.run(channels, change));
        if change != 0.0 {
            *draining = 2 * (shift.fft.len() + frames.hop());
        } else {
            for (&sample, result) in input.iter().zip(output) {
                let delayed = std::mem::replace(&mut dry[*cursor], sample);
                *cursor += 1;
                if *cursor == dry.len() {
                    *cursor = 0;
                }
                if *draining == 0 {
                    *result = delayed;
                } else {
                    *draining -= 1;
                }
            }
        }
        true
    }
}

struct Envelope {
    levels: [f32; 32],
    amount: f32,
}
impl Envelope {
    fn new(power: &[f32], change: f32) -> Self {
        let mut levels = [0.0; 32];
        let mut amount = if change < 0.0 {
            (-change - 0.25) * 4.0
        } else {
            (change - 0.35) / 0.65
        };
        amount = amount.clamp(0.0, 1.0);
        if amount > 0.0 {
            let mut total = 0.0;
            let mut strongest = 0.0_f32;
            let mut last = 0.0;
            for (slot, band) in levels.iter_mut().zip(power.chunks(16)) {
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
            let raw = levels;
            for (i, level) in levels.iter_mut().enumerate() {
                *level = 0.6 * raw[i]
                    + 0.2 * (raw[i.saturating_sub(1)] + raw[(i + 1).min(31)])
                    + 0.003 * total.sqrt();
            }
        }
        Self { levels, amount }
    }
    fn at(&self, k: usize) -> f32 {
        let x = k.saturating_sub(8);
        let i = x / 16;
        let f = (x % 16) as f32 / 16.0;
        self.levels[i] * (1.0 - f) + self.levels[i + 1] * f
    }
    fn gain(&self, k: usize, to: usize) -> f32 {
        if self.amount == 0.0 || k.max(to) >= 496 {
            return 1.0;
        }
        let ratio = (self.at(to) / self.at(k)).clamp(0.35, 2.4);
        1.0 + self.amount * (ratio - 1.0)
    }
}
struct Shift {
    fft: Fft,
    bins: [Vec<C>; 2],
    previous: [Vec<C>; 2],
    out: [Vec<C>; 2],
    power: Vec<f32>,
    phase: Vec<f32>,
    active: bool,
}
impl Shift {
    fn new(n: usize) -> Self {
        let fft = Fft::new(n);
        let pair = || [fft.spectrum(), fft.spectrum()];
        Self {
            bins: pair(),
            previous: pair(),
            out: pair(),
            power: vec![0.0; fft.bins()],
            phase: vec![0.0; fft.bins()],
            fft,
            active: false,
        }
    }
    fn run(&mut self, channels: &mut [Vec<f32>], change: f32) {
        if change == 0.0 {
            if self.active {
                self.phase.fill(0.0);
                for prev in &mut self.previous {
                    prev.fill(C::default());
                }
                self.active = false;
            }
            return;
        }
        self.active = true;
        for (ch, frame) in channels.iter_mut().enumerate() {
            self.fft.forward(frame, &mut self.bins[ch]);
            self.out[ch].fill(C::default());
        }
        for ((power, l), r) in self.power.iter_mut().zip(&self.bins[0]).zip(&self.bins[1]) {
            *power = l.norm_sqr() + r.norm_sqr();
        }
        let env = Envelope::new(&self.power, change);
        let end = self.power.len();
        let mut noise = 0.0;
        let mut floor = 1e-18_f32;
        if env.amount > 0.0 {
            let high = &self.power[128.min(end)..];
            let peak = high.iter().copied().fold(0.0_f32, f32::max);
            let sum = high.iter().sum::<f32>();
            noise = env.amount * ((sum / (peak + 1e-18) - 5.0) / 15.0).clamp(0.0, 1.0);
            floor = floor.max(self.power.iter().copied().fold(0.0_f32, f32::max) * 1e-8);
        }
        let mut start = 0;
        let mut peak = 0;
        for k in 1..end - 1 {
            let p = self.power[k];
            if p > floor && p > self.power[k - 1] && p >= self.power[k + 1] {
                if peak != 0 {
                    let boundary = (peak + k).div_ceil(2);
                    self.move_band(start, boundary, peak, change, &env);
                    start = boundary;
                }
                peak = k;
            }
        }
        if peak != 0 {
            self.move_band(start, end, peak, change, &env);
        } else {
            self.phase.fill(0.0);
        }
        for (ch, frame) in channels.iter_mut().enumerate() {
            if noise > 0.0 {
                for k in 64..end {
                    let mix = noise * ((k - 64) as f32 / 64.0).min(1.0);
                    self.out[ch][k] = self.out[ch][k] * (1.0 - mix) + self.bins[ch][k] * mix;
                }
            }
            self.fft.inverse(&mut self.out[ch], frame);
        }
        std::mem::swap(&mut self.bins, &mut self.previous);
    }

    fn move_band(&mut self, start: usize, end: usize, k: usize, change: f32, env: &Envelope) {
        let cross = self.bins[0][k] * self.previous[0][k].conj()
            + self.bins[1][k] * self.previous[1][k].conj();
        let correction = if cross.norm_sqr() > 1e-24 {
            let aligned = match k % 4 {
                0 => cross,
                1 => C::new(cross.im, -cross.re),
                2 => -cross,
                _ => C::new(-cross.im, cross.re),
            };
            aligned.arg() / FRAC_PI_2
        } else {
            0.0
        };
        let delta = (k as f32 + correction) * change;
        let phase = (self.phase[k] + FRAC_PI_2 * delta) % std::f32::consts::TAU;
        self.phase[start..end].fill(phase);
        let offset = delta.round() as isize;
        let target = k as isize + offset;
        if target <= 0 || target >= self.power.len() as isize - 1 {
            return;
        }
        let rotation = C::from_polar(
            env.gain(k, target as usize),
            phase
                + if offset % 2 == 0 {
                    0.0
                } else {
                    std::f32::consts::PI
                },
        );
        for ch in 0..2 {
            let from = start.max(1usize.saturating_add_signed(-offset));
            let until = end.min((self.power.len() - 1).saturating_add_signed(-offset));
            for i in from..until {
                self.out[ch][i.wrapping_add_signed(offset)] += self.bins[ch][i] * rotation;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frequency_duration_and_stereo() {
        for (rate, steps, cents) in [
            (48000, 12.0, 0.0),
            (44100, -12.0, 0.0),
            (48000, 0.0, 50.0),
            (48000, 0.0, 0.0),
        ] {
            let values = [
                (AudioPitchShift::SEMITONES, steps),
                (AudioPitchShift::CENTS, cents),
            ];
            let fx = AudioPitchShiftDef
                .open_audio(None, &values, rate, false)
                .unwrap();
            let n = rate as usize;
            let delay = fx.latency() as usize;
            let mut input = vec![0.0; 2 * (n + delay)];
            for i in 0..n {
                let x = (i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.4;
                input[2 * i] = x;
                input[2 * i + 1] = -x;
            }
            let mut output = vec![0.0; input.len()];
            for (i, (a, b)) in input.chunks(1024).zip(output.chunks_mut(1024)).enumerate() {
                assert!(fx.process(a, b, &values, (512 * i) as i64));
            }
            let y = &output[delay * 2..];
            assert_eq!(y.len(), 2 * n);
            assert!(y.chunks_exact(2).all(|s| (s[0] + s[1]).abs() < 1e-5));
            if steps == 0.0 && cents == 0.0 {
                assert_eq!(y, &input[..2 * n]);
            }
            let frequency = 440.0 * (2.0_f64).powf((steps + cents / 100.0) / 12.0);
            let energy = y[n / 2..3 * n / 2]
                .chunks_exact(2)
                .enumerate()
                .fold(C::default(), |acc, (i, x)| {
                    acc + C::from_polar(
                        x[0],
                        (i as f64 * frequency * std::f64::consts::TAU / rate as f64) as f32,
                    )
                })
                .norm()
                / n as f32;
            assert!(energy > 0.065, "{frequency} Hz: {energy}");
        }
    }
}

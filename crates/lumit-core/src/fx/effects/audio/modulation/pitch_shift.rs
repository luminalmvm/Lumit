use super::super::dsp::pitch::PitchShifter;
use super::row;
use crate::fx::{
    audio_chain::AudioProcessor,
    params::ParamId,
    registry::{EffectDef, EffectMetadata},
    schema::EffectSchema,
};
use lumit_fx_macros::Effect;
use std::sync::{Arc, Mutex};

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
        values: &[(ParamId, f64)],
        rate: u32,
        _: bool,
    ) -> Option<Arc<dyn AudioProcessor>> {
        let shifter = PitchShifter::new(rate, semitones(values));
        Some(Arc::new(Pitch {
            latency: shifter.latency() as u32,
            shifter: Mutex::new(shifter),
        }))
    }
}

fn semitones(values: &[(ParamId, f64)]) -> f64 {
    let control = |id, limit: f64| {
        let v = row(values, id, 0.0);
        if v.is_finite() {
            v.clamp(-limit, limit)
        } else {
            0.0
        }
    };
    control(AudioPitchShift::SEMITONES, 12.0) + control(AudioPitchShift::CENTS, 100.0) / 100.0
}

struct Pitch {
    latency: u32,
    shifter: Mutex<PitchShifter>,
}

impl AudioProcessor for Pitch {
    fn latency(&self) -> u32 {
        self.latency
    }

    fn tail(&self) -> u32 {
        self.latency
    }

    fn process(
        &self,
        input: &[f32],
        output: &mut [f32],
        values: &[(ParamId, f64)],
        _: i64,
    ) -> bool {
        let Ok(mut shifter) = self.shifter.lock() else {
            return false;
        };
        shifter.process(input, output, semitones(values));
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::super::harness;
    use super::*;
    use realfft::num_complex::Complex32 as C;

    #[test]
    fn it_is_deterministic_and_the_same_at_any_rate() {
        let input = harness::tone(16, 300.0);
        for semitones in [0.0, 7.0, -12.0] {
            let over = [("semitones", semitones)];
            harness::deterministic(&AudioPitchShiftDef, &over, &input);
            harness::same_seconds_at_any_rate(&AudioPitchShiftDef, &over, 440.0, 1.0, 0.03);
        }
    }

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

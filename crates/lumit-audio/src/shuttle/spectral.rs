use super::Source;
use realfft::{num_complex::Complex32, ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub(super) struct Vocoder {
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex32>,
    input: Vec<f32>,
    time: Vec<f32>,
    window: Vec<f32>,
    bins: Vec<Complex32>,
    previous: [Vec<Complex32>; 2],
    current: [Vec<Complex32>; 2],
    rotation: Vec<Complex32>,
    power: Vec<f32>,
    overlap: Vec<f32>,
    index: usize,
}

impl Vocoder {
    pub(super) fn new(rate: u32) -> Self {
        let n = (rate as usize / 32).clamp(512, 4096).next_power_of_two();
        let hop = n / 4;
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(n);
        let inverse = planner.plan_fft_inverse(n);
        let window = (0..n)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
            .collect();
        Self {
            scratch: vec![
                Complex32::default();
                forward.get_scratch_len().max(inverse.get_scratch_len())
            ],
            input: vec![0.0; (n + hop) * 2],
            time: forward.make_input_vec(),
            window,
            bins: forward.make_output_vec(),
            previous: std::array::from_fn(|_| forward.make_output_vec()),
            current: std::array::from_fn(|_| forward.make_output_vec()),
            rotation: forward.make_output_vec(),
            power: vec![0.0; n / 2 + 1],
            overlap: vec![0.0; n * 2],
            index: hop,
            forward,
            inverse,
        }
    }

    pub(super) fn reset(&mut self) {
        self.index = self.window.len() / 4;
        self.overlap.fill(0.0);
        for channel in &mut self.previous {
            channel.fill(Complex32::default());
        }
    }

    pub(super) fn next(&mut self, source: &mut Source<'_>, at: i64, reverse: bool) -> [f32; 2] {
        let hop = self.window.len() / 4;
        if self.index == hop {
            let offset = (hop * 2) as i64;
            source.read(
                if reverse { at + offset } else { at - offset },
                reverse,
                &mut self.input,
            );
            if !self.synthesize(hop) {
                self.reset();
            }
            self.index = 0;
        }
        let i = self.index * 2;
        self.index += 1;
        [self.overlap[i], self.overlap[i + 1]]
    }

    fn synthesize(&mut self, hop: usize) -> bool {
        self.rotation.fill(Complex32::default());
        self.power.fill(0.0);
        for ch in 0..2 {
            for offset in [0, hop] {
                for (i, s) in self.time.iter_mut().enumerate() {
                    *s = self.input[(i + offset) * 2 + ch] * self.window[i];
                }
                if self
                    .forward
                    .process_with_scratch(&mut self.time, &mut self.bins, &mut self.scratch)
                    .is_err()
                {
                    return false;
                }
                if offset == 0 {
                    for (i, b) in self.bins.iter().enumerate() {
                        self.rotation[i] += self.previous[ch][i] * b.conj();
                    }
                } else {
                    self.current[ch].copy_from_slice(&self.bins);
                    for (i, b) in self.bins.iter().enumerate() {
                        self.power[i] += b.norm_sqr();
                    }
                }
            }
        }
        for r in &mut self.rotation {
            let norm = r.norm_sqr();
            *r = if norm > 1e-16 {
                *r / norm.sqrt()
            } else {
                Complex32::new(1.0, 0.0)
            };
        }
        let n = self.window.len();
        self.overlap.copy_within(2 * hop.., 0);
        self.overlap[2 * (n - hop)..].fill(0.0);
        let gain = 2.0 / (3.0 * n as f32);
        for ch in 0..2 {
            for (i, b) in self.bins.iter_mut().enumerate() {
                let mut peak = i;
                for k in i.saturating_sub(2)..=(i + 2).min(n / 2) {
                    if self.power[k] > self.power[peak] {
                        peak = k;
                    }
                }
                *b = self.current[ch][i] * self.rotation[peak];
                if i == 0 || i == n / 2 {
                    b.im = 0.0;
                }
                self.previous[ch][i] = *b;
            }
            if self
                .inverse
                .process_with_scratch(&mut self.bins, &mut self.time, &mut self.scratch)
                .is_err()
            {
                return false;
            }
            for (i, x) in self.time.iter().enumerate() {
                self.overlap[2 * i + ch] += x * self.window[i] * gain;
            }
        }
        true
    }
}

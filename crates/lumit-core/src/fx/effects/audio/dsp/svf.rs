//! A topology-preserving state-variable filter's band pass.
//!
//! # In plain terms
//!
//! The wah sweeps its filter every sample, and a biquad whose coefficients
//! are rebuilt that often is not well behaved while it moves: the recursion
//! holds the old frequency's answer and the new frequency's coefficients at
//! the same time, which rings. This form keeps the topology of the analogue
//! circuit instead. The cutoff is a coefficient on two integrators rather
//! than part of the recursion, so it can be moved every sample and the filter
//! stays where it is put.
//!
//! This is Simper's zero-delay-feedback form of Zavalishin's filter.

/// Resonance is held between these. Below the first the filter is barely a
/// filter, above the second it rings for minutes.
const Q_MIN: f64 = 0.05;
const Q_MAX: f64 = 100.0;

#[derive(Clone, Copy, Debug)]
pub struct Svf {
    a1: f64,
    a2: f64,
    a3: f64,
    ic1: f64,
    ic2: f64,
}

impl Svf {
    #[must_use]
    pub fn new(cutoff_hz: f64, q: f64, rate: f64) -> Self {
        let mut svf = Self {
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            ic1: 0.0,
            ic2: 0.0,
        };
        svf.set(cutoff_hz, q, rate);
        svf
    }

    /// A new cutoff and resonance. Cheap enough to call every sample, which
    /// is what a swept filter does. Both are held inside their range, so a
    /// row driven through zero or past Nyquist does not blow the filter up.
    pub fn set(&mut self, cutoff_hz: f64, q: f64, rate: f64) {
        let rate = rate.max(1.0);
        let cutoff = cutoff_hz.clamp(1.0, rate * 0.49);
        let q = q.clamp(Q_MIN, Q_MAX);
        let g = (std::f64::consts::PI * cutoff / rate).tan();
        self.a1 = 1.0 / (1.0 + g * (g + 1.0 / q));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    pub fn process(&mut self, sample: f32) -> f32 {
        let v3 = f64::from(sample) - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v1 as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    #[test]
    fn a_sweep_across_the_whole_range_stays_finite() {
        let mut svf = Svf::new(1_000.0, 8.0, RATE);
        for n in 0..48_000 {
            let t = (n as f64 / 24_000.0 - 1.0).abs();
            svf.set(-50.0 + t * 40_000.0, 8.0, RATE);
            let band = svf.process(((n % 31) as f32 - 15.0) / 15.0);
            assert!(band.abs() < 100.0, "frame {n} rang up to {band}");
        }
    }
}
